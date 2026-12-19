use std::{
    borrow::Cow,
    io::Read,
    process::{Child, Stdio},
    sync::{Arc, Mutex, atomic::Ordering},
    thread,
};

use ironrdp::rdpsnd::{
    client::RdpsndClientHandler,
    pdu::{AudioFormat, WaveFormat},
};
use ironrdp_rdpsnd_native::cpal::RdpsndBackend;

use super::vnc::Connection;
use crate::config::SshRemoteHost;

// Use the SSH user's playback monitor. A monitor carries output audio only.
const CAPTURE: &str = r#"
[ "$(uname -s)" = Linux ] || exit 1
command -v parec >/dev/null && command -v pactl >/dev/null || exit 1
uid=$(id -u)
if [ -S "/run/user/$uid/pulse/native" ]; then
    export PULSE_SERVER="unix:/run/user/$uid/pulse/native"
fi
pactl info >/dev/null || exit 1
printf 'SL_VNC_AUDIO_1\n'
exec parec --raw --device=@DEFAULT_MONITOR@ --format=s16le --rate=48000 --channels=2 --latency-msec=50
"#;

pub(super) struct AudioPipe(Child);

impl Drop for AudioPipe {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) fn start(
    host: &SshRemoteHost,
    state: &Mutex<Connection>,
    ctx: egui::Context,
) -> Option<AudioPipe> {
    start_with(state, ctx, |command| Ok(crate::remote::build_ssh_command(host, command)))
}

#[cfg(target_os = "linux")]
pub(super) fn start_protected(
    host: &SshRemoteHost,
    password: Option<&str>,
    state: &Mutex<Connection>,
    ctx: egui::Context,
) -> Option<AudioPipe> {
    start_with(state, ctx, |command| match password {
        Some(password) => crate::remote::build_ssh_command_with_password(host, command, password),
        None => Ok(crate::remote::build_ssh_command(host, command)),
    })
}

fn start_with(
    state: &Mutex<Connection>,
    ctx: egui::Context,
    build: impl FnOnce(&str) -> std::io::Result<std::process::Command>,
) -> Option<AudioPipe> {
    let status = Arc::new(Mutex::new("Opening SSH audio stream..."));
    let muted = {
        let mut connection = state.lock().unwrap();
        connection.audio_status = Some(status.clone());
        connection.incoming_audio_muted.clone()
    };
    let command = format!("sh -c {}", crate::remote::shell_quote(CAPTURE));
    let mut pipe = match build(&command).and_then(|mut command| command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn())
    {
        Ok(child) => AudioPipe(child),
        Err(_) => {
            *status.lock().unwrap() = "Could not start SSH for audio.";
            return None;
        }
    };
    let mut output = pipe.0.stdout.take().expect("SSH stdout was piped");
    let worker_status = status.clone();
    let worker = thread::Builder::new().name("desktop-ssh-audio".into()).spawn(move || {
        let mut header = [0; b"SL_VNC_AUDIO_1\n".len()];
        let mut samples = [0; 3840]; // 20 ms, 48 kHz stereo signed 16-bit PCM.
        if output.read_exact(&mut header).is_err()
            || &header != b"SL_VNC_AUDIO_1\n"
            || output.read_exact(&mut samples).is_err()
        {
            *worker_status.lock().unwrap() =
                "Audio unavailable. Check SSH and the remote user's PulseAudio or PipeWire output.";
            ctx.request_repaint();
            return;
        }

        let format = AudioFormat {
            format: WaveFormat::PCM,
            n_channels: 2,
            n_samples_per_sec: 48_000,
            n_avg_bytes_per_sec: 192_000,
            n_block_align: 4,
            bits_per_sample: 16,
            data: None,
        };
        let mut playback = RdpsndBackend::new();
        *worker_status.lock().unwrap() = "Receiving remote playback over SSH.";
        ctx.request_repaint();
        let mut timestamp = 0u32;
        loop {
            if muted.load(Ordering::Relaxed) {
                playback.close();
            } else {
                playback.wave(&format, timestamp, Cow::Borrowed(&samples));
            }
            timestamp = timestamp.wrapping_add(20);
            if output.read_exact(&mut samples).is_err() {
                break;
            }
        }
        playback.close();
        *worker_status.lock().unwrap() = "SSH audio stream ended.";
        ctx.request_repaint();
    });
    if worker.is_err() {
        *status.lock().unwrap() = "Could not start the audio worker.";
        return None;
    }
    Some(pipe)
}
