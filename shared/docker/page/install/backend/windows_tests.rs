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
