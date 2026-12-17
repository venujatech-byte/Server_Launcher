//! Windows Docker installer plans only. No external commands are run.
use super::*;

fn windows(arch: &str, product: u32, build: u32) -> Facts {
    let scan = format!("platform=windows\nid=windows\narch={arch}\nproduct_type={product}\nbuild={build}\nmanager=winget\ndocker=no\n");
    Facts::parse(scan.as_bytes()).unwrap()
}

#[test]
fn desktop_distinguishes_windows_10_from_early_windows_11() {
    for arch in ["AMD64", "x64", "ARM64"] {
        for build in [19044, 19045, 22000, 22621, 22631, 26100] {
            let facts = windows(arch, 1, build);
            let plan = Plan::build(&facts, Mode::Engine, false);
            assert_eq!(plan.is_ok(), [19045, 22631, 26100].contains(&build));
            assert!(Plan::build(&facts, Mode::Engine, true).is_err());
        }
    }
    for facts in [windows("x86", 1, 26100), windows("AMD64", 2, 26100), windows("ARM64", 3, 26100)] {
        assert!(Plan::build(&facts, Mode::Engine, false).is_err());
    }
}

#[test]
fn desktop_preflights_wsl_and_reuses_an_existing_install() {
    let mut facts = windows("AMD64", 1, 26100);
    facts.engine_installed = true;
    let plan = Plan::build(&facts, Mode::Engine, false).unwrap();
    assert_eq!(plan.steps.len(), 2);
    let setup = plan.steps[0].script;
    for check in ["LanmanServer", "8GB", "HypervisorPresent", "2.1.5", "--install --no-distribution", "--update"] {
        assert!(setup.find(check).unwrap() < setup.find("-Verb RunAs").unwrap());
    }
    assert!(!setup.contains("Set-Service"));
    let verify = plan.steps[1].script;
    assert!(verify.contains("if (Test-DesktopReady)"));
    assert!(verify.contains("--context desktop-linux info"));
    assert!(!plan.steps.iter().any(|s| s.script.contains("Invoke-WebRequest")));
}

#[test]
fn winget_cli_has_its_own_os_and_architecture_limits() {
    for facts in [windows("ARM64", 1, 26100), windows("AMD64", 1, 17763), windows("x64", 3, 26100)] {
        let plan = Plan::build(&facts, Mode::Cli, false).unwrap();
        assert_eq!(plan.steps.len(), 2);
        assert!(plan.steps[0].script.contains("--id Docker.DockerCLI --exact --source winget --scope user"));
        assert!(plan.steps[1].script.contains("WinGet\\Links\\docker.exe"));
    }
    for facts in [windows("AMD64", 1, 17134), windows("AMD64", 3, 20348), windows("x86", 1, 26100)] {
        assert!(Plan::build(&facts, Mode::Cli, false).is_err());
    }
    let mut facts = windows("ARM64", 1, 26100);
    facts.manager.clear();
    assert!(Plan::build(&facts, Mode::Cli, false).is_err());
}
