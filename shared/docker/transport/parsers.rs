//! Parse Docker JSON and display units without treating formatted values as exact.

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
    let ids = json_rows::<String>(output).map(|id| {
        let id = id?;
        valid_container_id(&id).then_some(id)
            .ok_or_else(|| "Docker returned an invalid resource ID.".to_owned())
    }).collect::<Result<Vec<_>, _>>()?;
    // A duplicate can straddle two independently verified inspect batches.
    let mut seen = std::collections::HashSet::with_capacity(ids.len());
    if ids.iter().any(|id| !seen.insert(id)) {
        return Err("Docker returned duplicate resource IDs. Refresh and try again.".into());
    }
    Ok(ids)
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
    if number.is_empty() || number.matches('.').count() > 1 {
        return None;
    }
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    if whole.is_empty()
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let (base, power) = match unit.trim().to_ascii_lowercase().as_str() {
        "b" | "byte" | "bytes" => (1_u128, 0_u32),
        "kb" => (1000, 1),
        "mb" => (1000, 2),
        "gb" => (1000, 3),
        "tb" => (1000, 4),
        "pb" => (1000, 5),
        "kib" => (1024, 1),
        "mib" => (1024, 2),
        "gib" => (1024, 3),
        "tib" => (1024, 4),
        "pib" => (1024, 5),
        _ => return None,
    };
    let multiplier = base.checked_pow(power)?;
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
    id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}
