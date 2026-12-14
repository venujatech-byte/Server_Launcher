/// Parse the bounded SLD/1 TSV protocol emitted by the read-only SSH inventory script.
/// Records are `SLD/1<TAB>field<TAB>scope<TAB>key<TAB>percent-encoded-value`; listener
/// records are `SLD/1<TAB>listener<TAB>scope<TAB>address<TAB>port<TAB>process<TAB>pid<TAB>owner`.
pub(crate) fn parse_inventory(input: &str) -> Result<ServiceInventoryReport, String> {
    parse_inventory_records(input, false)
}

pub(super) fn parse_inventory_for_display(input: &str) -> Result<ServiceInventoryReport, String> {
    parse_inventory_records(input, true)
}

fn parse_inventory_records(input: &str, allow_partial: bool) -> Result<ServiceInventoryReport, String> {
    if input.len() > MAX_REPORT_BYTES {
        return Err("The remote service inventory exceeded the 1 MiB limit.".into());
    }

    let mut report = ServiceInventoryReport {
        raw_output: input.to_owned(),
        ..Default::default()
    };
    let mut seen = std::collections::HashSet::new();
    let mut in_records = false;
    let mut ended = false;

    for line in input.lines() {
        if line.len() > MAX_FIELD_BYTES * 2 {
            let error = "The remote service inventory contains an oversized record.";
            if !allow_partial {
                return Err(error.into());
            }
            report.scan_issue.get_or_insert_with(|| error.into());
            continue;
        }
        let fields = line.split('\t').collect::<Vec<_>>();
        if fields.len() == 2 && fields[0] == "SLD/1" && fields[1] == "begin" {
            if in_records || ended {
                let error = "The remote service inventory has invalid record boundaries.";
                if !allow_partial {
                    return Err(error.into());
                }
                report.scan_issue.get_or_insert_with(|| error.into());
                break;
            }
            in_records = true;
            continue;
        }
        if fields.len() == 2 && fields[0] == "SLD/1" && fields[1] == "end" {
            if !in_records || ended {
                let error = "The remote service inventory has invalid record boundaries.";
                if !allow_partial {
                    return Err(error.into());
                }
                report.scan_issue.get_or_insert_with(|| error.into());
                break;
            }
            in_records = false;
            ended = true;
            continue;
        }
        if !in_records {
            continue;
        }
        if fields.first() != Some(&"SLD/1") {
            if fields.first().is_some_and(|field| field.starts_with("SLD/")) {
                let error = "The remote service inventory uses an unsupported format version.";
                if !allow_partial {
                    return Err(error.into());
                }
                report.scan_issue.get_or_insert_with(|| error.into());
                continue;
            }
            continue;
        }
        let record = (|| -> Result<(), String> {
            match fields.get(1).copied() {
                Some("field") if fields.len() == 5 => {
                    let scope = fields[2];
                    let key = fields[3];
                    let value = decode_field(fields[4])?;
                    if value.len() > MAX_FIELD_BYTES {
                        return Err("The remote service inventory contains an oversized value.".into());
                    }
                    let repeated = (scope == "host"
                        && matches!(key, "desktop_session" | "firewall_hint" | "xrdp_audio_removed" | "installed_package" | "rpm_rdp_available_package" | "rpm_vnc_available_package"))
                        || (scope == "vnc" && key == "display");
                    let unique_key = format!("{scope}.{key}");
                    if !repeated && !seen.insert(unique_key.clone()) {
                        return Err(format!("The remote service inventory repeats {scope}.{key}."));
                    }
                    set_field(&mut report, scope, key, &value)?;
                }
                Some("listener") if fields.len() == 8 => {
                    let listener = Listener {
                        address: decode_field(fields[3])?,
                        port: parse_number(fields[4], "listener port")?,
                        process: optional_field(fields[5])?,
                        pid: optional_number(fields[6], "listener PID")?,
                        owner: optional_field(fields[7])?,
                    };
                    if listener.port == 0 || listener.address.is_empty() {
                        return Err("The remote service inventory contains an invalid listener.".into());
                    }
                    service_mut(&mut report, fields[2])?
                        .listeners
                        .push(listener);
                }
                Some("display") if fields.len() == 6 && fields[2] == "vnc" => {
                    let display = decode_field(fields[3])?;
                    if !display
                        .strip_prefix(':')
                        .is_some_and(|number| number.parse::<u16>().is_ok())
                    {
                        return Err("The remote service inventory contains an invalid VNC display.".into());
                    }
                    let port = parse_number(fields[4], "VNC display port")?;
                    if port == 0 {
                        return Err("The remote service inventory contains an invalid VNC display port.".into());
                    }
                    report.vnc.displays.push(VncDisplay {
                        display,
                        port,
                        user: optional_field(fields[5])?,
                    });
                }
                Some("field") | Some("listener") | Some("display") => {
                    return Err("The remote service inventory contains a malformed SLD/1 record.".into())
                }
                _ => {}
            }
            Ok(())
        })();
        if let Err(error) = record {
            if !allow_partial {
                return Err(error);
            }
            report.scan_issue.get_or_insert(error);
        }
    }

    if !ended || in_records {
        let error = "The remote service inventory is incomplete.";
        if !allow_partial {
            return Err(error.into());
        }
        report.scan_issue.get_or_insert_with(|| error.into());
    }
    if report.scan_issue.is_some() {
        if report.os_id.is_none() && report.user.is_none() && report.os_pretty_name.is_none()
            && report.rdp.installed.is_none() && report.vnc.installed.is_none()
            && report.rdp.listeners.is_empty() && report.vnc.listeners.is_empty()
        {
            return Err(report.scan_issue.unwrap_or_default());
        }
        report.package_scan_complete = None;
        report.rdp.listener_scan_complete = false;
        report.vnc.listener_scan_complete = false;
    }

    Ok(report)
}

fn set_field(
    report: &mut ServiceInventoryReport,
    scope: &str,
    key: &str,
    value: &str,
) -> Result<(), String> {
    if scope == "host" {
        match key {
            "os_id" => report.os_id = nonempty(value),
            "os_like" => report.os_like = nonempty(value),
            "os_version" => report.os_version = nonempty(value),
            "windows_home_edition" => report.windows_home_edition = Some(parse_bool(value)?),
            "windows_rdp_nla" => report.windows_rdp_nla = Some(parse_bool(value)?),
            "windows_admin" => report.windows_admin = Some(parse_bool(value)?),
            "windows_sshd_state" => report.windows_sshd_state = nonempty(value),
            "os_pretty_name" => report.os_pretty_name = nonempty(value),
            "init" => {
                report.init_system = Some(match value {
                    "systemd" => InitSystem::Systemd,
                    "openrc" => InitSystem::OpenRc,
                    "other" => InitSystem::Other,
                    "unknown" => InitSystem::Unknown,
                    _ => return Err("The remote service inventory has an invalid init value.".into()),
                })
            }
            "user" => report.user = nonempty(value),
            "uid" => report.uid = Some(parse_number(value, "uid")?),
            "sudo_available" => report.sudo_available = Some(parse_bool(value)?),
            "passwordless_sudo" => report.passwordless_sudo = Some(parse_bool(value)?),
            "package_manager" => report.package_manager = nonempty(value),
            "package_scan_complete" => report.package_scan_complete = Some(parse_bool(value)?),
            "installed_package" => {
                let (name, version) = value
                    .split_once('@')
                    .ok_or("The inventory contains an invalid installed package record.")?;
                let known_server_package = matches!(
                    name,
                    "xrdp"
                        | "xrdp-openrc"
                        | "xorgxrdp"
                        | "xrdp-selinux"
                        | "pipewire-module-xrdp"
                        | "pulseaudio-module-xrdp"
                        | "tigervnc"
                        | "tigervnc-standalone-server"
                        | "tigervnc-tools"
                        | "tigervnc-server"
                        | "tigervnc-server-minimal"
                        | "tigervnc-x11-server"
                        | "tigervnc-openrc"
                        | "xorg-x11-Xvnc"
                        | "dbus-x11"
                        | "xclip"
                );
                if version.is_empty() || (!known_server_package && !XFCE_REMOVAL_PACKAGES.contains(&name)) {
                    return Err("The inventory contains an unsupported installed package record.".into());
                }
                report.installed_packages.push(InstalledPackage {
                    name: name.to_owned(),
                    version: version.to_owned(),
                });
            }
            "enabled_extra_repositories" => report.enabled_extra_repositories = Some(value.to_owned()),
            "disabled_builder_repo" => report.disabled_builder_repo = nonempty(value),
            "epel_release_installed" => report.epel_release_installed = Some(parse_bool(value)?),
            "epel_next_release_installed" => report.epel_next_release_installed = Some(parse_bool(value)?),
            "xrdp_sesman_unit_present" => report.xrdp_sesman_unit_present = Some(parse_bool(value)?),
            "xrdp_sesman_unit_active" => report.xrdp_sesman_unit_active = Some(parse_bool(value)?),
            "xrdp_sesman_unit_enabled" => report.xrdp_sesman_unit_enabled = Some(parse_bool(value)?),
            "xfce_core_executables" => report.xfce_core_executables = Some(value.to_owned()),
            "xfce_settings_present" => report.xfce_settings_present = Some(parse_bool(value)?),
            "rdp_session_file" => report.rdp_session_file = Some(parse_bool(value)?),
            "rdp_session_owned" => {
                if matches!(value, "debian" | "el" | "suse" | "alpine-xsession" | "alpine-xinitrc") {
                    report.rdp_session_owned = Some(value.to_owned());
                } else {
                    return Err("The inventory contains an unsupported RDP session ownership marker.".into());
                }
            }
            "xrdp_ssl_cert_member" => report.xrdp_ssl_cert_member = Some(parse_bool(value)?),
            "vnc_xstartup_xdg" => report.vnc_xstartup_xdg = parse_bool(value)?,
            "vnc_xstartup_legacy" => report.vnc_xstartup_legacy = parse_bool(value)?,
            "vnc_managed_session_config" => report.vnc_managed_session_config = parse_bool(value)?,
            "vnc_display_one_mapping" => {
                report.vnc_display_one_mapping = Some(match value {
                    "missing" => VncDisplayMapping::Missing,
                    "unassigned" => VncDisplayMapping::Unassigned,
                    "ssh-user" => VncDisplayMapping::SshUser,
                    "other-user" => VncDisplayMapping::OtherUser,
                    "ambiguous" => VncDisplayMapping::Ambiguous,
                    "invalid" => VncDisplayMapping::Invalid,
                    _ => {
                        return Err("The inventory has an invalid VNC display mapping state.".into())
                    }
                });
            }
            "vnc_display_one_template_available" => {
                report.vnc_display_one_template_available = Some(parse_bool(value)?);
            }
            "vnc_display_one_unit_present" => {
                report.vnc_display_one_unit_present = Some(parse_bool(value)?);
            }
            "vnc_only_enabled_apt_display_one" => report.vnc_only_enabled_apt_display_one = parse_bool(value)?,
            "vnc_display_one_unit_active" => {
                report.vnc_display_one_unit_active = Some(parse_bool(value)?);
            }
            "vnc_password_file_status" => {
                report.vnc_password_file_status = Some(match value {
                    "missing" => VncPasswordFileStatus::Missing,
                    "ready" => VncPasswordFileStatus::Ready,
                    "unsafe" => VncPasswordFileStatus::Unsafe,
                    _ => {
                        return Err("The inventory has an invalid VNC password-file state.".into())
                    }
                });
            }
            "vnc_localhost_config" => {
                report.vnc_localhost_config = Some(match value {
                    "confirmed" => VncLocalhostConfig::Confirmed,
                    "not-confirmed" => VncLocalhostConfig::NotConfirmed,
                    "unknown" => VncLocalhostConfig::Unknown,
                    _ => return Err("The inventory has an invalid VNC localhost configuration state.".into()),
                });
            }
            "vnc_session_file" => report.vnc_session_file = Some(parse_bool(value)?),
            "vnc_session_owned" => {
                if matches!(value, "legacy" | "xdg" | "fedora" | "rpm-legacy" | "rpm-xdg") {
                    report.vnc_session_owned = Some(value.to_owned());
                } else {
                    return Err("The inventory contains an unsupported VNC session ownership marker.".into());
                }
            }
            "audio_stack" => report.audio_stack = nonempty(value),
            "xrdp_audio_removed" => {
                if matches!(value, "pipewire-module-xrdp" | "pulseaudio-module-xrdp") {
                    report.xrdp_audio_removed.push(value.to_owned());
                }
            }
            "xrdp_audio_package" => report.xrdp_audio_package = nonempty(value),
            "xrdp_audio_files_present" => report.xrdp_audio_files_present = Some(parse_bool(value)?),
            "xrdp_audio_installed" => report.xrdp_audio_installed = Some(parse_bool(value)?),
            "xrdp_audio_candidate" => report.xrdp_audio_candidate = nonempty(value),
            "dnf_xfce_group" => report.dnf_xfce_group = nonempty(value),
            "rpm_rdp_companions" => report.rpm_rdp_companions = parse_bool(value)?,
            "rpm_rdp_package_query_complete" => {
                report.rpm_rdp_package_query_complete = Some(parse_bool(value)?)
            }
            "rpm_rdp_available_package" => {
                if matches!(value, "xrdp" | "xorgxrdp" | "xrdp-selinux" | "pipewire-module-xrdp" | "pulseaudio-module-xrdp") {
                    report.rpm_rdp_available_packages.push(value.to_owned());
                }
            }
            "rpm_vnc_package_query_complete" => {
                report.rpm_vnc_package_query_complete = Some(parse_bool(value)?)
            }
            "rpm_vnc_available_package" => {
                if matches!(value, "tigervnc-server" | "tigervnc-x11-server" | "xorg-x11-Xvnc") {
                    report.rpm_vnc_available_packages.push(value.to_owned());
                }
            }
            "desktop_session" => {
                if !value.is_empty() {
                    report.desktop_sessions.push(value.to_owned());
                }
            }
            "firewall_hint" => {
                if !value.is_empty() {
                    report.firewall_hints.push(value.to_owned());
                }
            }
            "available_memory_mb" => {
                report.available_memory_mb = Some(parse_number(value, "available memory")?)
            }
            "free_disk_mb" => report.free_disk_mb = Some(parse_number(value, "free disk")?),
            "total_memory_mb" => report.total_memory_mb = Some(parse_number(value, "total memory")?),
            "total_disk_mb" => report.total_disk_mb = Some(parse_number(value, "total disk")?),
            _ => {}
        }
        return Ok(());
    }

    let service = service_mut(report, scope)?;
    match key {
        "installed" => service.installed = Some(parse_bool(value)?),
        "version" => service.version = nonempty(value),
        "unit_present" => service.unit_present = Some(parse_bool(value)?),
        "unit_active" => service.unit_active = Some(parse_bool(value)?),
        "connection_enabled" => service.connection_enabled = Some(parse_bool(value)?),
        "windows_service" => service.windows_service = nonempty(value),
        "unit_enabled" => service.unit_enabled = Some(parse_bool(value)?),
        "unit_failed" => service.unit_failed = Some(parse_bool(value)?),
        "configured_loopback" => service.configured_loopback = Some(parse_bool(value)?),
        "configured_port" => {
            let port = parse_number(value, "configured port")?;
            if port == 0 {
                return Err("The remote service inventory has an invalid configured port.".into());
            }
            service.configured_port = Some(port);
        }
        "manual_process" => service.manual_process = Some(parse_bool(value)?),
        "listener_scan_complete" => service.listener_scan_complete = parse_bool(value)?,
        _ => {}
    }
    Ok(())
}

fn service_mut<'a>(
    report: &'a mut ServiceInventoryReport,
    scope: &str,
) -> Result<&'a mut ServiceInventory, String> {
    match scope {
        "rdp" => Ok(&mut report.rdp),
        "vnc" => Ok(&mut report.vnc),
        _ => Err("The remote service inventory uses an invalid protocol scope.".into()),
    }
}

fn decode_field(value: &str) -> Result<String, String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let pair = bytes
                .get(index + 1..index + 3)
                .ok_or_else(|| "The remote service inventory has invalid escaping.".to_owned())?;
            let hex = std::str::from_utf8(pair)
                .ok()
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or_else(|| "The remote service inventory has invalid escaping.".to_owned())?;
            decoded.push(hex);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded)
        .map_err(|_| "The remote service inventory contains invalid UTF-8.".into())
}

fn optional_field(value: &str) -> Result<Option<String>, String> {
    let value = decode_field(value)?;
    Ok(nonempty(&value))
}

fn optional_number(value: &str, name: &str) -> Result<Option<u32>, String> {
    if value.is_empty() || value == "-" {
        Ok(None)
    } else {
        parse_number(value, name).map(Some)
    }
}

fn parse_number<T>(value: &str, name: &str) -> Result<T, String>
where
    T: std::str::FromStr,
{
    value
        .parse()
        .map_err(|_| format!("The remote service inventory has an invalid {name}."))
}

fn parse_bool(value: &str) -> Result<bool, String> {
    match value {
        "1" => Ok(true),
        "0" => Ok(false),
        _ => Err("The remote service inventory has an invalid boolean value.".into()),
    }
}

fn nonempty(value: &str) -> Option<String> {
    (!value.is_empty() && value != "-").then(|| value.to_owned())
}
