impl LauncherApp {
    fn sample_frame_processes(&mut self, ctx: &Context, any_running: bool) {
        // Sample all process CPU counters once per interval; every consumer reads this snapshot.
        let show_other_metrics = self.show_other_process_metrics && self.active_tab == "overview";
        if (any_running || show_other_metrics) && self.last_poll.elapsed() >= std::time::Duration::from_millis(2000) {
            crate::service::refresh_process_metrics(&mut self.sys);
            for s in &mut self.services {
                s.poll_status(&self.sys);
            }
            self.last_poll = Instant::now();
        }

        // Read the shared sample for other listening processes when metrics are enabled (every 2s)
        if show_other_metrics {
            ctx.request_repaint_after(std::time::Duration::from_millis(2000));
            if self.other_metrics.is_empty() || self.last_other_poll.elapsed() >= std::time::Duration::from_millis(2000) {
                let listeners = self.scanner.get_listeners();
                let pids: Vec<u32> = listeners.iter().filter_map(|l| l.pid).collect();
                if !pids.is_empty() {
                    for &pid in &pids {
                        let s_pid = sysinfo::Pid::from_u32(pid);
                        let cpu = self.sys.process(s_pid).map(|p| p.cpu_usage()).unwrap_or(0.0);
                        #[cfg(target_os = "linux")]
                        let mem = (crate::service::get_proc_rss_kb_linux(pid) as f32) / 1024.0;
                        #[cfg(not(target_os = "linux"))]
                        let mem = self.sys.process(s_pid).map(|p| (p.memory() as f32) / (1024.0 * 1024.0)).unwrap_or(0.0);
                        self.other_metrics.insert(pid, (cpu, mem));
                    }
                }
                self.last_other_poll = Instant::now();
            }
        } else if !self.show_other_process_metrics && !self.other_metrics.is_empty() {
            self.other_metrics.clear();
        }
    }
}
