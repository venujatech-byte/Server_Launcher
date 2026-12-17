//! Parse Docker JSON and display units without treating formatted values as exact.

use std::io::{self, BufRead, Read};

/// False means EOF. A discarded record leaves an empty buffer, distinct from a blank line.
pub(in crate::docker) fn bounded_line(reader: &mut impl BufRead, limit: u64, line: &mut Vec<u8>) -> io::Result<bool> {
    line.clear();
    if (&mut *reader).take(limit).read_until(b'\n', line)? == 0 {
        return Ok(false);
    }
    if !line.ends_with(b"\n") {
        // Never parse the tail of an oversized diagnostic or JSON record as a new line.
        reader.skip_until(b'\n')?;
        line.clear();
    }
    Ok(true)
}

pub fn bound_output(bytes: &[u8], max_bytes: usize) -> Vec<u8> {
    bytes[..bytes.len().min(max_bytes)].to_vec()
}

pub fn parse_json_lines(input: &str) -> Result<Vec<serde_json::Value>, String> {
    json_rows(input).collect()
}

pub(in crate::docker) fn json_rows<T: serde::de::DeserializeOwned>(
    input: &str,
) -> impl Iterator<Item = Result<T, String>> + '_ {
    input
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).map_err(|error| error.to_string()))
}

pub(in crate::docker) fn resource_names<'a>(
    output: &'a str, kind: &'a str,
) -> impl Iterator<Item = Result<String, String>> + 'a {
    json_rows(output).map(move |row| match row {
        Ok(serde_json::Value::String(name)) if !name.trim().is_empty() && !name.chars().any(char::is_control) => Ok(name),
        Ok(_) => Err(format!("Docker returned an invalid {kind} name.")),
        Err(_) => Err(format!("Docker returned an unreadable {kind} list.")),
    })
}

pub(in crate::docker) fn resource_ids(output: &str) -> Result<Vec<String>, String> {
    resource_rows(output, String::as_str)
}

pub(in crate::docker) fn resource_rows<T: serde::de::DeserializeOwned>(
    output: &str, id: impl Fn(&T) -> &str,
) -> Result<Vec<T>, String> {
    let rows = json_rows(output).collect::<Result<Vec<_>, _>>()?;
    // A duplicate can straddle two independently verified inspect batches.
    let mut seen = std::collections::HashSet::with_capacity(rows.len());
    for row in &rows {
        let id = id(row);
        if !valid_container_id(id) {
            return Err("Docker returned an invalid resource ID.".into());
        }
        if !seen.insert(id) {
            return Err("Docker returned duplicate resource IDs. Refresh and try again.".into());
        }
    }
    Ok(rows)
}

pub(in crate::docker) fn verified_rows<T>(
    rows: impl IntoIterator<Item = Result<T, String>>,
    requested: &[impl AsRef<str>],
    id: impl Fn(&T) -> &str,
    mismatch: &str,
) -> Result<Vec<T>, String> {
    let mut expected = requested.iter().map(AsRef::as_ref).collect::<std::collections::HashSet<_>>();
    if expected.len() != requested.len() {
        return Err(mismatch.into());
    }
    let mut verified = Vec::new();
    for row in rows {
        let row = row?;
        if !expected.remove(id(&row)) {
            return Err(mismatch.into());
        }
        verified.push(row);
    }
    if !expected.is_empty() {
        return Err(mismatch.into());
    }
    Ok(verified)
}

pub fn parse_inspect(input: &str) -> Result<Vec<serde_json::Value>, String> {
    let value: serde_json::Value =
        serde_json::from_str(input).map_err(|error| error.to_string())?;
    match value {
        serde_json::Value::Array(items) => Ok(items),
        item @ serde_json::Value::Object(_) => Ok(vec![item]),
        _ => Err("Docker inspect must return an object or array".into()),
    }
}

pub(in crate::docker) fn single_inspect(input: &str, expected_id: Option<&str>) -> Result<serde_json::Value, String> {
    let mut records = parse_inspect(input)?;
    if records.len() != 1 || !records[0].is_object() {
        return Err("Docker inspect did not return exactly one resource.".into());
    }
    let record = records.remove(0);
    if expected_id.is_some_and(|id| record["Id"].as_str() != Some(id)) {
        return Err("Docker inspect returned a different resource. Refresh and try again.".into());
    }
    Ok(record)
}

#[derive(Clone, Debug, PartialEq)]
pub struct FormattedValue<T> {
    pub raw: String,
    pub value: Option<T>,
}

pub fn parse_formatted_bytes(raw: impl Into<String>) -> FormattedValue<u64> {
    let raw = raw.into();
    FormattedValue {
        value: parse_bytes_value(&raw),
        raw,
    }
}

pub(in crate::docker) fn parse_bytes_value(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    let split = raw.find(|ch: char| !ch.is_ascii_digit() && ch != '.')?;
    let (number, unit) = raw.split_at(split);
    // The split above admits only digits and dots. Integer parsing rejects extra dots.
    let (whole, fraction) = match number.split_once('.') {
        Some((_, "")) => return None,
        Some(parts) => parts,
        None => (number, ""),
    };
    let unit = unit.trim();
    let multiplier = if ["B", "byte", "bytes"].iter().any(|name| unit.eq_ignore_ascii_case(name)) {
        1
    } else {
        let (prefix, suffix) = unit.as_bytes().split_first()?;
        let power = b"KMGTP".iter().position(|&p| p == prefix.to_ascii_uppercase())? + 1;
        let base = if suffix.eq_ignore_ascii_case(b"B") { 1000_u128 }
            else if suffix.eq_ignore_ascii_case(b"iB") { 1024_u128 }
            else { return None };
        base.checked_pow(power as u32)?
    };
    let whole = whole.parse::<u128>().ok()?.checked_mul(multiplier)?;
    let fraction = if fraction.is_empty() {
        0
    } else {
        let denominator = 10_u128.checked_pow(fraction.len().try_into().ok()?)?;
        fraction
            .parse::<u128>()
            .ok()?
            .checked_mul(multiplier)?
            .checked_div(denominator)?
    };
    u64::try_from(whole.checked_add(fraction)?).ok()
}

pub fn parse_formatted_percent(raw: impl Into<String>) -> FormattedValue<f64> {
    let raw = raw.into();
    let value = raw
        .trim()
        .strip_suffix('%')
        .and_then(|number| number.trim().parse::<f64>().ok())
        .filter(|number| number.is_finite() && *number >= 0.0);
    FormattedValue { raw, value }
}

pub(in crate::docker) fn valid_resource_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

pub(in crate::docker) fn valid_container_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}
