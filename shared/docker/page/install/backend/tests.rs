//! Tests for platform detection, installation eligibility and command plans.

use super::*;

#[test]
fn detected_platform_gates_install_commands() {
    let facts = Facts::parse(b"platform=linux\nid=ubuntu\nversion=24.04\narch=aarch64\nmanager=apt-get\nprivilege=sudo\ndocker=no\n").unwrap();
    let plan = Plan::build(&facts, Mode::Cli, true).unwrap();
    assert!(plan.accepts_password());
    assert!(plan.commands(true).next().unwrap().1.contains("'-S'"));
    assert!(Plan::build(
        &Facts {
            installed: true,
            ..facts
        },
        Mode::Cli,
        true
    )
    .is_err());
    let facts =
        Facts::parse(b"platform=windows\nid=windows\narch=ARM64\nmanager=winget\ndocker=no\n")
            .unwrap();
    assert!(Plan::build(&facts, Mode::Cli, false).is_err());
}

#[test]
fn full_install_with_existing_cli_installs_and_verifies_the_engine() {
    let facts = Facts::parse(b"platform=linux\nid=debian\nversion=13\narch=aarch64\nmanager=apt-get\ninit=systemd\nprivilege=sudo\ndocker=yes\n").unwrap();
    let plan = Plan::build(&facts, Mode::Engine, true).unwrap();
    let commands = plan
        .commands(false)
        .map(|(_, command)| command)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(commands.contains("containerd.io docker-buildx-plugin docker-compose-plugin"));
    assert!(commands.contains("systemctl enable --now docker.service"));
    assert!(commands.contains("docker --host unix:///var/run/docker.sock version"));
    for plugin in ["compose", "buildx"] {
        assert!(commands.contains(&format!("docker --host unix:///var/run/docker.sock {plugin} version")));
    }
    let existing = Facts {
        engine_installed: true,
        ..facts
    };
    let start = Plan::build(&existing, Mode::Engine, true).unwrap();
    assert_eq!(start.action, "Start Docker");
    assert!(!start
        .commands(false)
        .any(|(_, command)| command.contains("apt-get")));
}

#[test]
fn desktop_is_only_offered_for_supported_local_windows_clients() {
    let facts = Facts::parse(
        b"platform=windows\nid=windows\narch=AMD64\nproduct_type=1\nbuild=22631\ndocker=no\n",
    )
    .unwrap();
    let plan = Plan::build(&facts, Mode::Engine, false).unwrap();
    for plugin in ["compose", "buildx"] {
        let check = format!("$cli --context desktop-linux {plugin} version");
        assert!(plan.steps.iter().any(|step| step.script.contains(&check)));
    }
    assert!(plan
        .commands(false)
        .any(|(_, command)| command.contains("Get-AuthenticodeSignature")));
    assert!(Plan::build(&facts, Mode::Engine, true).is_err());
    assert!(Plan::build(
        &Facts {
            product_type: Some(3),
            ..facts
        },
        Mode::Engine,
        false
    )
    .is_err());
}


#[test]
fn apt_release_and_cpu_checks_apply_to_both_modes() {
    for (id, version, arch, valid) in [
        ("ubuntu", "22.04", "s390x", true),
        ("ubuntu", "26.04", "ppc64le", true),
        ("ubuntu", "26.04", "s390x", true),
        ("ubuntu", "26.10", "x86_64", true),
        ("ubuntu", "26.10", "aarch64", true),
        ("ubuntu", "26.10", "armv7l", true),
        ("ubuntu", "26.10", "ppc64le", false),
        ("ubuntu", "26.10", "s390x", false),
        ("debian", "13", "s390x", false),
        ("debian", "11", "x86_64", false),
        ("raspbian", "12", "armv7l", true),
        ("raspbian", "13", "armv6l", false),
    ] {
        let input = format!("platform=linux\nid={id}\nversion={version}\narch={arch}\nmanager=apt-get\ninit=systemd\nprivilege=root\ndocker=no");
        let facts = Facts::parse(input.as_bytes()).unwrap();
        for mode in [Mode::Engine, Mode::Cli] {
            assert_eq!(Plan::build(&facts, mode, true).is_ok(), valid, "{id} {version} {arch} {mode:?}");
        }
    }
}

#[test]
fn rpm_plans_share_a_signed_source_without_installing_engine_for_cli_only() {
    for (id, version, name, arch, valid) in [
        ("fedora", "44", "", "ppc64le", true),
        ("fedora", "45", "", "ppc64le", false),
        ("fedora", "45", "", "aarch64", true),
        ("fedora", "45", "", "x86_64", true),
        ("fedora", "43", "", "x86_64", false),
        ("centos", "9", "CentOS Stream 9", "x86_64", true),
        ("centos", "9", "CentOS", "x86_64", false),
        ("rhel", "9.5", "", "s390x", true),
        ("rocky", "10.1", "", "s390x", false),
        ("almalinux", "8.10", "", "x86_64", true),
        ("ol", "9.4", "", "aarch64", true),
    ] {
        let input = format!("platform=linux\nid={id}\nversion={version}\nname={name}\narch={arch}\nmanager=dnf\ninit=systemd\nprivilege=root\ndocker=no");
        let facts = Facts::parse(input.as_bytes()).unwrap();
        for mode in [Mode::Engine, Mode::Cli] {
            let plan = Plan::build(&facts, mode, true);
            assert_eq!(plan.is_ok(), valid, "{id} {version} {arch} {mode:?}");
            if let Ok(plan) = plan {
                assert!(plan.steps[0].script.contains("fingerprints"));
                let install = plan.steps[1].script;
                assert!(install.contains("docker-ce-cli"));
                assert_eq!(install.contains("containerd.io"), mode == Mode::Engine);
            }
        }
    }
}

#[test]
fn arch_and_alpine_preserve_cli_only_and_native_init_boundaries() {
    let input = b"platform=linux\nid=arch\nmanager=pacman\narch=x86_64\ninit=systemd\nprivilege=root\narchive_tools=yes\ndocker=no";
    let mut facts = Facts::parse(input).unwrap();
    let plan = Plan::build(&facts, Mode::Engine, false).unwrap();
    assert_eq!(
        plan.steps[0].script,
        "pacman -S --needed --noconfirm docker docker-buildx docker-compose"
    );
    let cli = Plan::build(&facts, Mode::Cli, false).unwrap();
    assert!(!cli.steps.iter().any(|step| step.script.contains("pacman")));
    facts.arch = "aarch64".into();
    assert!(Plan::build(&facts, Mode::Engine, false).is_err());

    let input = b"platform=linux\nid=alpine\nversion=3.25.0\nmanager=apk\narch=aarch64\ninit=openrc\nprivilege=doas\ndocker=no";
    let mut facts = Facts::parse(input).unwrap();
    let plan = Plan::build(&facts, Mode::Engine, true).unwrap();
    assert!(plan.steps[1].script.contains("docker-openrc docker-cli-compose docker-cli-buildx"));
    assert!(plan.steps[2].script.contains("rc-update add docker default"));
    let cli = Plan::build(&facts, Mode::Cli, true).unwrap();
    assert_eq!(cli.steps[1].script, "apk add docker-cli");
    facts.version = "3.25.0_alpha".into();
    assert!(Plan::build(&facts, Mode::Engine, true).is_err());
}

#[test]
fn standalone_uses_only_the_checked_cli_archive_member() {
    let verify = STATIC_CLI.find("sha256sum -c -").unwrap();
    let extract = STATIC_CLI.find("tar -xzf \"$archive\" bin/docker").unwrap();
    let publish = STATIC_CLI.find("ln -T --").unwrap();
    assert!(verify < extract && extract < publish);
    assert_eq!(STATIC_CLI.matches(") expected=").count(), 2);
    assert!(!STATIC_CLI.contains("find unpacked"));
}
