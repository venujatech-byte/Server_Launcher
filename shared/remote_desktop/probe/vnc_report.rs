impl ServerDetection {
    #[cfg(test)]
    fn valid_vnc_password(input: &zeroize::Zeroizing<String>) -> bool {
        let len = input.len();
        (6..=8).contains(&len)
    }

    fn report_owner(report: &super::setup::model::ServiceInventoryReport) -> String {
        report
            .vnc
            .displays
            .first()
            .and_then(|d| d.user.as_deref())
            .or(report.user.as_deref())
            .unwrap_or("unknown")
            .to_owned()
    }

    fn report_pid(report: &super::setup::model::ServiceInventoryReport) -> Option<u32> {
        report.vnc.listeners.first().and_then(|l| l.pid)
    }

    fn report_vnc_display(report: &super::setup::model::ServiceInventoryReport) -> Option<u8> {
        report
            .vnc
            .displays
            .first()
            .and_then(|d| d.display.strip_prefix(':'))
            .and_then(|n| n.parse::<u8>().ok())
    }
}
