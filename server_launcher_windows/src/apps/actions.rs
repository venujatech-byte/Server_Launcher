use super::model::{AppDataPath, AppEntry, AppsEvent, ClearDataMode};
use eframe::egui;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;

/// Compute total size of a file or directory safely (skipping symlinks to avoid cycles).
pub fn dir_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let mut total: u64 = 0;
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        total = total.saturating_add(dir_size(&entry.path()));
    }
    total
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else if bytes > 0 {
        format!("{} B", bytes)
    } else {
        "—".to_string()
    }
}

pub fn format_unix_timestamp(ts: i64) -> String {
    if ts <= 0 {
        return "—".to_string();
    }
    if let Some(dt) = chrono::DateTime::from_timestamp(ts, 0) {
        let local: chrono::DateTime<chrono::Local> = dt.with_timezone(&chrono::Local);
        return local.format("%Y-%m-%d").to_string();
    }
    "—".to_string()
}

pub fn path_mtime(path: &Path) -> Option<(String, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let dur = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    let ts = dur.as_secs() as i64;
    Some((format_unix_timestamp(ts), ts))
}

pub fn populate_data_path_sizes(paths: &mut [AppDataPath]) {
    for dp in paths.iter_mut() {
        if dp.path.exists() {
            dp.size_bytes = Some(dir_size(&dp.path));
        }
    }
}

pub fn open_folder_in_host(path: &Path) -> Result<(), String> {
    let target = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    if !target.exists() {
        return Err(format!("Path does not exist: {}", target.display()));
    }

    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to open folder with xdg-open: {}", e))?;
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        Command::new("explorer.exe")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to open folder with explorer.exe: {}", e))?;
        return Ok(());
    }

    #[allow(unreachable_code)]
    Err("Unsupported OS".to_string())
}

/// Spawn a command, stream stdout and stderr line-by-line to the UI log drawer,
/// and return whether it exited with status 0.
pub fn stream_command_output(
    cmd: &mut Command,
    tx: &Sender<AppsEvent>,
    ctx: &egui::Context,
) -> Result<bool, String> {
    stream_command_status(cmd, tx, ctx, |_| {}).map(|status| status.success())
}

pub(super) fn stream_command_status(
    cmd: &mut Command,
    tx: &Sender<AppsEvent>,
    ctx: &egui::Context,
    on_spawn: impl FnOnce(&mut std::process::Child),
) -> Result<std::process::ExitStatus, String> {
    let run = crate::launcher_logs::Run::new(cmd, crate::launcher_logs::Source::System, None);
    stream_command_status_with_run(cmd, tx, ctx, run, on_spawn)
}

pub(super) fn stream_command_status_with_run(
    cmd: &mut Command,
    tx: &Sender<AppsEvent>,
    ctx: &egui::Context,
    run: crate::launcher_logs::Run,
    on_spawn: impl FnOnce(&mut std::process::Child),
) -> Result<std::process::ExitStatus, String> {
    use crate::launcher_logs::{Level, Stream};
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|error| {
        run.event(Level::Error, format!("Could not start package command: {error}"));
        run.finish(None, false);
        format!("Failed to spawn command: {error}")
    })?;
    run.started(child.id());

    on_spawn(&mut child);
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let tx_out = tx.clone();
    let ctx_out = ctx.clone();
    let out_run = run.clone();
    let out_handle = std::thread::spawn(move || {
        if let Some(out) = stdout {
            let reader = BufReader::new(out);
            for line in reader.lines().map_while(Result::ok) {
                out_run.line(Stream::Stdout, &line);
                let _ = tx_out.send(AppsEvent::TaskOutput(line));
                ctx_out.request_repaint();
            }
        }
    });

    let tx_err = tx.clone();
    let ctx_err = ctx.clone();
    let err_run = run.clone();
    let err_handle = std::thread::spawn(move || {
        if let Some(err) = stderr {
            let reader = BufReader::new(err);
            for line in reader.lines().map_while(Result::ok) {
                err_run.line(Stream::Stderr, &line);
                let _ = tx_err.send(AppsEvent::TaskOutput(format!("[stderr] {}", line)));
                ctx_err.request_repaint();
            }
        }
    });

    let status = child.wait();
    if status.is_ok() {
        let _ = out_handle.join();
        let _ = err_handle.join();
    }
    run.finish(status.as_ref().ok().copied(), false);
    status.map_err(|error| format!("Failed waiting for process: {error}"))
}

/// Delete verified app data paths according to `mode` and stream progress.
pub fn clear_app_data(
    app: &AppEntry,
    mode: ClearDataMode,
    tx: &Sender<AppsEvent>,
    ctx: &egui::Context,
) {
    let targets: Vec<&AppDataPath> = app
        .data_paths
        .iter()
        .filter(|dp| match mode {
            ClearDataMode::CacheOnly => dp.is_cache,
            ClearDataMode::AllAppData => true,
        })
        .collect();

    if targets.is_empty() {
        let _ = tx.send(AppsEvent::TaskFinished {
            success: false,
            summary: format!("No matching data folders found for {}.", app.name),
            refresh_needed: false,
        });
        ctx.request_repaint();
        return;
    }

    let mut freed: u64 = 0;
    let mut errors: Vec<String> = Vec::new();

    for dp in targets {
        if !dp.path.exists() {
            let _ = tx.send(AppsEvent::TaskOutput(format!(
                "Skipped (not found): {}",
                dp.path.display()
            )));
            continue;
        }
        let sz = dir_size(&dp.path);
        let _ = tx.send(AppsEvent::TaskOutput(format!(
            "Removing {} ({}): {}",
            dp.label,
            format_bytes(sz),
            dp.path.display()
        )));
        ctx.request_repaint();

        let res = if dp.path.is_dir() {
            std::fs::remove_dir_all(&dp.path)
        } else {
            std::fs::remove_file(&dp.path)
        };
        match res {
            Ok(()) => {
                freed = freed.saturating_add(sz);
                let _ = tx.send(AppsEvent::TaskOutput(format!(
                    "Removed {}",
                    dp.path.display()
                )));
            }
            Err(e) => {
                let msg = format!("Failed to remove {}: {}", dp.path.display(), e);
                let _ = tx.send(AppsEvent::TaskOutput(format!("[error] {}", msg)));
                errors.push(msg);
            }
        }
        ctx.request_repaint();
    }

    if errors.is_empty() {
        let _ = tx.send(AppsEvent::TaskFinished {
            success: true,
            summary: format!(
                "Cleared {} for {} (freed {}).",
                match mode {
                    ClearDataMode::CacheOnly => "cache",
                    ClearDataMode::AllAppData => "app data",
                },
                app.name,
                format_bytes(freed)
            ),
            refresh_needed: false,
        });
    } else {
        let _ = tx.send(AppsEvent::TaskFinished {
            success: false,
            summary: format!(
                "Completed with {} error(s); freed {}.",
                errors.len(),
                format_bytes(freed)
            ),
            refresh_needed: false,
        });
    }
    ctx.request_repaint();
}

pub(super) fn decode_app_icon(bytes: &[u8]) -> Option<eframe::egui::ColorImage> {
    use image::ImageReader;
    let mut reader = ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    #[cfg(windows)]
    let image = normalize_windows_app_icon(image.into_rgba8())?;
    #[cfg(not(windows))]
    let image = image.thumbnail(32, 32).into_rgba8();
    Some(eframe::egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    ))
}

#[cfg(windows)]
fn normalize_windows_app_icon(image: image::RgbaImage) -> Option<image::RgbaImage> {
    let (mut left, mut top) = image.dimensions();
    let (mut right, mut bottom) = (0, 0);
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel[3] >= 24 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    if left >= right || top >= bottom {
        return None;
    }
    let cropped = image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image();
    let icon = image::DynamicImage::ImageRgba8(cropped)
        .resize(30, 30, image::imageops::FilterType::Triangle).into_rgba8();
    let mut square = image::RgbaImage::new(32, 32);
    let x = i64::from((32 - icon.width()) / 2);
    let y = i64::from((32 - icon.height()) / 2);
    image::imageops::replace(&mut square, &icon, x, y);
    Some(square)
}

#[cfg(all(test, windows))]
#[test]
fn windows_app_icons_fill_the_available_space_and_preserve_aspect_ratio() {
    let mut image = image::RgbaImage::new(128, 128);
    assert!(normalize_windows_app_icon(image.clone()).is_none());
    for y in 60..64 {
        for x in 55..63 {
            image.put_pixel(x, y, image::Rgba([0, 128, 255, 255]));
        }
    }
    let normalized = normalize_windows_app_icon(image).unwrap();
    assert_eq!(normalized.dimensions(), (32, 32));
    assert_eq!(normalized.get_pixel(1, 16)[3], 255);
    assert_eq!(normalized.get_pixel(16, 1)[3], 0);
}
