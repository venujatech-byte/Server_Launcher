pub(crate) fn unused_apt_packages(host: &SshRemoteHost) -> Result<Vec<String>, String> {
    let mut host = super::detect::setup_ssh_host(host);
    host.strict_host_key = true;
    // This read-only preview requires no sudo. The selected transaction is
    // checked again using the same privileges as the actual removal.
    let command = crate::remote::build_ssh_command(
        &host, "env LC_ALL=C apt-get --simulate -o Debug::NoLocking=true autoremove",
    );
    let output = crate::remote::ssh_probe_output(Some(&host), command, Duration::from_secs(20))
        .map_err(|error| format!("Could not read unused APT packages: {error}"))?;
    if !output.status.success() {
        return Err("APT could not preview unused packages.".into());
    }
    parse_unused_apt_packages(&String::from_utf8_lossy(&output.stdout))
}

fn parse_unused_apt_packages(output: &str) -> Result<Vec<String>, String> {
    let mut packages = std::collections::BTreeSet::new();
    for line in output.lines() {
        let mut fields = line.split_ascii_whitespace();
        match fields.next() {
            Some("Remv") => {
                let package = fields.next().filter(|name| valid_apt_package_name(name))
                    .ok_or("APT listed an invalid package name.")?;
                packages.insert(package.to_owned());
                if packages.len() > 512 {
                    return Err("APT listed too many unused packages for a safe review.".into());
                }
            }
            Some("Purg" | "Inst" | "Conf") => return Err("APT preview included unexpected package changes.".into()),
            _ => {}
        }
    }
    Ok(packages.into_iter().collect())
}

pub(super) fn valid_apt_package_name(name: &str) -> bool {
    let mut segments = name.split(':');
    let valid_segment = |segment: &str| {
        segment.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && segment.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"+.-".contains(&byte))
    };
    segments.next().is_some_and(valid_segment)
        && segments.next().is_none_or(valid_segment)
        && segments.next().is_none()
}

fn verify_apt_removal(
    host: &SshRemoteHost,
    plan: &ActionPlan,
    secret: Option<&str>,
    report: &mut impl FnMut(ActionEvent),
) -> Result<(), String> {
    for step in plan.steps.iter().filter(|step| {
        step.id == "uninstall" && step.command.split_whitespace().any(|arg| arg == "apt-get")
    }) {
        let packages = apt_removal_packages(&step.command)?;
        if plan.summary == super::plan::APT_DEPENDENCY_REMOVAL {
            let unused = unused_apt_packages(host)?;
            if packages.iter().any(|package| !unused.contains(package)) {
                return Err("The selected packages are no longer all reported unused by APT. Review them again before removing anything.".into());
            }
        }
        let purge = step.command.split_ascii_whitespace().any(|token| token == "purge");
        let display_packages = packages.join(", ");
        let mut simulation = step.clone();
        simulation.command = step.command
            .replacen("sudo env ", "sudo env LC_ALL=C ", 1)
            .replacen(" -o DPkg::Lock::Timeout=60", "", 1)
            .replacen("apt-get ", "apt-get --simulate -o Debug::NoLocking=true ", 1)
            .into();
        let command = command_for_step(&simulation, host.user == "root", secret.is_some())?;
        let mut input = Zeroizing::new(Vec::new());
        if let Some(secret) = secret {
            input.extend_from_slice(secret.as_bytes());
            input.push(b'\n');
        }
        const PREVIEW_TIMEOUT: Duration = Duration::from_secs(90);
        report(ActionEvent::Output(format!(
            "Previewing APT removal for {display_packages} without taking package locks (up to {} seconds)…",
            PREVIEW_TIMEOUT.as_secs(),
        )));
        let command = crate::remote::build_ssh_command(host, &command);
        let mut lines = Vec::new();
        let result = output::run(command, PREVIEW_TIMEOUT, &input, secret, |line| {
            report(ActionEvent::Output(line.clone()));
            lines.push(line);
        })
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::TimedOut {
                format!("APT removal preview timed out after {} seconds. No removal commands ran.", PREVIEW_TIMEOUT.as_secs())
            } else {
                format!("Could not preview APT removal: {error}")
            }
        })?;
        if !result.status.success() {
            let detail = String::from_utf8_lossy(&result.stderr);
            return Err(format!("APT removal preview failed ({}): {detail}", result.status));
        }
        check_apt_removal(&packages, purge, lines.iter().map(String::as_str))?;
        report(ActionEvent::Output(format!("APT preview confirms removal of {display_packages} only.")));
    }
    Ok(())
}

fn verify_apk_removal(
    host: &SshRemoteHost,
    plan: &ActionPlan,
    secret: Option<&str>,
    report: &mut impl FnMut(ActionEvent),
) -> Result<(), String> {
    for step in plan.steps.iter().filter(|step| {
        step.id == "uninstall" && step.command.split_ascii_whitespace().any(|arg| arg == "apk")
    }) {
        let packages = apk_removal_packages(&step.command)?;
        let display_packages = packages.join(", ");
        let mut simulation = step.clone();
        simulation.command = format!(
            "sudo env LC_ALL=C apk --no-network --simulate del {}",
            packages.join(" ")
        )
        .into();
        let command = command_for_step(&simulation, host.user == "root", secret.is_some())?;
        let mut input = Zeroizing::new(Vec::new());
        if let Some(secret) = secret {
            input.extend_from_slice(secret.as_bytes());
            input.push(b'\n');
        }
        report(ActionEvent::Output(format!(
            "Checking APK removal plan for {display_packages}…"
        )));
        let command = crate::remote::build_ssh_command(host, &command);
        let mut lines = Vec::new();
        let result = output::run(command, Duration::from_secs(30), &input, secret, |line| {
            lines.push(line);
        })
        .map_err(|error| format!("Could not preview APK removal: {error}"))?;
        for line in &lines {
            report(ActionEvent::Output(line.clone()));
        }
        if !result.status.success() {
            let detail = String::from_utf8_lossy(&result.stderr);
            return Err(format!("APK removal preview failed ({}): {detail}", result.status));
        }
        check_apk_removal(&packages, lines.iter().map(String::as_str))?;
        report(ActionEvent::Output(format!(
            "APK preview confirms only component-owned removals for {display_packages}."
        )));
    }
    Ok(())
}

fn apt_removal_packages(command: &str) -> Result<Vec<String>, String> {
    let mut tokens = command.split_ascii_whitespace();
    if !tokens.any(|token| matches!(token, "remove" | "purge")) {
        return Err("The approved APT plan is missing its removal action.".into());
    }
    if tokens.next() != Some("-y") {
        return Err("The approved APT removal has unexpected arguments.".into());
    }
    let packages = tokens.map(str::to_owned).collect::<Vec<_>>();
    if packages.is_empty() || packages.iter().any(|package| !valid_apt_package_name(package)) {
        return Err("The approved APT removal has an invalid package list.".into());
    }
    Ok(packages)
}

fn apk_removal_packages(command: &str) -> Result<Vec<String>, String> {
    let tokens = command.split_ascii_whitespace().collect::<Vec<_>>();
    if tokens.get(..4) != Some(["sudo", "apk", "--no-network", "del"].as_slice()) {
        return Err("The approved APK plan has unexpected removal arguments.".into());
    }
    let packages = tokens[4..].iter().map(|token| (*token).to_owned()).collect::<Vec<_>>();
    if packages.is_empty()
        || packages.iter().any(|package| {
            package.is_empty()
                || !package.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || b"+._-".contains(&byte)
                })
        })
    {
        return Err("The approved APK removal has an invalid package list.".into());
    }
    Ok(packages)
}

fn check_apk_removal<'a>(packages: &[String], lines: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    let allowed = packages.iter().map(String::as_str).collect::<std::collections::HashSet<_>>();
    let primary = packages.first().ok_or("The approved APK removal package list is empty.")?;
    let mut removed = std::collections::HashSet::new();
    let mut operation_total = None;
    let mut operation_index = 0;
    for line in lines {
        if line.starts_with("Output limit reached") || line.starts_with("[Long output line omitted]") {
            return Err("APK preview exceeded the output limit.".into());
        }
        if !line.starts_with('(') || !line.contains(") ") {
            continue;
        }
        let (sequence, operation) = line
            .split_once(") ")
            .ok_or("APK preview returned a malformed package operation.")?;
        let sequence = sequence
            .strip_prefix('(')
            .ok_or("APK preview returned a malformed package operation.")?;
        let (index, total) = sequence
            .split_once('/')
            .ok_or("APK preview returned a malformed package operation.")?;
        let (Ok(index), Ok(total)) = (index.parse::<usize>(), total.parse::<usize>()) else {
            return Err("APK preview returned a malformed package operation sequence.".into());
        };
        if index == 0 || total == 0 || index != operation_index + 1
            || operation_total.is_some_and(|expected| expected != total)
        {
            return Err("APK preview returned an invalid package operation sequence.".into());
        }
        operation_index = index;
        operation_total = Some(total);
        let mut fields = operation.split_ascii_whitespace();
        match fields.next() {
            Some("Purging" | "Removing") => {
                let package = fields.next().unwrap_or_default();
                if !allowed.contains(package) || !removed.insert(package) {
                    let detail = line.escape_debug().take(200).collect::<String>();
                    return Err(format!("APK preview includes an unapproved package operation: {detail}"));
                }
            }
            Some(_) => {
                let detail = line.escape_debug().take(200).collect::<String>();
                return Err(format!("APK preview includes an unapproved package operation: {detail}"));
            }
            None => return Err("APK preview returned an empty package operation.".into()),
        }
    }
    if operation_total != Some(operation_index) || !removed.contains(primary.as_str()) {
        return Err(format!(
            "APK preview did not confirm removal of the selected package {primary}."
        ));
    }
    Ok(())
}

fn check_apt_removal<'a>(packages: &[String], purge: bool, lines: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    let mut removals = std::collections::BTreeSet::new();
    for line in lines {
        let mut fields = line.split_ascii_whitespace();
        match fields.next() {
            Some(operation) if operation == if purge { "Purg" } else { "Remv" } => {
                let package = fields.next().unwrap_or_default();
                if !packages.iter().any(|expected| expected == package)
                    || !removals.insert(package.to_owned())
                {
                    let operation = line.escape_debug().take(200).collect::<String>();
                    return Err(format!("APT preview includes an unapproved operation: {operation}"));
                }
            }
            Some("Purg" | "Remv" | "Inst" | "Conf") => {
                let operation = line.escape_debug().take(200).collect::<String>();
                return Err(format!("APT preview includes an unapproved operation: {operation}"));
            }
            _ if line.starts_with("Output limit reached") || line.starts_with("[Long output line omitted]") => {
                return Err("APT preview exceeded the output limit.".into());
            }
            _ => {}
        }
    }
    if removals.len() == packages.len() && packages.iter().all(|package| removals.contains(package)) {
        Ok(())
    } else {
        Err(format!("APT preview could not confirm removal of {} only.", packages.join(", ")))
    }
}
