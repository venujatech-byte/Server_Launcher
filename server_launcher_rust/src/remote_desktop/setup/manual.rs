use super::super::credentials::DesktopProtocol;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ManualInstructions {
    pub install: Vec<String>,
    pub start: Vec<String>,
    pub verify: Vec<String>,
    pub note: &'static str,
}

pub(crate) fn instructions(
    os_id: Option<&str>,
    protocol: DesktopProtocol,
    port: u16,
) -> Option<ManualInstructions> {
    if os_id == Some("windows") && port != 0 {
        return Some(match protocol {
            DesktopProtocol::Rdp => ManualInstructions {
                install: vec![],
                start: vec!["Start-Process ms-settings:remotedesktop".into()],
                verify: vec![
                    "Get-Service TermService".into(),
                    format!("Get-NetTCPConnection -State Listen -LocalPort {port}"),
                ],
                note: "Open Remote Desktop settings on the Windows PC and review access before enabling it. Windows Home cannot host Microsoft Remote Desktop.",
            },
            DesktopProtocol::Vnc => ManualInstructions {
                install: vec![],
                start: vec![],
                verify: vec![format!("Get-NetTCPConnection -State Listen -LocalPort {port}")],
                note: "Use your VNC vendor's Windows installer and service controls. Set a password in the vendor's configuration before starting its service.",
            },
        });
    }
    if !matches!(os_id, Some("ubuntu" | "debian")) || port == 0 {
        return None;
    }

    Some(match protocol {
        DesktopProtocol::Rdp => ManualInstructions {
            install: vec![
                "sudo apt-get update".into(),
                "sudo apt-get install xrdp".into(),
            ],
            start: vec!["sudo systemctl start xrdp.service".into()],
            verify: vec![
                "systemctl status xrdp.service --no-pager".into(),
                format!("ss -ltn | grep ':{port}'"),
            ],
            note: "A graphical desktop session is required. xrdp uses its configured port (normally 3389); review your installed xrdp.ini before changing a custom port. The app will not change firewall or cloud security rules.",
        },
        DesktopProtocol::Vnc => {
            let display = port
                .checked_sub(5900)
                .filter(|display| (1..=99).contains(display))
                .unwrap_or(1);
            ManualInstructions {
                install: vec![
                    "sudo apt-get update".into(),
                    "sudo apt-get install tigervnc-standalone-server".into(),
                ],
                start: vec![
                    "vncpasswd".into(),
                    format!("vncserver :{display} -rfbport {port} -localhost yes -geometry 1920x1080 -depth 24"),
                ],
                verify: vec![
                    "vncserver -list".into(),
                    format!("ss -ltn | grep ':{port}'"),
                ],
                note: "Run as the intended desktop user, not root. Classic VNC passwords use at most eight bytes. The SSH tunnel is recommended; this server is bound to localhost. A desktop startup script may be needed for a usable session.",
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_verified_debian_family_commands_and_preserves_selected_vnc_port() {
        let vnc = instructions(Some("ubuntu"), DesktopProtocol::Vnc, 5901).unwrap();
        assert!(vnc.install.iter().any(|command| command.contains("tigervnc-standalone-server")));
        assert!(vnc.start.iter().any(|command| command.contains("-rfbport 5901")));
        assert!(vnc.start.iter().any(|command| command.contains("-localhost yes")));
        let display_two = instructions(Some("ubuntu"), DesktopProtocol::Vnc, 5902).unwrap();
        assert!(display_two.start.iter().any(|command| command.contains("vncserver :2")));

        let rdp = instructions(Some("debian"), DesktopProtocol::Rdp, 3389).unwrap();
        assert!(rdp.start.iter().any(|command| command.contains("xrdp.service")));
        let custom_port = instructions(Some("ubuntu"), DesktopProtocol::Rdp, 3390).unwrap();
        assert!(custom_port.verify.iter().any(|command| command.contains(":3390")));
    }

    #[test]
    fn leaves_unknown_distributions_manual_only() {
        assert!(instructions(Some("fedora"), DesktopProtocol::Rdp, 3389).is_none());
        assert!(instructions(None, DesktopProtocol::Vnc, 5901).is_none());
        assert!(instructions(Some("ubuntu"), DesktopProtocol::Vnc, 0).is_none());
    }
}
