fn parse_registry(input: &str) -> Option<Registry> {
    let registry: Registry = serde_json::from_str(input).ok()?;
    if registry.schema_version != 6 || registry.targets.is_empty() {
        return None;
    }
    let mut ids = HashSet::new();
    let mut windows_builds = HashSet::new();
    for target in &registry.targets {
        let is_apt_target =
            !target.apt_rdp_packages.is_empty() || !target.apt_vnc_packages.is_empty();
        let is_apk_target =
            !target.apk_rdp_packages.is_empty() || !target.apk_vnc_packages.is_empty();
        let is_rpm_rdp_target = matches!(target.family, Family::Rhel | Family::Fedora)
            && target.rdp_support != "Manual only";
        if (is_apt_target && !matches!(target.family, Family::Debian))
            || (is_apk_target && !matches!(target.family, Family::Alpine))
            || (matches!(target.family, Family::Debian)
                && ((target.rdp_support != "Manual only" && target.apt_rdp_packages.is_empty())
                    || (target.vnc_support != "Manual only" && target.apt_vnc_packages.is_empty())))
            || (is_apt_target
                && (target.apt_rdp_packages.first().map(String::as_str)
                    != target.rdp_package.as_deref()
                    || target.apt_vnc_packages.first().map(String::as_str)
                        != target.vnc_package.as_deref()
                    || target.apt_rdp_packages.is_empty()
                    || target.apt_vnc_packages.is_empty()))
            || [&target.apt_rdp_packages, &target.apt_vnc_packages]
                .into_iter()
                .flatten()
                .any(|package| {
                    !package.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                        || !package.bytes().all(|byte| {
                            byte.is_ascii_lowercase()
                                || byte.is_ascii_digit()
                                || b".-".contains(&byte)
                        })
                })
            || (is_rpm_rdp_target
                && target
                    .rdp_install_packages
                    .as_deref()
                    .map_or(true, |packages| {
                        packages.split_ascii_whitespace().next()
                            != target.rdp_package.as_deref()
                    }))
            || (is_rpm_rdp_target
                && !target
                    .rdp_optional_packages
                    .iter()
                    .any(|package| package == "xrdp-selinux"))
            || target.rdp_install_packages.as_deref().is_some_and(|packages| {
                !matches!(target.family, Family::Rhel | Family::Fedora)
                    || packages.split_ascii_whitespace().any(|package| {
                        package.is_empty()
                            || !package
                                .bytes()
                                .all(|byte| byte.is_ascii_alphanumeric() || b"+._-".contains(&byte))
                    })
            })
            || (matches!(target.family, Family::Alpine)
                && ((target.rdp_support != "Manual only" && target.apk_rdp_packages.is_empty())
                    || (target.vnc_support != "Manual only" && target.apk_vnc_packages.is_empty())))
            || (is_apk_target
                && (target.apk_rdp_packages.first().map(String::as_str)
                    != target.rdp_package.as_deref()
                    || target.apk_vnc_packages.first().map(String::as_str)
                        != target.vnc_package.as_deref()))
            || [&target.apk_rdp_packages, &target.apk_vnc_packages]
                .into_iter()
                .flatten()
                .any(|package| {
                    !package.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                        || !package.bytes().all(|byte| {
                            byte.is_ascii_lowercase()
                                || byte.is_ascii_digit()
                                || b".-".contains(&byte)
                        })
                })
            || target.rdp_optional_packages.iter().any(|optional| {
                !target.rdp_install_packages.as_deref().is_some_and(|packages| {
                    packages.split_ascii_whitespace().any(|package| package == optional)
                }) || !optional
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"+._-".contains(&byte))
            })
            || (target.rdp_yum_package.is_some() && !matches!(target.family, Family::Rhel))
            || (!matches!(target.family, Family::Windows)
                && target.rdp_support != "Manual only"
                && target.rdp_package.is_none())
            || (!matches!(target.family, Family::Windows)
                && target.vnc_support != "Manual only"
                && target.vnc_package.is_none())
            || [&target.rdp_package, &target.vnc_package]
                .into_iter()
                .flatten()
                .any(|package| {
                    package.is_empty()
                        || !package
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b"+._-".contains(&byte))
                })
            || target.rdp_yum_package.as_deref().is_some_and(|package| {
                package.is_empty()
                    || !package
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"+._-".contains(&byte))
            })
            || target.xfce_package.as_deref().is_some_and(|package| {
                !matches!(
                    (&target.family, package),
                    (Family::Debian, "xfce4" | "kali-desktop-xfce") | (Family::Alpine | Family::Arch, "xfce4") | (Family::Suse, "xfce")
                )
            })
            || target.name.trim().is_empty()
            || target.manual_note.trim().is_empty()
            || !(1..=14).contains(&target.priority)
            || !["Easy", "Medium", "Hard", "Very hard"].contains(&target.rdp_difficulty.as_str())
            || !["Easy", "Medium", "Hard", "Very hard"].contains(&target.vnc_difficulty.as_str())
            || target.rdp_service.trim().is_empty()
            || target.vnc_service.trim().is_empty()
            || target.rdp_audio.trim().is_empty()
            || !["Experimental", "Manual only"].contains(&target.rdp_support.as_str())
            || !["Experimental", "Manual only"].contains(&target.vnc_support.as_str())
            || target.id.is_empty()
            || !(target
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
            || target
                .name_contains
                .as_ref()
                .is_some_and(|name| name.trim().is_empty())
            || usize::from(target.rolling)
                + usize::from(!target.releases.is_empty())
                + usize::from(!target.majors.is_empty())
                != 1
        {
            return None;
        }
        let mut versions = HashSet::new();
        if !target.releases.iter().chain(&target.majors).all(|version| {
            version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
                && versions.insert(version)
        }) || (!target.majors.is_empty()
            && (!matches!(target.family, Family::Rhel)
                || target.majors.iter().any(|major| major.contains('.'))))
        {
            return None;
        }
        if target.id == "windows" {
            if !matches!(target.family, Family::Windows)
                || target.name_contains.is_none()
                || target.releases.is_empty()
                || !target
                    .releases
                    .iter()
                    .all(|build| {
                        windows_builds.insert((
                            build.clone(),
                            target.name_contains.as_deref().unwrap_or_default().to_owned(),
                        ))
                    })
            {
                return None;
            }
        } else if matches!(target.family, Family::Windows) || !ids.insert(&target.id) {
            return None;
        }
    }
    Some(registry)
}
