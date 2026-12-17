#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unused_apt_preview_keeps_exact_package_names() {
        assert_eq!(
            parse_unused_apt_packages("Reading package lists…\nRemv libfuse2t64:amd64 [2.9]\nRemv tigervnc-common [1.13]\n").unwrap(),
            ["libfuse2t64:amd64", "tigervnc-common"],
        );
        assert!(parse_unused_apt_packages("Remv -y").is_err());
        assert!(parse_unused_apt_packages("Inst openssh-server [1]").is_err());
    }

    #[test]
    fn apt_preview_requires_only_the_approved_removal() {
        let one = vec!["xrdp".to_owned()];
        assert!(check_apt_removal(&one, false, ["Remv xrdp [1.0]"]).is_ok());
        assert!(check_apt_removal(&one, true, ["Purg xrdp [1.0]"]).is_ok());
        assert!(check_apt_removal(&one, true, ["Purg xrdp [1.0]", "Remv xfce4"]).is_err());
        let several = vec!["xrdp".to_owned(), "xorgxrdp".to_owned()];
        assert!(check_apt_removal(
            &several,
            false,
            ["Remv xrdp [1.0]", "Remv xorgxrdp [1.0]"]
        )
        .is_ok());
        for extra in ["Remv xorgxrdp [1.0]", "Remv xfce4 [1.0]", "Purg xrdp [1.0]", "Conf xfce4", "Output limit reached"] {
            assert!(check_apt_removal(&one, false, ["Remv xrdp [1.0]", extra]).is_err());
        }
        assert!(check_apt_removal(&one, false, ["Nothing to do"]).is_err());
        assert_eq!(
            apt_removal_packages(
                "sudo apt-get -o DPkg::Lock::Timeout=60 remove -y xrdp xorgxrdp"
            )
            .unwrap(),
            ["xrdp", "xorgxrdp"]
        );
    }

    #[test]
    fn apk_preview_rejects_unowned_or_non_removal_operations() {
        let approved = vec!["tigervnc".to_owned(), "tigervnc-openrc".to_owned()];
        assert!(check_apk_removal(
            &approved,
            ["(1/2) Purging tigervnc (1.16.2-r0)", "(2/2) Purging tigervnc-openrc (1.16.2-r0)"]
        )
        .is_ok());
        assert!(check_apk_removal(
            &approved,
            ["(1/2) Purging tigervnc (1.16.2-r0)", "(2/2) Purging libx11 (1.8.0-r0)"]
        )
        .is_err());
        assert!(check_apk_removal(
            &approved,
            ["(1/2) Purging tigervnc (1.16.2-r0)", "(2/2) Installing libx11 (1.8.0-r0)"]
        )
        .is_err());
        assert!(check_apk_removal(&approved, ["OK: 100 MiB in 50 packages"]).is_err());
        let observed = [
            "(1/7) Purging apk-tools (3.0.9-r0)",
            "(2/7) Purging ca-certificates-bundle (20261020-r0)",
            "(3/7) Purging libapk (3.0.9-r0)",
            "(4/7) Purging ssl_client (1.37.0-r30)",
            "(5/7) Purging zlib (1.3.2-r1)",
            "(6/7) Purging libssl3 (3.5.9-r0)",
            "(7/7) Purging libcrypto3 (3.5.9-r0)",
        ];
        assert!(check_apk_removal(&["apk-tools".into()], observed).is_err());
        assert!(check_apk_removal(
            &observed
                .iter()
                .filter_map(|line| line.split_ascii_whitespace().nth(2))
                .map(str::to_owned)
                .collect::<Vec<_>>(),
            observed
        )
        .is_ok());
        assert_eq!(
            apk_removal_packages("sudo apk --no-network del tigervnc tigervnc-openrc").unwrap(),
            ["tigervnc", "tigervnc-openrc"]
        );
        assert!(apk_removal_packages("sudo apk --no-network del tigervnc; id").is_err());
    }

    #[test]
    fn accepts_only_simple_fixed_plan_commands() {
        assert_eq!(
            parse_fixed_command("sudo systemctl enable --now xrdp.service").unwrap(),
            ("systemctl", vec!["enable", "--now", "xrdp.service"])
        );
        assert_eq!(
            parse_fixed_command(
                "sudo env DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=60 install -y xrdp"
            )
            .unwrap(),
            (
                "env",
                vec![
                    "DEBIAN_FRONTEND=noninteractive",
                    "apt-get",
                    "-o",
                    "DPkg::Lock::Timeout=60",
                    "install",
                    "-y",
                    "xrdp"
                ]
            )
        );
        for hostile in [
            "sudo systemctl start xrdp; id",
            "sudo systemctl $(id)",
            "sudo sh -c `id`",
        ] {
            assert!(parse_fixed_command(hostile).is_err());
        }
    }

    #[test]
    fn reviewed_command_matches_the_sudo_mode_that_will_run() {
        let step = super::super::plan::ActionStep {
            id: "start",
            title: "Start xrdp",
            command: "sudo systemctl start xrdp.service".into(),
            effect: "Starts xrdp now.",
            needs_root: true,
            undo_note: "Can be stopped again.",
        };
        assert_eq!(command_for_step(&step, true, false).unwrap(), "'systemctl' 'start' 'xrdp.service'");
        assert_eq!(command_for_step(&step, false, false).unwrap(), "sudo -n -- 'systemctl' 'start' 'xrdp.service'");
        assert_eq!(command_for_step(&step, false, true).unwrap(), "sudo -k -S -p '' -- 'systemctl' 'start' 'xrdp.service'");
    }

    #[test]
    fn linux_rdp_session_dispatch_accepts_only_reviewed_templates() {
        for (mode, marker) in [
            ("el", ".Xclients"),
            ("suse", ".xsession"),
            ("alpine", ".xinitrc"),
        ] {
            let step = super::super::plan::ActionStep {
                id: "rdp-xsession",
                title: "Create the user session file",
                command: format!("setup-rdp-xsession {mode}").into(),
                effect: "Creates the session file after checking the installed handoff.",
                needs_root: false,
                undo_note: "Remove only if unchanged.",
            };
            let command = command_for_step(&step, false, false).unwrap();
            assert!(command.ends_with(&format!(" setup-rdp-xsession {mode}")));
            assert!(command.contains(marker));
        }
    }

    #[test]
    fn owned_session_removal_dispatch_accepts_only_fixed_templates() {
        for (command, marker) in [
            ("remove-rdp-xsession alpine", "setup-rdp-xsession remove alpine"),
            ("remove-vnc-xstartup rpm-xdg", "setup-vnc-xstartup remove rpm-xdg"),
        ] {
            let step = super::super::plan::ActionStep {
                id: "remove-session",
                title: "Remove unchanged session files",
                command: command.into(),
                effect: "Removes only unchanged owned session files.",
                needs_root: false,
                undo_note: "Recreate from manual instructions.",
            };
            assert!(command_for_step(&step, false, false).unwrap().ends_with(marker));
        }
    }

    #[test]
    fn action_output_keeps_only_a_bounded_unicode_safe_tail() {
        assert_eq!(output_tail("αβγδε", 3), "γδε");
        assert_eq!(output_tail("short", 20), "short");
    }

    #[test]
    fn action_output_redacts_the_operation_password() {
        assert_eq!(
            redact_secret("received hunter2 from remote", Some("hunter2")),
            "received [redacted] from remote"
        );
        assert_eq!(redact_secret("ordinary output", Some("")), "ordinary output");
    }

    #[test]
    fn recognizes_sudo_authentication_failures_for_retry() {
        assert!(crate::systemd::needs_sudo_password("sudo: 1 incorrect password attempt"));
        assert!(!crate::systemd::needs_sudo_password("user is not in the sudoers file"));
    }

    #[cfg(unix)]
    fn fake_output(code: i32, stdout: &[u8], stderr: &[u8]) -> std::process::Output {
        use std::os::unix::process::ExitStatusExt;
        std::process::Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: stdout.to_vec(),
            stderr: stderr.to_vec(),
        }
    }

    #[cfg(unix)]
    fn sample_two_step_plan() -> ActionPlan {
        ActionPlan {
            summary: "Start xrdp",
            steps: vec![
                super::super::plan::ActionStep {
                    id: "start-sesman",
                    title: "Start xrdp-sesman",
                    command: "sudo systemctl start xrdp-sesman.service".into(),
                    effect: "Starts sesman",
                    needs_root: true,
                    undo_note: "Stop sesman",
                },
                super::super::plan::ActionStep {
                    id: "start-xrdp",
                    title: "Start xrdp",
                    command: "sudo systemctl start xrdp.service".into(),
                    effect: "Starts xrdp",
                    needs_root: true,
                    undo_note: "Stop xrdp",
                },
            ],
            warnings: vec![],
        }
    }

    #[cfg(unix)]
    #[test]
    fn invalid_later_command_prevents_all_steps_from_running() {
        let mut plan = sample_two_step_plan();
        plan.steps[1].command = "sudo systemctl start xrdp.service && true".into();
        let error = run_approved_plan_with(
            true,
            &plan,
            None,
            None,
            &AtomicBool::new(false),
            |_| panic!("invalid plan emitted an action event"),
            |_, _, _| panic!("invalid plan reached the runner"),
        )
        .unwrap_err();
        assert!(error.starts_with("Start xrdp:"));
    }

    #[cfg(unix)]
    #[test]
    fn fake_runner_emits_ordered_events_and_redacts_password() {
        let plan = sample_two_step_plan();
        let cancel = AtomicBool::new(false);
        let mut events = Vec::new();
        let mut seen_commands = Vec::new();
        let completed = run_approved_plan_with(
            false,
            &plan,
            Some(Zeroizing::new("hunter2".into())),
            None,
            &cancel,
            |event| match event {
                ActionEvent::StepStarted { index, total, title } => {
                    events.push(format!("start:{index}/{total}:{title}"));
                }
                ActionEvent::StepFinished { index, total, title, output } => {
                    assert!(!output.contains("hunter2"));
                    events.push(format!("finish:{index}/{total}:{title}:{output}"));
                }
                _ => {}
            },
            |cmd, _timeout, input| {
                assert!(!cmd.contains("hunter2"));
                assert_eq!(input, b"hunter2\n");
                seen_commands.push(cmd.to_owned());
                Ok(fake_output(0, b"ok hunter2", b""))
            },
        )
        .unwrap();
        assert_eq!(completed, 2);
        assert_eq!(seen_commands.len(), 2);
        assert_eq!(
            events,
            vec![
                "start:1/2:Start xrdp-sesman",
                "finish:1/2:Start xrdp-sesman:ok [redacted]",
                "start:2/2:Start xrdp",
                "finish:2/2:Start xrdp:ok [redacted]",
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn package_steps_outlast_the_apt_lock_wait() {
        for id in ["package-index", "install", "uninstall"] {
            let mut plan = sample_two_step_plan();
            plan.steps.truncate(1);
            plan.steps[0].id = id;
            let completed = run_approved_plan_with(
                true,
                &plan,
                None,
                None,
                &AtomicBool::new(false),
                |_| {},
                |_, timeout, _| {
                    assert!(timeout > Duration::from_secs(60));
                    Ok(fake_output(0, b"", b""))
                },
            )
            .unwrap();
            assert_eq!(completed, 1);
        }
    }

    #[cfg(unix)]
    #[test]
    fn fake_runner_reports_failure_and_cancellation_between_steps() {
        let plan = sample_two_step_plan();
        let cancel = AtomicBool::new(false);
        let err = run_approved_plan_with(
            false,
            &plan,
            Some(Zeroizing::new("hunter2".into())),
            None,
            &cancel,
            |_| {},
            |_cmd, _timeout, _input| Ok(fake_output(1, b"", b"denied hunter2")),
        )
        .unwrap_err();
        assert!(err.contains("Start xrdp-sesman failed"));
        assert!(!err.contains("hunter2"));

        let cancel_mid = AtomicBool::new(false);
        let err = run_approved_plan_with(
            false,
            &plan,
            None,
            None,
            &cancel_mid,
            |_| {},
            |_cmd, _timeout, _input| {
                cancel_mid.store(true, Ordering::Relaxed);
                Ok(fake_output(0, b"done", b""))
            },
        )
        .unwrap_err();
        assert_eq!(err, "Cancelled after 1 completed step(s).");
    }

    #[cfg(unix)]
    #[test]
    fn cancellation_is_reported_when_final_optional_cleanup_fails() {
        let mut plan = sample_two_step_plan();
        plan.steps[0].id = "uninstall";
        plan.steps[0].command = "sudo apt-get remove -y xfce4".into();
        plan.steps[1].id = "delete-xfce-data";
        plan.steps[1].command = "setup-delete-xfce-data".into();
        plan.steps[1].needs_root = false;

        for cleanup_result in [
            Ok(fake_output(1, b"", b"cleanup failed")),
            Err(std::io::Error::other("cleanup failed")),
        ] {
            let cancel = AtomicBool::new(false);
            let mut cleanup_result = Some(cleanup_result);
            let result = run_approved_plan_with(
                false,
                &plan,
                None,
                None,
                &cancel,
                |_| {},
                |command, _, _| {
                    if command.ends_with(" delete-data") {
                        cancel.store(true, Ordering::Relaxed);
                        cleanup_result.take().unwrap()
                    } else {
                        Ok(fake_output(0, b"", b""))
                    }
                },
            );
            assert_eq!(result.unwrap_err(), "Cancelled after 1 completed step(s).");
        }
    }

    #[cfg(unix)]
    #[test]
    fn vnc_password_is_sent_only_on_stdin_and_redacted_from_output() {
        let plan = ActionPlan {
            summary: "Set VNC password",
            steps: vec![super::super::plan::ActionStep {
                id: "vnc-password",
                title: "Create VNC password file",
                command: "setup-vnc-password legacy".into(),
                effect: "Writes TigerVNC's obfuscated password file.",
                needs_root: false,
                undo_note: "Remove it after stopping sessions.",
            }],
            warnings: vec![],
        };
        let mut output = String::new();
        run_approved_plan_with(
            false,
            &plan,
            None,
            Some(Zeroizing::new("secret7".into())),
            &AtomicBool::new(false),
            |event| {
                if let ActionEvent::StepFinished { output: text, .. } = event {
                    output = text;
                }
            },
            |command, _, input| {
                assert!(!command.contains("secret7"));
                assert_eq!(input, b"secret7\n");
                Ok(fake_output(0, b"created with secret7", b""))
            },
        ).unwrap();
        assert_eq!(output, "created with [redacted]");
    }
}
