use std::io;
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

pub(crate) fn connect_direct(
    addresses: impl Iterator<Item = SocketAddr>,
    deadline: Instant,
    attempt_limit: Duration,
) -> io::Result<TcpStream> {
    connect_with(
        addresses,
        || deadline.saturating_duration_since(Instant::now()),
        attempt_limit,
        TcpStream::connect_timeout,
    )
}

// Keep the resolver's preferred address first, but give the other IP family
// the next chance. Only transport failures permit fallback; after the first
// successful TCP connect, trust checks and authentication own the result.
fn connect_with<T>(
    addresses: impl Iterator<Item = SocketAddr>,
    remaining: impl Fn() -> Duration,
    attempt_limit: Duration,
    mut dial: impl FnMut(&SocketAddr, Duration) -> io::Result<T>,
) -> io::Result<T> {
    let mut candidates = Vec::new();
    for address in addresses.take(16) {
        if !candidates.contains(&address) {
            candidates.push(address);
        }
    }
    if let Some(first) = candidates.first() {
        if let Some(other) = candidates
            .iter()
            .position(|a| a.is_ipv4() != first.is_ipv4())
        {
            candidates[1..=other].rotate_right(1);
        }
    }

    let mut last = io::ErrorKind::AddrNotAvailable.into();
    for (index, address) in candidates.iter().enumerate() {
        // A stalled route must not consume the budget of all later addresses.
        let left = (candidates.len() - index) as u32;
        let mut timeout = (remaining() / left).min(attempt_limit);
        if left > 1 {
            timeout = timeout.min(Duration::from_secs(3));
        }
        if timeout.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match dial(address, timeout) {
            Ok(socket) => return Ok(socket),
            Err(error) => last = error,
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn tries_the_other_family_second_then_stops_on_success() {
        let first = "[::1]:3389".parse().unwrap();
        let next = "[::2]:3389".parse().unwrap();
        let other = "127.0.0.1:3389".parse().unwrap();
        let mut attempts = Vec::new();
        let result = connect_with(
            [first, first, next, other].into_iter(),
            || Duration::from_secs(10),
            Duration::from_secs(3),
            |address, _| {
                attempts.push(*address);
                if *address == first {
                    Err(io::ErrorKind::TimedOut.into())
                } else {
                    Ok(*address)
                }
            },
        );
        assert_eq!(result.unwrap(), other);
        assert_eq!(attempts, [first, other]);
    }

    #[test]
    fn bounds_total_wait_and_never_tries_a_seventeenth_address() {
        for seconds in [8, 10] {
            let budget = Cell::new(Duration::from_secs(seconds));
            let mut attempts = 0;
            let result = connect_with(
                (1..=20).map(|n| SocketAddr::from(([127, 0, 0, n], 5900))),
                || budget.get(),
                Duration::from_secs(seconds),
                |_, wait| {
                    attempts += 1;
                    budget.set(budget.get().checked_sub(wait).unwrap());
                    Err::<(), _>(io::ErrorKind::TimedOut.into())
                },
            );
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
            assert_eq!(attempts, 16);
            assert!(budget.get().is_zero());
        }
    }

    #[test]
    fn a_single_endpoint_retains_its_timeout_and_refusal() {
        let address = SocketAddr::from(([127, 0, 0, 1], 5900));
        let limit = Duration::from_secs(8);
        let result = connect_with(
            [address, address].into_iter(),
            || limit,
            limit,
            |_, wait| {
                assert_eq!(wait, limit);
                Err::<(), _>(io::ErrorKind::ConnectionRefused.into())
            },
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::ConnectionRefused);
    }
}
