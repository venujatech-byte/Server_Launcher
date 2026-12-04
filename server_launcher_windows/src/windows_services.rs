//! Windows Service Control Manager adapter; remote hosts still use systemd.
use super::{NewServiceDefinition, SystemdService, UnitDependenciesInfo, UnitFilesInfo};
use std::os::windows::process::CommandExt;
use std::process::Command;

const SERVICE_FIELDS: &str = "Select-Object Name,DisplayName,@{n='State';e={$_.Status.ToString()}},@{n='StartMode';e={[string]$_.StartType}}";

fn powershell(script: &str) -> Result<String, String> {
    use base64::Engine as _;
    let script = format!("$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'; [Console]::OutputEncoding=[Text.Encoding]::UTF8; try {{ {script} }} catch {{ [Console]::WriteLine($_.Exception.Message); exit 1 }}");
    let encoded = base64::engine::general_purpose::STANDARD
        .encode(script.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
    let mut command = Command::new("powershell.exe");
    command.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &encoded,
        ])
        .creation_flags(0x08000000);
    let out = super::read_command(command, None, None)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        let message = String::from_utf8_lossy(&out.stdout);
        if message.trim().is_empty() {
            Err(format!("PowerShell exited with {}: {}", out.status, String::from_utf8_lossy(&out.stderr).trim()))
        } else {
            Err(message.trim().to_string())
        }
    }
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''").replace('‘', "‘‘").replace('’', "’’"))
}

fn with_service(unit: &str, script: &str) -> Result<String, String> {
    powershell(&format!(
        "$name={}; $service=Get-Service | Where-Object {{ $_.Name -eq $name }}; if (!$service) {{ throw \"Service not found: $name\" }}; {script}",
        quote(unit)
    ))
}

pub fn list_local_services(user_mode: bool) -> Result<Vec<SystemdService>, String> {
    if user_mode {
        return Err("Windows services use system scope. Select System services.".into());
    }
    let out = powershell(&format!(
        "ConvertTo-Json -Compress -InputObject @(Get-Service | Sort-Object DisplayName | {SERVICE_FIELDS})"
    ))?;
    parse_services(&out)
}

fn parse_services(out: &str) -> Result<Vec<SystemdService>, String> {
    let rows: Vec<serde_json::Value> = serde_json::from_str(out).map_err(|e| e.to_string())?;
    Ok(rows
        .iter()
        .map(|row| {
            let running = row["State"].as_str() == Some("Running");
            SystemdService {
                name: row["Name"].as_str().unwrap_or_default().into(),
                description: row["DisplayName"].as_str().unwrap_or_default().into(),
                load_state: row["StartMode"].as_str().unwrap_or_default().into(),
                active_state: if running { "active" } else { "inactive" }.into(),
                sub_state: row["State"].as_str().unwrap_or_default().into(),
                is_user: false,
            }
        })
        .collect())
}

pub fn control_local_service(
    unit: &str,
    action: &str,
    user_mode: bool,
    _: Option<&str>,
) -> Result<String, String> {
    if user_mode {
        return Err("Windows services use system scope.".into());
    }
    let (cmd, message) = match action {
        "start" => ("Start-Service -InputObject $service", "Started"),
        "stop" => ("Stop-Service -InputObject $service", "Stopped"),
        "restart" => ("Restart-Service -InputObject $service", "Restarted"),
        "resume" => ("Resume-Service -InputObject $service", "Resumed"),
        "enable" => ("Set-Service -InputObject $service -StartupType Automatic", "Set automatic startup for"),
        "manual" => ("Set-Service -InputObject $service -StartupType Manual", "Set manual startup for"),
        "disable" => ("Set-Service -InputObject $service -StartupType Disabled", "Disabled startup for"),
        _ => return Err(format!("Unsupported Windows service action: {action}")),
    };
    with_service(unit, cmd).map_err(|error| {
        format!("{error}\nIf Windows denied access, run Server Launcher as administrator.")
    })?;
    Ok(format!("{message} {unit}"))
}

pub fn fetch_local_journal(
    unit: &str,
    _: bool,
    lines: usize,
    _: Option<&str>,
) -> Result<String, String> {
    // SCM events can identify a service by its display name.
    with_service(unit, &format!(r#"
        try {{
            $events = Get-WinEvent -FilterHashtable @{{LogName='System'; ProviderName='Service Control Manager'}} -MaxEvents 1000
        }} catch {{
            if ($_.FullyQualifiedErrorId -like 'NoMatchingEventsFound,*') {{ return }}
            throw
        }}
        $events | Where-Object {{
            $values = @($_.Properties | ForEach-Object {{ $_.Value }})
            $values -contains $name -or $values -contains $service.DisplayName
        }} | Select-Object -First {} TimeCreated,Id,LevelDisplayName,Message | Format-List | Out-String
    "#, lines.clamp(1, 1000)))
}

pub fn is_local_service_enabled(unit: &str, _: bool) -> Result<bool, String> {
    let service = get_local_unit_status(unit, false)?;
    Ok(service.load_state == "Automatic")
}

pub fn get_local_unit_status(unit: &str, user_mode: bool) -> Result<SystemdService, String> {
    if user_mode {
        return Err("Windows services use system scope.".into());
    }
    let out = with_service(unit, &format!(
        "ConvertTo-Json -Compress -InputObject @($service | {SERVICE_FIELDS})"
    ))?;
    parse_services(&out)?
        .into_iter()
        .next()
        .ok_or_else(|| format!("Service not found: {}", unit))
}

const UNSUPPORTED: &str = "systemd unit files and drop-ins apply to remote Linux hosts only. Use services.msc or sc.exe to configure local Windows services.";
pub fn create_local_service(_: &NewServiceDefinition, _: Option<&str>) -> Result<String, String> {
    Err(UNSUPPORTED.into())
}
pub fn get_local_unit_files(_: &str, _: bool) -> Result<UnitFilesInfo, String> {
    Err(UNSUPPORTED.into())
}
pub fn read_local_unit_file(_: &str, _: Option<&str>) -> Result<String, String> {
    Err(UNSUPPORTED.into())
}
pub fn write_local_unit_file(_: &str, _: &str, _: bool, _: Option<&str>) -> Result<String, String> {
    Err(UNSUPPORTED.into())
}
pub fn delete_local_drop_in(_: &str, _: bool, _: Option<&str>) -> Result<String, String> {
    Err(UNSUPPORTED.into())
}
pub fn create_local_drop_in(_: &str, _: &str, _: bool, _: Option<&str>) -> Result<String, String> {
    Err(UNSUPPORTED.into())
}
pub fn get_local_unit_dependencies(unit: &str, _: bool) -> Result<UnitDependenciesInfo, String> {
    #[derive(serde::Deserialize)]
    struct Dependencies {
        requires: Vec<String>,
        required_by: Vec<String>,
    }
    let out = with_service(unit, r#"
        @{ requires = @($service.ServicesDependedOn | ForEach-Object { $_.Name })
           required_by = @($service.DependentServices | ForEach-Object { $_.Name }) } | ConvertTo-Json -Compress
    "#)?;
    let deps: Dependencies = serde_json::from_str(&out).map_err(|e| e.to_string())?;
    Ok(UnitDependenciesInfo {
        requires: deps.requires,
        required_by: deps.required_by,
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn service_state_and_quoting() {
        let rows = parse_services(r#"[{"Name":"Spooler","DisplayName":"Print Spooler","State":"Running","StartMode":"Automatic"},{"Name":"Stopped","State":"Stopped"}]"#).unwrap();
        assert!(rows[0].is_active());
        assert!(!rows[1].is_active());
        assert_eq!(quote("a'; Stop-Service x; '"), "'a''; Stop-Service x; '''");
        assert!(parse_services("invalid").is_err());
        assert!(parse_services("[]").unwrap().is_empty());
    }
}
