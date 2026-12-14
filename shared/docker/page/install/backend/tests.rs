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
        ("ubuntu", "26.10", "x86_64", true),
        ("debian", "13", "s390x", false),
        ("debian", "11", "x86_64", false),
        ("raspbian", "12", "armv7l", true),
        ("raspbian", "13", "armv6l", false),
    ] {
        let input = format!("platform=linux\nid={id}\nversion={version}\narch={arch}\nmanager=apt-get\ninit=systemd\nprivilege=root\ndocker=no");
        let facts = Facts::parse(input.as_bytes()).unwrap();
        for mode in [Mode::Engine, Mode::Cli] {
            assert_eq!(Plan::build(&facts, mode, true).is_ok(), valid);
        }
    }
}
