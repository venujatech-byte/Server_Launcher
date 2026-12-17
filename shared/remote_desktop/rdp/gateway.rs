struct GatewayStream {
    reader: Mutex<tokio::io::ReadHalf<ironrdp_mstsgu::GwClient>>,
    output: Arc<GatewayOutput>,
    runtime: Arc<tokio::runtime::Runtime>,
    read_timeout_ms: AtomicU64,
}

impl Read for GatewayStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        use tokio::io::AsyncReadExt;
        let timeout = Duration::from_millis(self.read_timeout_ms.load(Ordering::Relaxed));
        self.runtime.block_on(async {
            tokio::time::timeout(
                timeout,
                self.reader
                    .lock()
                    .map_err(|_| io::Error::other("RD Gateway stream lock poisoned"))?
                    .read(buffer),
            )
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "RD Gateway read timed out"))?
        })
    }
}

impl Write for GatewayStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.output.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

impl DesktopStream for GatewayStream {
    fn input_socket(&self) -> io::Result<Box<dyn InputSocket>> {
        Ok(Box::new(GatewayInput {
            output: Arc::clone(&self.output),
        }))
    }

    fn set_read_timeout(&self, timeout: Duration) -> io::Result<()> {
        self.read_timeout_ms.store(
            timeout.as_millis().min(u64::MAX as u128) as u64,
            Ordering::Relaxed,
        );
        Ok(())
    }
}

struct GatewayOutput {
    writer: Mutex<tokio::io::WriteHalf<ironrdp_mstsgu::GwClient>>,
    runtime: Arc<tokio::runtime::Runtime>,
}

impl GatewayOutput {
    fn write(&self, buffer: &[u8]) -> io::Result<usize> {
        use tokio::io::AsyncWriteExt;
        self.runtime.block_on(async {
            tokio::time::timeout(
                CONNECT_TIMEOUT,
                self.writer
                    .lock()
                    .map_err(|_| io::Error::other("RD Gateway writer lock poisoned"))?
                    .write(buffer),
            )
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "RD Gateway write timed out"))?
        })
    }

    fn flush(&self) -> io::Result<()> {
        use tokio::io::AsyncWriteExt;
        self.runtime.block_on(async {
            tokio::time::timeout(
                CONNECT_TIMEOUT,
                self.writer
                    .lock()
                    .map_err(|_| io::Error::other("RD Gateway writer lock poisoned"))?
                    .flush(),
            )
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "RD Gateway flush timed out"))?
        })
    }

    fn shutdown(&self) {
        use tokio::io::AsyncWriteExt;
        let _ = self.runtime.block_on(async {
            tokio::time::timeout(CONNECT_TIMEOUT, async {
                self.writer
                    .lock()
                    .map_err(|_| io::Error::other("RD Gateway writer lock poisoned"))?
                    .shutdown()
                    .await
            })
            .await
        });
    }
}

struct GatewayInput {
    output: Arc<GatewayOutput>,
}

impl Write for GatewayInput {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.output.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

impl InputSocket for GatewayInput {
    fn disconnect(&self) {
        self.output.shutdown();
    }
}

pub(crate) fn open_gateway(
    endpoint: &str,
    server: &str,
    server_port: u16,
    username: &str,
    domain: &str,
    password: &str,
) -> io::Result<(Box<dyn DesktopStream>, SocketAddr)> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let endpoint = gateway_endpoint(endpoint)?;
    let username = if domain.trim().is_empty() {
        username.to_owned()
    } else {
        format!("{}\\{}", domain.trim(), username)
    };
    let target = ironrdp_mstsgu::GwConnectTarget {
        gw_endpoint: endpoint,
        gw_user: username,
        gw_pass: password.to_owned(),
        smart_card: None,
        server: server.to_owned(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| error("Could not start the RD Gateway transport."))?;
    let result = block_on_timeout(
        &runtime,
        CONNECT_TIMEOUT,
        ironrdp_mstsgu::GwClient::connect_with_port_and_certificate_validation(
            &target,
            "ServerLauncher",
            server_port,
            ironrdp_tls::CertificateValidation::Strict,
            None,
        ),
    );
    let (stream, local_addr) = result
        .map_err(|_| error("The RD Gateway connection timed out."))?
        .map_err(|_| error("Could not connect to the RD Gateway. Check its address, certificate, and credentials."))?;
    let runtime = Arc::new(runtime);
    let (reader, writer) = tokio::io::split(stream);
    Ok((
        Box::new(GatewayStream {
            reader: Mutex::new(reader),
            output: Arc::new(GatewayOutput {
                writer: Mutex::new(writer),
                runtime: Arc::clone(&runtime),
            }),
            runtime,
            read_timeout_ms: AtomicU64::new(CONNECT_TIMEOUT.as_millis() as u64),
        }),
        local_addr,
    ))
}

fn block_on_timeout<T>(
    runtime: &tokio::runtime::Runtime,
    duration: Duration,
    future: impl std::future::Future<Output = T>,
) -> Result<T, tokio::time::error::Elapsed> {
    runtime.block_on(async move { tokio::time::timeout(duration, future).await })
}

pub(crate) fn gateway_endpoint(endpoint: &str) -> io::Result<String> {
    let endpoint = endpoint.trim();
    if endpoint.is_empty() || endpoint.contains("://") || endpoint.contains(['/', '?', '#', '@']) {
        return Err(error(
            "Enter an RD Gateway host, optionally followed by a port.",
        ));
    }
    if let Ok(address) = endpoint.parse::<std::net::IpAddr>() {
        return Ok(match address {
            std::net::IpAddr::V4(_) => format!("{address}:443"),
            std::net::IpAddr::V6(_) => format!("[{address}]:443"),
        });
    }
    if endpoint.starts_with('[') {
        let (address, suffix) = endpoint
            .split_once(']')
            .ok_or_else(|| error("The RD Gateway IPv6 address is invalid."))?;
        address[1..]
            .parse::<std::net::Ipv6Addr>()
            .map_err(|_| error("The RD Gateway IPv6 address is invalid."))?;
        if suffix.is_empty() {
            return Ok(format!("{endpoint}:443"));
        }
        let port = suffix
            .strip_prefix(':')
            .and_then(|port| port.parse::<u16>().ok())
            .filter(|port| *port != 0)
            .ok_or_else(|| error("The RD Gateway port must be between 1 and 65535."))?;
        return Ok(format!("[{address}]:{port}", address = &address[1..]));
    }
    if let Some((host, port)) = endpoint.rsplit_once(':') {
        if !host.contains(':') && !host.is_empty() {
            let port = port
                .parse::<u16>()
                .ok()
                .filter(|port| *port != 0)
                .ok_or_else(|| error("The RD Gateway port must be between 1 and 65535."))?;
            return Ok(format!("{host}:{port}"));
        }
        return Err(error(
            "IPv6 RD Gateway addresses must be enclosed in brackets.",
        ));
    }
    if endpoint.chars().any(char::is_whitespace) {
        return Err(error("The RD Gateway host cannot contain spaces."));
    }
    Ok(format!("{endpoint}:443"))
}

#[cfg(test)]
mod gateway_tests {
    use super::{block_on_timeout, gateway_endpoint};
    use std::time::Duration;

    #[test]
    fn normalizes_gateway_hosts_and_checks_explicit_ports() {
        assert_eq!(
            gateway_endpoint("rdg.example.test").unwrap(),
            "rdg.example.test:443"
        );
        assert_eq!(
            gateway_endpoint("rdg.example.test:8443").unwrap(),
            "rdg.example.test:8443"
        );
        assert_eq!(
            gateway_endpoint("2001:db8::1").unwrap(),
            "[2001:db8::1]:443"
        );
        assert_eq!(
            gateway_endpoint("[2001:db8::1]:8443").unwrap(),
            "[2001:db8::1]:8443"
        );
        assert!(gateway_endpoint("rdg.example.test:0").is_err());
        assert!(gateway_endpoint("https://rdg.example.test").is_err());
    }

    #[test]
    fn gateway_timeout_is_created_inside_the_worker_runtime() {
        std::thread::spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            assert_eq!(
                block_on_timeout(&runtime, Duration::from_secs(1), async { 7 }).unwrap(),
                7
            );
        })
        .join()
        .unwrap();
    }
}
