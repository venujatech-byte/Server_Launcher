use super::{
    credentials::DesktopProtocol, profile::{RdpSecurity, DEFAULT_VNC_PORT}, setup::plan::Intent, ui_kit as kit,
};
use egui::{Align2, Color32, Order, Rounding, Stroke};
use std::{
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    time::{Duration, Instant},
};

type DetectionResult = Result<super::setup::model::ServiceInventoryReport, String>;
type ActionResult = Result<usize, String>;

// --- Service Manager UI-kit helpers (borderless, tonal surfaces) ---
//
// All surfaces use tonal tier fills with NO resting strokes. Separation comes
// from fill, spacing and radius only. The only resting strokes in the dialog
// are icon glyph strokes; focus rings are applied by the caller.

/// Mix `accent` into `base` at fraction `t` (0 = base, 1 = accent).
fn mix_tint(base: Color32, accent: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |a: u8, b: u8| ((a as f32) * (1.0 - t) + (b as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(
        m(base.r(), accent.r()),
        m(base.g(), accent.g()),
        m(base.b(), accent.b()),
        m(base.a(), accent.a()),
    )
}

/// Tonal tier fills mapped to the theme palette. `tier` 0..=5 walks
/// surface < container < inset < well < high < highest.
fn tier_fill(p: &crate::theme::ThemePalette, tier: u8) -> Color32 {
    match tier {
        0 => p.bg_card,
        1 => p.bg_card,
        2 => p.bg_subtle,
        3 => p.bg_input,
        4 => p.bg_button,
        _ => p.bg_button_hover,
    }
}

/// Tonal button fill: `percent`% of `color` over `base`, text = `color`.
fn tonal_fill(base: Color32, color: Color32, percent: f32) -> Color32 {
    mix_tint(base, color, percent / 100.0)
}

/// Borderless card frame with the given fill tier and radius.
fn card_frame(p: &crate::theme::ThemePalette, tier: u8, radius: f32) -> egui::Frame {
    egui::Frame::none()
        .fill(tier_fill(p, tier))
        .rounding(Rounding::same(radius))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::same(16.0))
}

/// Ghost icon button: no fill, hover = one tier up, size 34x34.
fn icon_button(
    ui: &mut egui::Ui,
    icon: &str,
    hover_tip: &str,
    p: &crate::theme::ThemePalette,
) -> egui::Response {
    let background = ui.painter().add(egui::Shape::Noop);
    let btn = egui::Button::new(egui::RichText::new(icon).size(13.0))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(10.0))
        .min_size(egui::vec2(34.0, 34.0));
    let resp = ui.add(btn).on_hover_text(hover_tip);
    if resp.hovered() {
        ui.painter().set(
            background,
            egui::Shape::rect_filled(
                resp.rect,
                Rounding::same(10.0),
                mix_tint(tier_fill(p, 5), Color32::WHITE, 0.08),
            ),
        );
    }
    resp
}

const VNC_RESOLUTIONS: &[(&str, &str)] = &[
    ("426 × 240", "426x240"),
    ("640 × 360", "640x360"),
    ("854 × 480", "854x480"),
    ("960 × 540", "960x540"),
    ("1280 × 720", "1280x720"),
    ("1366 × 768", "1366x768"),
    ("1600 × 900", "1600x900"),
    ("1920 × 1080", "1920x1080"),
    ("2560 × 1440", "2560x1440"),
    ("3840 × 2160", "3840x2160"),
    ("Custom…", "custom"),
];

const VNC_DEPTHS: &[(&str, &str)] = &[("24-bit", "24"), ("16-bit", "16"), ("32-bit", "32")];

fn dialog_window<'a>(
    title: impl Into<egui::WidgetText> + 'a,
    id: egui::Id,
    palette: &crate::theme::ThemePalette,
    screen: egui::Rect,
) -> egui::Window<'a> {
    egui::Window::new(title)
        .id(id)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .order(Order::Tooltip)
        .pivot(Align2::CENTER_CENTER)
        .default_pos(screen.center())
        .min_width((screen.width() - 32.0).clamp(280.0, 560.0))
        .max_width((screen.width() - 32.0).clamp(280.0, 800.0))
        .max_height((screen.height() - 40.0).max(260.0))
        .frame(
            egui::Frame::none()
                .fill(palette.bg_card)
                .rounding(Rounding::same(14.0))
                .stroke(Stroke::NONE)
                .shadow(egui::epaint::Shadow {
                    offset: egui::vec2(0.0, 6.0),
                    blur: 18.0,
                    spread: 2.0,
                    color: Color32::from_black_alpha(150),
                })
                .inner_margin(egui::Margin::same(24.0)),
        )
}

fn subdialog_backdrop(
    ctx: &egui::Context,
    id: egui::Id,
    palette: &crate::theme::ThemePalette,
    cancel: &mut bool,
    allow_cancel: bool,
) {
    let _ = palette;
    egui::Area::new(id.with("backdrop"))
        .order(Order::Foreground)
        .anchor(Align2::LEFT_TOP, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            let size = ctx.screen_rect().size();
            let response = ui.allocate_response(size, egui::Sense::click());
            ui.painter().rect_filled(
                response.rect,
                Rounding::ZERO,
                crate::modals::MODAL_BACKDROP_TINT,
            );
            if allow_cancel && response.clicked() {
                *cancel = true;
            }
        });
}

fn apply_dialog_style(ui: &mut egui::Ui, palette: &crate::theme::ThemePalette) {
    *ui.visuals_mut() = palette.egui_visuals();
    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
    ui.spacing_mut().interact_size.y = 34.0;
    ui.style_mut()
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(12.5));
    ui.style_mut()
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(12.0));
    ui.style_mut()
        .text_styles
        .insert(egui::TextStyle::Small, egui::FontId::proportional(10.5));
    ui.style_mut()
        .text_styles
        .insert(egui::TextStyle::Monospace, egui::FontId::monospace(11.0));
    ui.style_mut().visuals.extreme_bg_color = tier_fill(palette, 3);
}

fn focus_lock(ctx: &egui::Context, response: &egui::Response, id: egui::Id, prefer_focus: bool) {
    let widget_id = response.id;
    if prefer_focus && !ctx.data(|data| data.get_temp::<bool>(id)).unwrap_or(false) {
        response.request_focus();
        ctx.data_mut(|data| data.insert_temp(id, true));
    }
    ctx.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            widget_id,
            egui::EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: false,
            },
        );
    });
}

fn dialog_button<'a>(
    ui: &mut egui::Ui,
    label: impl Into<egui::WidgetText> + 'a,
    tip: &'a str,
    _p: &crate::theme::ThemePalette,
) -> egui::Response {
    ui.add(
        egui::Button::new(label)
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(10.0))
            .min_size(egui::vec2(32.0, 32.0)),
    )
    .on_hover_text(tip)
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn modal_code_block(
    ui: &mut egui::Ui,
    code: &str,
    id: egui::Id,
    palette: &crate::theme::ThemePalette,
    copied: &mut Option<Instant>,
) {
    egui::Frame::none()
        .fill(tier_fill(palette, 3))
        .rounding(Rounding::same(10.0))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 32.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let copy = dialog_button(ui, crate::lucide::COPY, "Copy", palette);
                    if copy.clicked() {
                        ui.ctx().copy_text(code.to_owned());
                        *copied = Some(Instant::now());
                    }
                    ui.add_space(6.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width().max(40.0), 0.0),
                        egui::Layout::left_to_right(egui::Align::Min),
                        |ui| {
                            ui.label(egui::RichText::new(crate::lucide::TERMINAL).color(palette.accent));
                            egui::ScrollArea::horizontal()
                                .id_salt(id.with("scroll"))
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(code)
                                                .monospace()
                                                .small()
                                                .color(palette.text_secondary),
                                        )
                                        .selectable(false),
                                    );
                                });
                        },
                    );
                },
            );
            if copied.is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
                ui.label(egui::RichText::new("Copied").small().color(palette.success));
            } else {
                *copied = None;
            }
        });
}

fn valid_vnc_geometry(value: &str) -> bool {
    let Some((width, height)) = value.split_once('x') else {
        return false;
    };
    if value.matches('x').count() != 1
        || width.is_empty()
        || height.is_empty()
        || !width.bytes().all(|byte| byte.is_ascii_digit())
        || !height.bytes().all(|byte| byte.is_ascii_digit())
    {
        return false;
    }
    matches!(
        (width.parse::<u16>(), height.parse::<u16>()),
        (Ok(width), Ok(height))
            if (320..=8192).contains(&width) && (240..=8192).contains(&height)
    )
}

fn vnc_session_command(dialog: &VncSessionDialog) -> Option<String> {
    if !(1..=99).contains(&dialog.display) {
        return None;
    }
    let resolution = VNC_RESOLUTIONS
        .get(dialog.resolution_idx)
        .map_or("1920x1080", |(_, value)| *value);
    let geometry = if resolution == "custom" {
        dialog.custom_res.as_deref()?
    } else {
        resolution
    };
    if !valid_vnc_geometry(geometry) {
        return None;
    }
    let depth = VNC_DEPTHS
        .get(dialog.depth_idx)
        .map_or("24", |(_, value)| *value);
    Some(format!(
        "vncserver :{} -localhost yes -geometry {} -depth {}",
        dialog.display, geometry, depth
    ))
}

fn report_owner_from_host(host: &crate::config::SshRemoteHost) -> String {
    if host.user.trim().is_empty() {
        "unknown".to_owned()
    } else {
        host.user.clone()
    }
}

fn compact_tonal_button<'a>(text: &'a str, fill: Color32, text_color: Color32) -> egui::Button<'a> {
    egui::Button::new(
        egui::RichText::new(text)
            .size(11.0)
            .strong()
            .color(text_color),
    )
    .fill(fill)
    .stroke(Stroke::NONE)
    .rounding(Rounding::same(8.0))
    .min_size(egui::vec2(84.0, 28.0))
}

fn protocol_label(protocol: DesktopProtocol) -> &'static str {
    match protocol {
        DesktopProtocol::Rdp => "RDP",
        DesktopProtocol::Vnc => "VNC",
    }
}

fn with_auth_notice_once(info: &str) -> String {
    let trimmed = info.trim_end().trim_end_matches('.').trim_end();
    if trimmed
        .to_ascii_lowercase()
        .ends_with("authentication was not tested")
    {
        format!("{trimmed}.")
    } else {
        format!("{trimmed}. Authentication was not tested.")
    }
}

fn format_history_timestamp(raw: &str) -> String {
    match chrono::DateTime::parse_from_rfc3339(raw) {
        Ok(value) => value
            .with_timezone(&chrono::Local)
            .format("%-d %b %Y, %H:%M")
            .to_string(),
        Err(_) => raw.to_owned(),
    }
}

fn friendly_firewall_hint(hint: &str) -> (&str, Option<&str>) {
    let lower = hint.to_ascii_lowercase();
    let needs_sudo = lower.starts_with("ufw:")
        && (lower.contains("root")
            || lower.contains("permission")
            || lower.contains("sudo")
            || lower.contains("not found"));
    if needs_sudo {
        ("Firewall: unknown (needs sudo to check)", Some(hint))
    } else {
        (hint, None)
    }
}

fn show_setup_terminal(ui: &mut egui::Ui, id: egui::Id, output: &mut String, height: f32, palette: &crate::theme::ThemePalette) {
    let follow_id = id.with("follow");
    let mut follow = ui.ctx().data(|data| data.get_temp::<bool>(follow_id)).unwrap_or(true);
    ui.horizontal_wrapped(|ui| {
        ui.strong("Action output");
        ui.checkbox(&mut follow, "Follow");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled_ui(!output.is_empty(), |ui| {
                if kit::secondary_button(ui, format!("{}  Clear", crate::lucide::TRASH), palette).clicked() {
                    output.clear();
                }
                if kit::secondary_button(ui, format!("{}  Copy", crate::lucide::COPY), palette).clicked() {
                    ui.ctx().copy_text(output.clone());
                }
            });
        });
    });
    ui.ctx().data_mut(|data| data.insert_temp(follow_id, follow));
    let lines: Vec<_> = output
        .lines()
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect();
    egui::Frame::none()
        .fill(palette.bg_input)
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::same(8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
            egui::ScrollArea::both()
                .id_salt(id)
                .max_height(height)
                .auto_shrink([false, false])
                .stick_to_bottom(follow)
                .show_rows(ui, row_height, lines.len(), |ui, range| {
                    for line in &lines[range] {
                        ui.add(egui::Label::new(egui::RichText::new(*line).monospace()).extend());
                    }
                });
        });
}

fn append_setup_output(buffer: &mut String, text: &str) {
    if buffer.ends_with('\r') {
        buffer.pop();
        if text != "\n" {
            if let Some(newline) = buffer.rfind('\n') {
                buffer.truncate(newline + 1);
            } else {
                buffer.clear();
            }
        }
    }
    let mut chars = text.chars().peekable();
    let mut width = 0;
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for code in chars.by_ref() {
                if ('@'..='~').contains(&code) {
                    break;
                }
            }
        } else if matches!(c, '\r' | '\n') {
            if c == '\n' && buffer.ends_with('\r') {
                buffer.pop();
            }
            buffer.push(c);
            width = 0;
        } else if !c.is_control() || c == '\t' {
            if buffer.ends_with('\r') {
                buffer.pop();
                if let Some(newline) = buffer.rfind('\n') {
                    buffer.truncate(newline + 1);
                } else {
                    buffer.clear();
                }
                width = 0;
            }
            if width < 512 {
                buffer.push(c);
                width += 1;
            }
        }
    }
    if !text.ends_with('\r') && !text.ends_with('\n') {
        buffer.push('\n');
    }
    let excess = buffer.len().saturating_sub(24 * 1024);
    if excess > 0 {
        let boundary = buffer.char_indices().find(|(i, _)| *i >= excess)
            .map_or(buffer.len(), |(i, _)| i);
        buffer.drain(..boundary);
    }
}

fn setup_action_plan(
    host: &crate::config::SshRemoteHost,
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    intent: super::setup::plan::Intent,
) -> Result<super::setup::plan::ActionPlan, String> {
    if report.scan_issue.is_some() {
        return Err("Scan again for a complete inventory before running setup actions.".into());
    }
    if matches!(intent, Intent::RemoveDesktop | Intent::RemoveDesktopData) {
        let packages = super::setup::model::XFCE_REMOVAL_PACKAGES.iter().copied()
            .filter(|name| report.installed_packages.iter().any(|package| package.name == *name))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        return super::setup::plan::build_desktop_removal_plan(
            report, &packages, intent == Intent::RemoveDesktopData,
        ).map_err(str::to_owned);
    }
    let mut plan = super::setup::plan::build_plan(report, protocol, intent)
        .map_err(str::to_owned)?;
    if intent == super::setup::plan::Intent::Uninstall
        && report.os_id.as_deref() != Some("windows")
    {
        if let Ok(packages) = super::setup::ownership::owned_component_companions(
            host, report, protocol,
        ) {
            super::setup::ownership::append_owned_removal_packages(&mut plan, &packages);
        }
    }
    if matches!(intent, Intent::Uninstall | Intent::UninstallReset)
        && report.os_id.as_deref() != Some("windows")
    {
        plan.warnings.push(super::setup::ownership::uninstall_warning(host, report, protocol));
    }
    Ok(plan)
}

fn setup_install_missing(
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    intent: super::setup::plan::Intent,
) -> bool {
    use super::setup::plan::Intent;
    match intent {
        Intent::InstallAndStart => report.service(protocol).installed == Some(false),
        Intent::InstallDesktop => {
            report.package_scan_complete == Some(true) && !report.has_xfce_session()
        }
        Intent::ConfigureSession => match protocol {
            DesktopProtocol::Rdp => report.rdp_session_file == Some(false),
            DesktopProtocol::Vnc => report.vnc_session_file == Some(false),
        },
        Intent::InstallAudio => report.xrdp_audio_installed == Some(false),
        Intent::InstallVncClipboard => report.package_scan_complete == Some(true)
            && !report.installed_packages.iter().any(|package| package.name == "xclip"),
        _ => false,
    }
}

fn setup_manual_uninstall_available(
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    intent: super::setup::plan::Intent,
) -> bool {
    intent == super::setup::plan::Intent::Uninstall
        && (report.service(protocol).installed == Some(true)
            || report.package_scan_complete != Some(true))
}

fn vnc_setup_status(report: &super::setup::model::ServiceInventoryReport) -> &'static str {
    let vnc = &report.vnc;
    if report.handshake(DesktopProtocol::Vnc).is_some_and(Result::is_ok)
        || vnc.unit_active == Some(true)
        || vnc.manual_process == Some(true)
        || report.vnc_display_one_unit_active == Some(true)
    {
        "Running"
    } else if vnc.installed == Some(false) {
        "Not installed"
    } else if vnc.installed == Some(true)
        && vnc.listener_scan_complete
        && vnc.listeners.is_empty()
        && vnc.manual_process == Some(false)
        && (vnc.unit_active == Some(false) || vnc.unit_present == Some(false))
    {
        "Not running"
    } else {
        "Unknown"
    }
}

fn tiger_vnc_setup_step(
    report: &super::setup::model::ServiceInventoryReport,
) -> Option<(&'static str, Intent)> {
    use super::setup::plan;
    let protocol = DesktopProtocol::Vnc;
    if report.vnc.installed != Some(true)
        || vnc_setup_status(report) == "Running"
    {
        return None;
    }

    [
        ("Start TigerVNC", Intent::Start),
        ("Configure the VNC desktop session", Intent::ConfigureSession),
        ("Set the VNC password", Intent::SetVncPassword),
        ("Install XFCE", Intent::InstallDesktop),
    ]
    .into_iter()
    .find(|(_, intent)| plan::build_plan(report, protocol, *intent).is_ok())
}

fn setup_button(
    label: &str,
    glyph: &str,
    destructive: bool,
    enabled: bool,
    palette: &crate::theme::ThemePalette,
) -> egui::Button<'static> {
    let (fill, text) = if !enabled {
        (palette.bg_subtle, palette.text_muted)
    } else if destructive {
        (palette.danger_subtle, palette.danger)
    } else {
        (palette.accent, palette.accent_text)
    };
    egui::Button::new(egui::RichText::new(format!("{glyph}  {label}")).size(11.0).strong().color(text))
        .fill(fill)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(8.0))
        .min_size(egui::vec2(0.0, 28.0))
}

fn setup_tooltip(ui: &mut egui::Ui, palette: &crate::theme::ThemePalette, title: &str, detail: &str) {
    ui.set_max_width(220.0);
    egui::Frame::none()
        .fill(tier_fill(palette, 4))
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::symmetric(9.0, 7.0))
        .shadow(egui::epaint::Shadow {
            offset: egui::vec2(0.0, 4.0),
            blur: 12.0,
            spread: 0.0,
            color: Color32::from_black_alpha(135),
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.label(egui::RichText::new(title).size(11.5).strong().color(palette.text_primary));
            ui.add(egui::Label::new(
                egui::RichText::new(detail).size(10.5).color(palette.text_secondary),
            ).wrap());
        });
}

fn show_setup_inventory(
    ui: &mut egui::Ui,
    host: &crate::config::SshRemoteHost,
    report: &super::setup::model::ServiceInventoryReport,
    palette: &crate::theme::ThemePalette,
    protocol: DesktopProtocol,
    busy: bool,
    request_scan: &mut bool,
    requested_action: &mut Option<(DesktopProtocol, super::setup::plan::Intent)>,
    manual_protocol: &mut Option<DesktopProtocol>,
) -> bool {
    use super::setup::{model::ServiceInventory, plan, registry};
    let service_status = |service: &ServiceInventory| match (service.installed, service.unit_active) {
        (_, Some(true)) => "Running",
        (Some(false), _) => "Not installed",
        (Some(true), Some(false)) => "Stopped or disabled",
        (Some(true), None) => "Installed",
        _ => "Unknown",
    };
    let file_status = |present| match present {
        Some(true) => "Startup file found for SSH user",
        Some(false) => "No startup file found at standard paths",
        None => "Unknown",
    };
    let session_status = |present, owned: Option<&String>| {
        if owned.is_some() {
            "Created by Server Launcher"
        } else {
            file_status(present)
        }
    };
    let windows = report.os_id.as_deref() == Some("windows");
    ui
        .vertical(|ui| {
            ui.set_width(ui.available_width());
            let mut open_manual = false;
            card_frame(palette, 2, 12.0).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    egui::Frame::none()
                        .fill(palette.accent_subtle)
                        .rounding(Rounding::same(12.0))
                        .inner_margin(egui::Margin::same(10.0))
                        .show(ui, |ui| {
                            let logo = report.os_id.as_deref()
                                .and_then(|id| super::os_logo::texture(ui.ctx(), id));
                            if let Some(texture) = logo {
                                let size = egui::Vec2::splat(23.0);
                                ui.image((texture.id(), size));
                            } else {
                                ui.label(egui::RichText::new(crate::lucide::TERMINAL).size(15.0).color(palette.accent));
                            }
                        });
                    ui.vertical(|ui| {
                        let os = report.os_pretty_name.as_deref().or(report.os_id.as_deref())
                            .unwrap_or("Unknown operating system");
                        ui.label(egui::RichText::new(os).size(14.0).strong().color(palette.text_primary));
                        ui.weak(match registry::resolve(report) {
                            registry::Release::Listed => "Listed release · provisioning unverified",
                            registry::Release::Unsupported => "Unsupported or unlisted release",
                            registry::Release::Unknown => "Release could not be identified",
                        });
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(compact_tonal_button("Manual steps", palette.bg_button, palette.text_primary)).clicked() {
                            *manual_protocol = Some(protocol);
                            open_manual = true;
                        }
                        if ui.add_enabled(!busy, compact_tonal_button("Scan again", palette.bg_button, palette.text_primary)).clicked() {
                            *request_scan = true;
                        }
                    });
                });
                ui.add_space(4.0);
                let init = match report.init_system {
                    Some(super::setup::model::InitSystem::Systemd) => "systemd",
                    Some(super::setup::model::InitSystem::OpenRc) => "OpenRC",
                    Some(super::setup::model::InitSystem::Other) => "other init",
                    Some(super::setup::model::InitSystem::Unknown) | None => "init unknown",
                };
                let privilege = if windows {
                    match report.windows_admin {
                        Some(true) => "administrator",
                        Some(false) => "not administrator",
                        None => "admin unknown",
                    }
                } else {
                    match report.passwordless_sudo {
                        Some(true) => "passwordless sudo",
                        Some(false) => "sudo password required",
                        None => "sudo unknown",
                    }
                };
                ui.horizontal_wrapped(|ui| {
                    let package_manager = report.package_manager.as_deref().unwrap_or("Package manager unknown");
                    let version = report.os_version.as_deref().unwrap_or("Version unknown");
                    let user = report.user.as_deref().unwrap_or("unknown");
                    for (glyph, label) in [
                        (crate::lucide::PACKAGE, format!("{package_manager} · {version}")),
                        (crate::lucide::SETTINGS, init.to_owned()),
                        (crate::lucide::USER, format!("User: {user}")),
                        (crate::lucide::LOCK, privilege.to_owned()),
                    ] {
                        egui::Frame::none().fill(tier_fill(palette, 3))
                            .rounding(Rounding::same(999.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(format!("{glyph}  {label}"))
                                    .small().color(palette.text_secondary));
                            });
                    }
                });
            });
            let component = |ui: &mut egui::Ui, label: &str, status: &str, has_actions: bool,
                             actions: &mut dyn FnMut(&mut egui::Ui)| {
                let glyph = match label {
                    "Extra repositories" => crate::lucide::LAYERS,
                    "XFCE desktop" | "RDP desktop session" | "VNC desktop session" => crate::lucide::MONITOR,
                    "XRDP default TLS key" | "VNC password file" => crate::lucide::KEY,
                    "RDP audio" => crate::lucide::VOLUME_2,
                    _ => crate::lucide::SERVER,
                };
                let (marker, color) = match status {
                    "Running" | "Installed" | "Confirmed" | "Available" | "ssl-cert member"
                    | "X11 session entry found" | "Present · owner-only permissions" =>
                        (crate::lucide::CHECK, palette.success),
                    "Stopped" | "Stopped or disabled" | "Not installed" | "Not running" =>
                        (crate::lucide::CIRCLE_DOT, palette.warning),
                    _ => (crate::lucide::INFO, palette.text_muted),
                };
                ui.add_space(6.0);
                card_frame(palette, 2, 10.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                    let width = ui.available_width();
                    ui.set_width(width);
                    let wide = width >= 440.0;
                    let inline = has_actions && wide;
                    ui.horizontal_top(|ui| {
                        let label_width = width * if wide { 0.29 } else { 0.44 };
                        ui.allocate_ui_with_layout(
                            egui::vec2(label_width, 0.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_width(label_width);
                                ui.label(egui::RichText::new(glyph).size(15.0).color(palette.accent));
                                ui.add(egui::Label::new(egui::RichText::new(label).strong()).wrap());
                            },
                        );
                        let status_width = if inline { width * 0.31 } else { ui.available_width() };
                        ui.allocate_ui_with_layout(
                            egui::vec2(status_width, 0.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_width(status_width);
                                ui.label(egui::RichText::new(marker).color(color));
                                ui.add(egui::Label::new(egui::RichText::new(status)
                                    .color(palette.text_secondary)).wrap());
                            },
                        );
                        if inline {
                            actions(ui);
                        }
                    });
                    if has_actions && !inline {
                        ui.add_space(4.0);
                        actions(ui);
                    }
                });
            };
            let row = |ui: &mut egui::Ui, label: &str, status: &str| {
                component(ui, label, status, false, &mut |_| {});
            };
            let detail = |ui: &mut egui::Ui, version: Option<&str>, service: &str| {
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(10.0);
                    ui.weak(format!("Version: {} · Service: {service}", version.unwrap_or("Unknown")));
                });
            };
            let mut manual_fallback_requested = false;
            let review_id = ui.id().with(("manual_uninstall_review", &host.id, protocol as u8));
            let mut uninstall_review = ui.data(|data| data.get_temp::<(String, bool)>(review_id));
            let mut action_row = |ui: &mut egui::Ui, label, status, protocol, actions: &[(&str, plan::Intent)]| {
                component(ui, label, status, true, &mut |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for &(label, intent) in actions {
                            let installed = match intent {
                                plan::Intent::InstallAndStart => report.service(protocol).installed == Some(true),
                                plan::Intent::InstallDesktop => report.has_xfce_session()
                                    || super::setup::ownership::owned_desktop_packages(host, report).is_ok_and(|packages| !packages.is_empty()),
                                plan::Intent::ConfigureSession => match protocol {
                                    DesktopProtocol::Rdp => report.rdp_session_file == Some(true) || report.rdp_session_owned.is_some(),
                                    DesktopProtocol::Vnc => report.vnc_session_file == Some(true) || report.vnc_session_owned.is_some(),
                                },
                                plan::Intent::InstallAudio => report.xrdp_audio_installed == Some(true),
                                _ => false,
                            };
                            if installed {
                                continue;
                            }
                            let absent = match intent {
                                plan::Intent::Uninstall => report.service(protocol).installed == Some(false),
                                plan::Intent::RemoveDesktop => {
                                    report.package_scan_complete == Some(true)
                                        && !report.has_xfce_session()
                                        && !report.installed_packages.iter().any(|package| {
                                            super::setup::model::XFCE_REMOVAL_PACKAGES.contains(&package.name.as_str())
                                        })
                                }
                                plan::Intent::RemoveSession => match protocol {
                                    DesktopProtocol::Rdp => report.rdp_session_file == Some(false) && report.rdp_session_owned.is_none(),
                                    DesktopProtocol::Vnc => report.vnc_session_file == Some(false) && report.vnc_session_owned.is_none(),
                                },
                                plan::Intent::RemoveAudio => report.xrdp_audio_installed == Some(false),
                                _ => false,
                            };
                            if absent {
                                continue;
                            }
                            let error = setup_action_plan(host, report, protocol, intent).err();
                            let desktop_removal = intent == plan::Intent::RemoveDesktop;
                            let manual_uninstall = error.is_some()
                                && (setup_manual_uninstall_available(report, protocol, intent)
                                    || (desktop_removal && report.has_xfce_session()));
                            let manual_guidance = error.is_some()
                                && ((label == "Install"
                                    && setup_install_missing(report, protocol, intent))
                                    || manual_uninstall);
                            let enabled = !busy && (error.is_none() || manual_guidance);
                            let destructive = matches!(label, "Uninstall" | "Disable" | "Delete XFCE settings");
                            let glyph = match label {
                                "Uninstall" | "Delete XFCE settings" => crate::lucide::TRASH,
                                "Install" | "Install EPEL" => crate::lucide::DOWNLOAD,
                                "Grant key access" | "Set password" => crate::lucide::KEY,
                                _ => crate::lucide::SETTINGS,
                            };
                            let button = ui.add_enabled(
                                enabled,
                                setup_button(
                                    if manual_uninstall { "Review uninstall" } else { label },
                                    glyph, destructive, enabled, palette,
                                ),
                            );
                            let button = if busy {
                                button.on_disabled_hover_ui(|ui| {
                                    setup_tooltip(ui, palette, "Setup is busy", "Wait for the scan or action to finish.");
                                })
                            } else if let Some(error) = error {
                                if manual_guidance {
                                    let title = if manual_uninstall { "Manual removal" } else { "Manual setup" };
                                    button.on_hover_ui(|ui| {
                                        setup_tooltip(ui, palette, title, &error);
                                    })
                                } else {
                                    button.on_disabled_hover_ui(|ui| {
                                        setup_tooltip(ui, palette, "Action unavailable", &error);
                                    })
                                }
                            } else if desktop_removal {
                                button.on_hover_ui(|ui| {
                                    setup_tooltip(ui, palette, "Review XFCE removal", "See the exact packages and commands before confirming.");
                                })
                            } else {
                                button
                            };
                            if button.clicked() {
                                if manual_uninstall {
                                    uninstall_review = setup_action_plan(host, report, protocol, intent)
                                        .err().map(|reason| (reason, desktop_removal));
                                } else if manual_guidance {
                                    manual_fallback_requested = true;
                                    *manual_protocol = Some(protocol);
                                } else {
                                    *requested_action = Some((protocol, intent));
                                }
                            }
                        }
                    });
                });
            };
            if windows {
                row(ui, "OpenSSH Server", report.windows_sshd_state.as_deref().unwrap_or("Unknown"));
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(10.0);
                    ui.weak("Status only · must be available before scanning");
                    open_manual |= ui.button("Setup instructions").clicked();
                });
                if protocol == DesktopProtocol::Rdp {
                    action_row(ui, "Remote Desktop", match (report.windows_home_edition, report.rdp.connection_enabled) {
                        (Some(true), _) => "This Windows edition cannot host RDP",
                        (_, Some(false)) => "Connections disabled",
                        _ => service_status(&report.rdp),
                    }, DesktopProtocol::Rdp, &[
                        ("Disable", plan::Intent::DisableWindowsRdp),
                    ]);
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(10.0);
                        ui.weak("Enable and start manually after confirming tunnel-only access");
                        open_manual |= ui.button("Enable instructions").clicked();
                    });
                    detail(ui, report.rdp.version.as_deref(), "TermService");
                    row(ui, "Network Level Authentication", match report.windows_rdp_nla {
                        Some(true) => "Enabled",
                        Some(false) => "Disabled",
                        None => "Unknown",
                    });
                    row(ui, "TermService startup", match report.rdp.unit_enabled {
                        Some(true) => "Automatic",
                        Some(false) => "Manual or disabled",
                        None => "Unknown",
                    });
                    row(ui, "RDP audio", "Native redirection");
                }
                if protocol == DesktopProtocol::Vnc {
                    row(ui, "VNC server", vnc_setup_status(report));
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(10.0);
                        ui.weak("Manual only · vendor installer");
                        if report.vnc.installed != Some(true) {
                            open_manual |= ui.button("Install instructions").clicked();
                        }
                        if report.vnc.installed != Some(false)
                            && ui.add_enabled(!busy, egui::Button::new("Review uninstall")).clicked()
                        {
                            uninstall_review = Some(("Use the confirmed TigerVNC vendor uninstaller on Windows.".into(), false));
                        }
                    });
                    detail(ui, report.vnc.version.as_deref(), report.vnc.windows_service.as_deref().unwrap_or("Unknown"));
                }
            } else {
                let package_actions = [
                    ("Install", plan::Intent::InstallAndStart),
                    ("Uninstall", plan::Intent::Uninstall),
                ];
                if report.package_manager.as_deref() == Some("dnf")
                    && matches!(report.os_id.as_deref(), Some("almalinux" | "rocky" | "centos" | "ol"))
                    && registry::resolve(report) == registry::Release::Listed
                {
                    action_row(ui, "Extra repositories", match report.enabled_extra_repositories.as_deref() {
                        Some("") => "No recognized extras enabled",
                        Some(repositories) => repositories,
                        None => "Unknown",
                    }, DesktopProtocol::Rdp, &[("Enable builder repo", plan::Intent::EnableBuilderRepository), ("Install EPEL", plan::Intent::InstallEpelRelease)]);
                }
                let xfce = report.has_xfce_session();
                let mut xfce_actions = vec![
                    ("Install", plan::Intent::InstallDesktop),
                    ("Uninstall", plan::Intent::RemoveDesktop),
                ];
                if report.xfce_settings_present == Some(true)
                    && report.xfce_removal_verified()
                {
                    xfce_actions.push(("Delete XFCE settings", plan::Intent::RemoveDesktopData));
                }
                let owned_desktop = super::setup::ownership::owned_desktop_packages(host, report)
                    .unwrap_or_default();
                action_row(ui, "XFCE desktop", if !owned_desktop.is_empty() { "App-installed package recorded" } else if xfce { "X11 session entry found" } else { "No XFCE X11 session entry found" }, DesktopProtocol::Rdp, &xfce_actions);
                if protocol == DesktopProtocol::Rdp {
                    action_row(ui, "xrdp server", match report.rdp.installed {
                        Some(true) => "Installed",
                        Some(false) => "Not installed",
                        None => "Unknown",
                    }, DesktopProtocol::Rdp, &package_actions);
                    detail(ui, report.rdp.version.as_deref(), match report.init_system {
                        Some(super::setup::model::InitSystem::Systemd) => "xrdp.service",
                        Some(super::setup::model::InitSystem::OpenRc) => "xrdp (OpenRC)",
                        _ => "Unknown",
                    });
                    if let Some(member) = report.xrdp_ssl_cert_member {
                        action_row(ui, "XRDP default TLS key", if member { "ssl-cert member" } else { "ssl-cert membership missing" },
                            DesktopProtocol::Rdp, &[("Grant key access", plan::Intent::GrantXrdpKeyAccess)]);
                    }
                    action_row(ui, "RDP desktop session", session_status(report.rdp_session_file, report.rdp_session_owned.as_ref()), DesktopProtocol::Rdp, &[("Install", plan::Intent::ConfigureSession), ("Uninstall", plan::Intent::RemoveSession)]);
                }
                let vnc_next_step = (protocol == DesktopProtocol::Vnc)
                    .then(|| tiger_vnc_setup_step(report))
                    .flatten();
                if protocol == DesktopProtocol::Vnc {
                    action_row(ui, "TigerVNC server", match report.vnc.installed {
                        Some(true) => "Installed",
                        Some(false) => "Not installed",
                        None => "Unknown",
                    }, DesktopProtocol::Vnc, &package_actions);
                    if let Some(version) = &report.vnc.version {
                        ui.weak(format!("Version: {version}"));
                    }
                    if let Some((label, intent)) = vnc_next_step {
                        action_row(ui, "TigerVNC setup", "Next step", DesktopProtocol::Vnc, &[(label, intent)]);
                    }
                    action_row(ui, "VNC desktop session", session_status(report.vnc_session_file, report.vnc_session_owned.as_ref()), DesktopProtocol::Vnc, &[("Install", plan::Intent::ConfigureSession), ("Uninstall", plan::Intent::RemoveSession)]);
                    let vnc_systemd_profile = ((matches!(
                        report.os_id.as_deref(),
                        Some("debian" | "ubuntu")
                    ) && report.package_manager.as_deref() == Some("apt"))
                        || (matches!(
                            report.os_id.as_deref(),
                            Some("fedora" | "almalinux" | "rocky" | "centos" | "ol")
                        ) && matches!(report.package_manager.as_deref(), Some("dnf" | "yum"))))
                        && report.init_system == Some(super::setup::model::InitSystem::Systemd)
                        && registry::resolve(report) == registry::Release::Listed;
                    let alpine_vnc_profile = report.os_id.as_deref() == Some("alpine")
                        && super::setup::plan::vnc_session_config_mode(report) == Some("rpm-xdg");
                    if vnc_systemd_profile || alpine_vnc_profile {
                        use super::setup::model::{VncLocalhostConfig, VncPasswordFileStatus};
                        action_row(
                            ui,
                            "VNC password file",
                            match report.vnc_password_file_status {
                                Some(VncPasswordFileStatus::Ready) => {
                                    "Present · owner-only permissions"
                                }
                                Some(VncPasswordFileStatus::Missing) => "Not set for this user",
                                Some(VncPasswordFileStatus::Unsafe) => "Needs manual review",
                                None => "Unknown",
                            },
                            DesktopProtocol::Vnc,
                            &[("Set password", plan::Intent::SetVncPassword)],
                        );
                        row(
                            ui,
                            "VNC config localhost",
                            match report.vnc_localhost_config {
                                Some(VncLocalhostConfig::Confirmed) => "Confirmed",
                                Some(VncLocalhostConfig::NotConfirmed) => "Not confirmed",
                                Some(VncLocalhostConfig::Unknown) | None => "Unknown",
                            },
                        );
                    }
                }
                if protocol == DesktopProtocol::Rdp {
                    action_row(ui, "RDP audio", match report.xrdp_audio_installed {
                        Some(true) if report.xrdp_audio_stack_mismatch() => "Module and SSH user sound server differ",
                        Some(true) if report.xrdp_audio_files_present == Some(true) => "Module installed · playback unverified",
                        Some(true) => "Package installed · module or startup files unconfirmed",
                        Some(false) if report.audio_stack.is_none() => "Module missing · sound server unknown",
                        Some(false) => "Module not installed",
                        None => "Module status unconfirmed",
                    }, DesktopProtocol::Rdp, &[("Install", plan::Intent::InstallAudio), ("Uninstall", plan::Intent::RemoveAudio)]);
                }
                if protocol == DesktopProtocol::Rdp
                    && report.rdp.installed == Some(true)
                    && report.xrdp_audio_installed != Some(true)
                    && plan::build_plan(report, DesktopProtocol::Rdp, plan::Intent::InstallAudio).is_err()
                {
                    if ui.button("RDP audio instructions").clicked() {
                        *manual_protocol = Some(DesktopProtocol::Rdp);
                        open_manual = true;
                    }
                }
            }
            open_manual |= manual_fallback_requested;
            if let Some((reason, desktop)) = &uninstall_review {
                let mut review_open = true;
                let (note, commands) = if *desktop {
                    (
                        "Log out of all XFCE sessions before removal. Review the package preview and keep SSH, XRDP, TigerVNC, and any desktop packages you still need.",
                        super::setup::manual::xfce_uninstall_commands(report),
                    )
                } else {
                    super::setup::manual::uninstall_instructions(report, protocol)
                };
                let title = if *desktop { "Review manual XFCE uninstall" } else { "Review manual uninstall" };
                let mut copied = None;
                egui::Window::new(title)
                    .id(review_id)
                    .order(Order::Foreground)
                    .collapsible(false)
                    .default_width(440.0)
                    .open(&mut review_open)
                    .show(ui.ctx(), |ui| {
                        ui.label(reason);
                        ui.label(note);
                        egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                            for (index, command) in commands.iter().enumerate() {
                                modal_code_block(ui, command, review_id.with(index), palette, &mut copied);
                            }
                        });
                        if ui.button("Manual steps").clicked() {
                            open_manual = true;
                            *manual_protocol = Some(protocol);
                        }
                    });
                if !review_open || open_manual {
                    uninstall_review = None;
                }
            }
            ui.data_mut(|data| {
                if let Some(reason) = uninstall_review {
                    data.insert_temp(review_id, reason);
                } else {
                    data.remove::<(String, bool)>(review_id);
                }
            });
            let service = report.service(protocol);
            let mut ports: Vec<_> = service.listeners.iter().map(|listener| listener.port).collect();
            ports.sort_unstable();
            ports.dedup();
            let port_status = if ports.is_empty() {
                if service.listener_scan_complete {
                    "No listener detected".to_owned()
                } else {
                    "Unknown".to_owned()
                }
            } else {
                ports.iter().map(u16::to_string).collect::<Vec<_>>().join(", ")
            };
            let port_label = match protocol {
                DesktopProtocol::Rdp => "RDP listening port",
                DesktopProtocol::Vnc => "VNC listening port",
            };
            let guidance_id = ui.id().with(("cloud_port_guidance", protocol as u8));
            let mut show_guidance = ui.data(|data| data.get_temp::<bool>(guidance_id)).unwrap_or(false);
            component(ui, port_label, &port_status, true, &mut |ui| {
                if ui.add(compact_tonal_button("Instructions", palette.bg_button, palette.text_primary)).clicked() {
                    show_guidance = true;
                }
            });
            if show_guidance {
                let ctx = ui.ctx().clone();
                let screen = ctx.screen_rect();
                let width = (screen.width() - 48.0).clamp(220.0, 400.0);
                let mut close = false;
                dialog_window("Cloud port instructions", guidance_id, palette, screen)
                    .default_width(width)
                    .min_width(width)
                    .max_width(width)
                    .frame(card_frame(palette, 1, 14.0))
                    .show(&ctx, |ui| {
                        apply_dialog_style(ui, palette);
                        kit::apply_text_styles(ui);
                        ui.set_width(width);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(crate::lucide::PLUG).size(16.0).color(palette.accent));
                            ui.label(egui::RichText::new("Cloud port instructions").size(15.0).strong());
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), 32.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    close |= dialog_button(ui, crate::lucide::X, "Close", palette).clicked();
                                },
                            );
                        });
                        ui.weak(format!("{port_label} · {port_status}"));
                        egui::ScrollArea::vertical()
                            .max_height((screen.height() - 130.0).clamp(100.0, 420.0))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                status_card(ui, palette, crate::lucide::LOCK, "SSH tunnel", |ui| {
                                    ui.add(egui::Label::new("Allow your configured SSH port from a trusted source. Keep the desktop listener on localhost.").wrap());
                                });
                                status_card(ui, palette, crate::lucide::EXTERNAL_LINK, "Direct access on a private network", |ui| {
                                    ui.add(egui::Label::new("Allow inbound TCP to the desktop port from your client IP or private subnet. Confirm that the listener binds to the private interface and that the guest firewall permits the same traffic.").wrap());
                                    for (provider, detail, url) in [
                                        ("AWS EC2", "Security group inbound rules", "https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/changing-security-group.html"),
                                        ("Google Cloud", "VPC ingress firewall rule", "https://docs.cloud.google.com/firewall/docs/firewalls"),
                                        ("Microsoft Azure", "Network security group inbound rule", "https://learn.microsoft.com/en-us/azure/virtual-network/virtual-network-manage-nsg-arm-portal"),
                                        ("Oracle Cloud", "VNIC network security group ingress", "https://docs.oracle.com/en-us/iaas/Content/Network/Concepts/securityrules.htm"),
                                    ] {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.hyperlink_to(provider, url);
                                            ui.weak(detail);
                                        });
                                    }
                                });
                            });
                    });
                show_guidance = !close && !ctx.input(|input| input.key_pressed(egui::Key::Escape));
            }
            ui.data_mut(|data| data.insert_temp(guidance_id, show_guidance));
            open_manual
        })
        .inner
}

fn host_detail_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &str,
    palette: &crate::theme::ThemePalette,
    tooltip: Option<&str>,
) {
    ui.horizontal_top(|ui| {
        ui.set_width(ui.available_width());
        ui.allocate_ui_with_layout(
            egui::vec2(96.0, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(96.0);
                ui.label(egui::RichText::new(label).small().color(palette.text_muted));
            },
        );
        ui.add_space(8.0);
        let response = ui
            .allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(egui::RichText::new(value).color(palette.text_primary))
                            .wrap(),
                    );
                },
            )
            .response;
        if let Some(text) = tooltip {
            response.on_hover_text(text);
        }
    });
}

fn footer_actions(
    report: Option<&super::setup::model::ServiceInventoryReport>,
    protocol: DesktopProtocol,
    checking: bool,
) -> Vec<(&'static str, Intent, bool)> {
    use super::setup::model::ServiceState::*;
    let Some(report) = report else {
        return vec![
            ("Restart", Intent::Restart, false),
            ("Start", Intent::Start, false),
        ];
    };
    let service = report.service(protocol);
    let state = service.state();
    let mut actions = match state {
        RunningSystemd | RunningManual => {
            vec![
                ("Restart", Intent::Restart, true),
                ("Stop", Intent::Stop, true),
            ]
        }
        InstalledStopped if protocol == DesktopProtocol::Rdp => vec![
            ("Start", Intent::Start, true),
            ("Restart", Intent::Restart, true),
        ],
        InstalledStopped => vec![("Start", Intent::Start, true)],
        Failed => vec![
            ("Start", Intent::Start, true),
            ("Restart", Intent::Restart, true),
        ],
        NotInstalled => vec![("Install", Intent::InstallAndStart, true)],
        Unknown => vec![
            ("Restart", Intent::Restart, false),
            ("Start", Intent::Start, false),
        ],
    };
    if checking && state != NotInstalled {
        actions = vec![
            ("Restart", Intent::Restart, false),
            ("Start", Intent::Start, false),
        ];
    }
    actions
}

fn needs_manual_install(
    report: Option<&super::setup::model::ServiceInventoryReport>,
    protocol: DesktopProtocol,
) -> bool {
    report.is_some_and(|report| {
        report.service(protocol).state() == super::setup::model::ServiceState::NotInstalled
            && super::setup::plan::build_plan(report, protocol, Intent::InstallAndStart).is_err()
    })
}

fn footer_button(
    ui: &mut egui::Ui,
    label: &'static str,
    intent: Intent,
    fill: Color32,
    text_color: Color32,
    enabled: bool,
    disabled_reason: &str,
    pending: bool,
    requested_intent: &mut Option<Intent>,
) {
    let glyph = match intent {
        Intent::Start => "▶",
        Intent::Restart => crate::lucide::REFRESH_CW,
        Intent::Stop => "■",
        _ => crate::lucide::DOWNLOAD,
    };
    let caption = format!("{glyph}  {label}");
    let response = ui.add_enabled(enabled, compact_tonal_button(&caption, fill, text_color));
    let response = if !enabled && !disabled_reason.is_empty() {
        response.on_disabled_hover_text(disabled_reason)
    } else {
        response
    };
    if response.clicked() {
        *requested_intent = Some(intent);
    }
    if pending {
        ui.add(egui::Spinner::new().size(12.0));
    }
}

fn manual_install_button(
    ui: &mut egui::Ui,
    palette: &crate::theme::ThemePalette,
    enabled: bool,
    reason: &str,
    requested_manual_install: &mut bool,
) {
    let response = ui.add_enabled(
        enabled,
        compact_tonal_button(
            "Install manually",
            tonal_fill(palette.bg_card, palette.accent, 16.0),
            palette.accent,
        ),
    );
    let response = response.on_hover_text(reason);
    if response.clicked() {
        *requested_manual_install = true;
    }
}

fn desktop_connection_buttons(
    ui: &mut egui::Ui,
    protocol: DesktopProtocol,
    enabled: bool,
    test_enabled: bool,
    palette: &crate::theme::ThemePalette,
) -> (bool, bool) {
    let label = match protocol {
        DesktopProtocol::Rdp => "Open RDP",
        DesktopProtocol::Vnc => "Open VNC",
    };
    let label = format!("{}  {label}", crate::lucide::EXTERNAL_LINK);
    let open = ui
        .add_enabled(enabled, compact_tonal_button(&label, palette.accent, palette.accent_text))
        .clicked();
    let test = ui
        .add_enabled(
            enabled && test_enabled,
            compact_tonal_button("Test connection", palette.bg_button, palette.text_primary),
        )
        .on_hover_text("Check the protocol handshake using this profile")
        .on_disabled_hover_text("Enable the desktop profile and wait for the current scan or action to finish.")
        .clicked();
    (open, test)
}

fn show_service_footer(
    ui: &mut egui::Ui,
    report: Option<&super::setup::model::ServiceInventoryReport>,
    protocol: DesktopProtocol,
    palette: &crate::theme::ThemePalette,
    busy: bool,
    checking: bool,
    pending_intent: Option<Intent>,
    requested_intent: &mut Option<Intent>,
    requested_manual_install: &mut bool,
    open_desktop: &mut bool,
    test_enabled: bool,
    test_connection: &mut bool,
) {
    let actions = footer_actions(report, protocol, checking);
    let mut maintenance = Vec::new();

    if report.is_some_and(|report| {
        super::setup::plan::build_plan(report, protocol, Intent::InstallAudio).is_ok()
    }) {
        maintenance.insert(0, ("Install audio", Intent::InstallAudio, palette.accent, 16.0));
    }

    if report.is_some_and(|report| {
        super::setup::plan::build_plan(report, protocol, Intent::InstallVncClipboard).is_ok()
    }) {
        maintenance.push(("Install clipboard support", Intent::InstallVncClipboard, palette.accent, 16.0));
    }

    ui.horizontal_wrapped(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        for (label, intent, allowed) in actions {
            let plan_error = report
                .and_then(|report| super::setup::plan::build_plan(report, protocol, intent).err());
            if intent == Intent::InstallAndStart && plan_error.is_some() {
                continue;
            }
            if protocol == DesktopProtocol::Vnc && plan_error.is_some() && allowed && !checking {
                continue;
            }
            let enabled = allowed && !busy && plan_error.is_none();
            let reason = if busy {
                "Wait for the current action to finish."
            } else if !allowed {
                ""
            } else {
                plan_error.unwrap_or("Unavailable for this service state.")
            };
            let (fill, color) = match intent {
                Intent::Start | Intent::Restart => (palette.accent, palette.accent_text),
                Intent::Stop => (tonal_fill(Color32::BLACK, palette.danger, 78.0), Color32::WHITE),
                _ => (palette.accent_subtle, palette.accent),
            };
            footer_button(
                ui,
                label,
                intent,
                fill,
                color,
                enabled,
                reason,
                pending_intent == Some(intent),
                requested_intent,
            );
        }
        (*open_desktop, *test_connection) =
            desktop_connection_buttons(ui, protocol, !busy && !checking, test_enabled, palette);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if needs_manual_install(report, protocol) {
                manual_install_button(
                    ui,
                    palette,
                    !busy && !checking,
                    "No reviewed automatic install plan is available for this OS. Open the OS-specific manual install steps.",
                    requested_manual_install,
                );
            }
            for (label, intent, color, percent) in maintenance.into_iter().rev() {
                let plan_error = report.and_then(|report| {
                    super::setup::plan::build_plan(report, protocol, intent).err()
                });
                if protocol == DesktopProtocol::Vnc && plan_error.is_some() {
                    continue;
                }
                let enabled = !busy && plan_error.is_none();
                let reason = if busy {
                    "Wait for the current action to finish."
                } else {
                    plan_error.unwrap_or("Unavailable for this service state.")
                };
                footer_button(
                    ui,
                    label,
                    intent,
                    tonal_fill(palette.bg_card, color, percent),
                    color,
                    enabled,
                    reason,
                    pending_intent == Some(intent),
                    requested_intent,
                );
            }
        });
    });
}

fn show_vnc_footer(
    ui: &mut egui::Ui,
    report: Option<&super::setup::model::ServiceInventoryReport>,
    palette: &crate::theme::ThemePalette,
    busy: bool,
    checking: bool,
    requested_vnc_action: &mut Option<VncFooterAction>,
    requested_intent: &mut Option<Intent>,
    requested_manual_install: &mut bool,
    open_desktop: &mut bool,
    test_enabled: bool,
    test_connection: &mut bool,
) {
    use super::setup::model::ServiceState;
    let running = report.is_some_and(|report| {
        matches!(
            report.vnc.state(),
            ServiceState::RunningManual | ServiceState::RunningSystemd
        )
    });
    let can_manage = report.is_some() && !busy && !checking;
    let installed = report.is_some_and(|report| report.vnc.installed == Some(true));
    let not_installed = report.is_some_and(|report| {
        report.vnc.state() == super::setup::model::ServiceState::NotInstalled
    });
    let enabled = can_manage && installed;
    let disabled_reason = if busy {
        "Wait for the current action to finish."
    } else if checking {
        ""
    } else if not_installed {
        "Install TigerVNC before starting a VNC session."
    } else {
        "Scan the service first."
    };

    ui.horizontal_wrapped(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        if running {
            let restart = ui.add_enabled(
                enabled,
                compact_tonal_button(
                    &format!("{}  Restart VNC", crate::lucide::REFRESH_CW),
                    tonal_fill(palette.bg_card, palette.accent, 16.0),
                    palette.accent,
                ),
            );
            if restart.clicked() {
                *requested_vnc_action = Some(VncFooterAction::RestartSession);
            }
            let stop = ui.add_enabled(
                enabled,
                compact_tonal_button(
                    "■  Stop VNC",
                    tonal_fill(Color32::BLACK, palette.danger, 78.0),
                    Color32::WHITE,
                ),
            );
            if stop.clicked() {
                *requested_vnc_action = Some(VncFooterAction::StopSession);
            }
        } else {
            let start = ui.add_enabled(
                enabled,
                compact_tonal_button(
                    "▶  Start VNC",
                    tonal_fill(palette.bg_card, palette.success, 16.0),
                    palette.success,
                ),
            );
            if start.clicked() {
                *requested_vnc_action = Some(VncFooterAction::StartSession);
            }
        }
        let test = ui.add_enabled(
            enabled,
            compact_tonal_button(&format!("{}  Test login", crate::lucide::KEY), tier_fill(palette, 4), palette.text_primary),
        );
        if test.clicked() {
            *requested_vnc_action = Some(VncFooterAction::TestLogin);
        }
        if !enabled && !disabled_reason.is_empty() {
            ui.label(
                egui::RichText::new(disabled_reason)
                    .small()
                    .color(palette.text_muted),
            );
        }
        (*open_desktop, *test_connection) =
            desktop_connection_buttons(ui, DesktopProtocol::Vnc, !busy && !checking, test_enabled, palette);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut maintenance = Vec::new();
            if not_installed {
                if needs_manual_install(report, DesktopProtocol::Vnc) {
                    if can_manage {
                    manual_install_button(
                        ui,
                        palette,
                        true,
                        "No reviewed automatic install plan is available for this OS. Open the OS-specific manual install steps.",
                        requested_manual_install,
                    );
                    }
                } else {
                    maintenance.push(("Install", Intent::InstallAndStart, palette.accent, 16.0));
                }
            }
            for (label, intent, color, percent) in maintenance.into_iter().rev() {
                let plan_error = report.and_then(|report| {
                    super::setup::plan::build_plan(report, DesktopProtocol::Vnc, intent).err()
                });
                footer_button(
                    ui,
                    label,
                    intent,
                    tonal_fill(palette.bg_card, color, percent),
                    color,
                    (if intent == Intent::InstallAndStart {
                        can_manage
                    } else {
                        enabled
                    }) && plan_error.is_none(),
                    if enabled { plan_error.unwrap_or(disabled_reason) } else { disabled_reason },
                    false,
                    requested_intent,
                );
            }
        });
    });
}

fn with_partial_progress(
    result: ActionResult,
    completed_steps: &[String],
    total_steps: usize,
) -> ActionResult {
    let Err(error) = result else {
        return result;
    };
    if completed_steps.is_empty() {
        return Err(error);
    }
    let progress = format!(
        "{}/{} approved step(s) completed: {}",
        completed_steps.len(),
        total_steps,
        completed_steps.join(", ")
    );
    if error.starts_with("Cancelled") {
        Err(format!("{error} Progress: {progress}."))
    } else {
        Err(format!("Partial completion ({progress}). {error}"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VncFooterAction {
    StartSession,
    RestartSession,
    StopSession,
    TestLogin,
}

enum VncSessionEvent {
    Output(String),
    Finished(Result<(), String>),
}

fn run_vnc_session_steps(
    host: crate::config::SshRemoteHost,
    timeout: Duration,
    steps: Vec<(&'static str, String)>,
    ctx: egui::Context,
) -> std::sync::mpsc::Receiver<VncSessionEvent> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let emit = |event| {
            let _ = sender.send(event);
            ctx.request_repaint();
        };
        let result = steps.into_iter().try_for_each(|(title, command)| {
            emit(VncSessionEvent::Output(title.to_owned()));
            let command = crate::remote::build_ssh_command(&host, &command);
            let secret = (!host.password.trim().is_empty()).then(|| host.password.trim());
            let output = super::setup::exec::output::run(command, timeout, &[], secret, |line| {
                emit(VncSessionEvent::Output(line));
            }).map_err(|error| format!("{title}: {error}"))?;
            if output.status.success() {
                Ok(())
            } else {
                Err(format!("{title} failed ({})", output.status))
            }
        });
        emit(VncSessionEvent::Finished(result));
    });
    receiver
}

fn poll_vnc_session_output(
    receiver: &std::sync::mpsc::Receiver<VncSessionEvent>,
    output: &mut String,
) -> Option<Result<(), String>> {
    loop {
        match receiver.try_recv() {
            Ok(VncSessionEvent::Output(line)) => {
                append_setup_output(output, &line);
                append_setup_output(output, "\n");
            }
            Ok(VncSessionEvent::Finished(result)) => return Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                return Some(Err("The VNC action ended unexpectedly.".into()));
            }
        }
    }
}

fn show_vnc_action_output(
    ui: &mut egui::Ui,
    id: egui::Id,
    output: &mut String,
    result: Option<&Result<(), String>>,
    palette: &crate::theme::ThemePalette,
) -> bool {
    match result {
        Some(Ok(())) => { ui.colored_label(palette.success, "Action completed"); }
        Some(Err(error)) => { ui.colored_label(palette.danger, error); }
        None => { ui.spinner(); }
    }
    let height = (ui.ctx().screen_rect().height() - 190.0).clamp(70.0, 190.0);
    show_setup_terminal(ui, id, output, height, palette);
    result.is_some() && kit::secondary_button(ui, "Close", palette).clicked()
}

struct VncSessionDialog {
    host: crate::config::SshRemoteHost,
    key: String,
    timeout: Duration,
    restart: bool,
    display: u8,
    resolution_idx: usize,
    depth_idx: usize,
    custom_res: Option<String>,
    prefill_note: bool,
    owner: String,
    output: String,
    result: Option<Result<(), String>>,
    copied: Option<Instant>,
    pending: Option<std::sync::mpsc::Receiver<VncSessionEvent>>,
}

struct VncLoginDialog {
    host: crate::config::SshRemoteHost,
    key: String,
    config_path: std::path::PathBuf,
    display: u8,
    password: zeroize::Zeroizing<String>,
    visible: bool,
    status: Option<Result<String, String>>,
    pending: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
}

struct VncStopConfirm {
    host: crate::config::SshRemoteHost,
    key: String,
    timeout: Duration,
    display: u8,
    pid: Option<u32>,
    owner: String,
    copied: Option<Instant>,
    output: String,
    result: Option<Result<(), String>>,
}

struct PendingAction {
    host: crate::config::SshRemoteHost,
    key: String,
    protocol: DesktopProtocol,
    plan: super::setup::plan::ActionPlan,
    intent: super::setup::plan::Intent,
    remove_desktop_confirmed: bool,
    needs_password: bool,
    sudo_available: bool,
    password_attempts: u8,
    focus_requested: bool,
    review_copied: Option<Instant>,
    distro: Option<String>,
    os_id: Option<String>,
    os_version: Option<String>,
    prior_unit_active: Option<bool>,
    prior_unit_enabled: Option<bool>,
}

#[derive(Default)]
pub(crate) struct ServerDetection {
    pending: Option<(String, std::sync::mpsc::Receiver<DetectionResult>)>,
    last: Option<(String, DetectionResult, Instant)>,
    history_cache: Option<(
        String,
        Result<Vec<super::setup::history::HistoryRecord>, String>,
    )>,
    action_review: Option<PendingAction>,
    action_password: zeroize::Zeroizing<String>,
    action_vnc_password: zeroize::Zeroizing<String>,
    action_vnc_password_confirm: zeroize::Zeroizing<String>,
    action_pending: Option<std::sync::mpsc::Receiver<super::setup::exec::ActionEvent>>,
    action_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    scan_window_open: bool,
    show_manual_instructions: bool,
    vnc_display: u8,
    vnc_depth_idx: usize,
    vnc_custom_res: Option<String>,
    vnc_session_dialog: Option<VncSessionDialog>,
    vnc_login_dialog: Option<VncLoginDialog>,
    vnc_stop_confirm: Option<VncStopConfirm>,
    vnc_stop_pending: Option<std::sync::mpsc::Receiver<VncSessionEvent>>,
    vnc_auth_result: Option<(String, Result<String, String>)>,
    manual_copied: Option<Instant>,
    manual_protocol: Option<DesktopProtocol>,
    manual_reference: Option<usize>,
    action_status: String,
    action_progress: Option<(usize, usize)>,
    action_logs: String,
    action_history_warning: Option<String>,
    action_result: Option<ActionResult>,
    unused_apt_packages: Vec<(String, bool)>,
    started_xrdp: Option<(String, u16, bool)>,
    desktop_sign_in_error: Option<String>,
    action_port_update: Option<(String, String, DesktopProtocol, Instant, Option<u16>)>,
    active_tab: ServiceTab,
}

/// Which body tab is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum ServiceTab {
    #[default]
    Status,
    HostDetails,
    Setup,
    ManualSteps,
    RecentChanges,
}

impl ServerDetection {
    pub(crate) fn action_running(&self) -> bool {
        self.action_pending.is_some()
    }

    pub(crate) fn dialog_open(&self) -> bool {
        self.action_review.is_some()
            || self.vnc_session_dialog.is_some()
            || self.vnc_login_dialog.is_some()
            || self.vnc_stop_confirm.is_some()
            || self.vnc_stop_pending.is_some()
    }

    /// Render only the compact service row: name, scan state and actions.
    /// The enable switch is rendered by the caller at the right of this strip.
    pub(crate) fn show_strip(
        &mut self,
        ui: &mut egui::Ui,
        host: &crate::config::SshRemoteHost,
        protocol: DesktopProtocol,
        timeout: Duration,
        palette: &crate::theme::ThemePalette,
    ) {
        let key = detection_key(host);
        let can_scan = !host.host.trim().is_empty() && !host.user.trim().is_empty();
        let has_current_result = self
            .last
            .as_ref()
            .is_some_and(|(tested, _, _)| tested == &key);
        let scan_failed = self.last.as_ref().is_some_and(|(tested, result, _)| tested == &key && result.is_err());
        let scan_partial = self.last.as_ref().is_some_and(|(tested, result, _)| {
            tested == &key && result.as_ref().is_ok_and(|report| report.scan_issue.is_some())
        });
        let checking = self.pending.is_some();

        let name = match protocol {
            DesktopProtocol::Rdp => "xrdp service",
            DesktopProtocol::Vnc => "TigerVNC service",
        };
        ui.add_sized(
            [112.0, 29.0],
            egui::Label::new(
                egui::RichText::new(name)
                    .size(12.0)
                    .strong()
                    .color(palette.text_primary),
            ),
        );
        ui.add_space(8.0);
        let action_width = if has_current_result && !self.scan_window_open {
            192.0
        } else {
            88.0
        };
        ui.allocate_ui_with_layout(
            egui::vec2(action_width, 29.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                if has_current_result && !self.scan_window_open {
                    if kit::compact_button(ui, "Open status", palette).clicked() {
                        self.scan_window_open = true;
                    }
                }
                let scan_enabled = can_scan && !checking && ui.is_enabled();
                let button = if !checking && (scan_failed || scan_partial) {
                    let (label, color) = if scan_failed { ("Scan failed", palette.danger) } else { ("Scan incomplete", palette.warning) };
                    compact_tonal_button(label, tonal_fill(palette.bg_card, color, 20.0), color)
                } else {
                    kit::compact_button_widget_enabled(
                        palette, if has_current_result { "Scan again" } else { "Scan" }, scan_enabled,
                    )
                };
                let scan_response = ui.add_enabled(scan_enabled, button).on_hover_text("Run the service scan again");
                kit::focus_ring(ui, palette, &scan_response, scan_response.rect, 10.0);
                if scan_response.clicked() {
                    self.scan_window_open = true;
                    self.show_manual_instructions = false;
                    self.start(host.clone(), key.clone(), timeout, ui.ctx().clone());
                }
            },
        );
        if checking {
            ui.spinner();
        }
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        host: &crate::config::SshRemoteHost,
        protocol: DesktopProtocol,
        timeout: Duration,
        config_path: &std::path::Path,
        palette: &crate::theme::ThemePalette,
    ) -> bool {
        let mut open_desktop = false;
        let key = detection_key(host);
        if !self
            .history_cache
            .as_ref()
            .is_some_and(|(cached_key, _)| cached_key == &key)
        {
            self.history_cache = Some((key.clone(), super::setup::history::recent_for_host(host)));
        }
        let events = self
            .action_pending
            .as_ref()
            .map(|receiver| receiver.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for event in events {
            match event {
                super::setup::exec::ActionEvent::StepStarted {
                    index,
                    total,
                    title,
                } => {
                    self.action_status = title.to_owned();
                    self.action_progress = Some((index.saturating_sub(1), total));
                    let time = chrono::Local::now().format("%H:%M:%S");
                    append_setup_output(&mut self.action_logs, &format!("[{time}] Step {index}/{total}: {title}"));
                }
                super::setup::exec::ActionEvent::StepFinished {
                    index,
                    total,
                    title,
                    output,
                } => {
                    self.action_progress = Some((index, total));
                    self.action_status = if index == total {
                        String::new()
                    } else {
                        format!("Completed: {title}")
                    };
                    if !output.trim().is_empty() {
                        append_setup_output(&mut self.action_logs, &output);
                    }
                }
                super::setup::exec::ActionEvent::Output(output) => {
                    append_setup_output(&mut self.action_logs, &output);
                }
                super::setup::exec::ActionEvent::UnusedAptPackages(packages) => {
                    self.unused_apt_packages = packages.into_iter().map(|package| (package, false)).collect();
                }
                super::setup::exec::ActionEvent::HistoryWarning(warning) => {
                    self.action_history_warning = Some(warning);
                }
                super::setup::exec::ActionEvent::Finished {
                    result,
                    completed_step_titles,
                    total_steps,
                    verified_loopback_port,
                } => {
                    self.action_pending = None;
                    self.action_cancel = None;
                    self.history_cache = None;
                    let rejected = matches!(&result, Err(error) if error.starts_with("Sudo password was rejected."));
                    let retry = if rejected {
                        self.action_review.as_mut().is_some_and(|action| {
                            action.password_attempts += 1;
                            action.password_attempts < 3
                        })
                    } else {
                        false
                    };
                    if retry {
                        if let Some(action) = &self.action_review {
                            self.action_status = format!(
                                "Sudo password was rejected ({}/3). Enter it again.",
                                action.password_attempts
                            );
                        }
                    } else if let Some(action) = self.action_review.as_ref() {
                        let result = if rejected {
                            Err("Three sudo password attempts failed. Use the manual instructions or verify the account's sudo access.".into())
                        } else {
                            with_partial_progress(result, &completed_step_titles, total_steps)
                        };
                        if result.is_ok()
                            && matches!(
                                action.intent,
                                super::setup::plan::Intent::Start
                                    | super::setup::plan::Intent::Restart
                                    | super::setup::plan::Intent::RestrictXrdp
                                    | super::setup::plan::Intent::InstallAndStart
                            )
                        {
                            if action.intent != super::setup::plan::Intent::InstallAndStart
                                || verified_loopback_port.is_some()
                            {
                                self.action_port_update = Some((
                                    action.host.id.clone(),
                                    action.key.clone(),
                                    action.protocol,
                                    Instant::now(),
                                    verified_loopback_port,
                                ));
                            }
                        }
                        if result.is_ok() && action.protocol == DesktopProtocol::Rdp
                            && action.intent == Intent::Start
                            && action.os_id.as_deref() != Some("windows")
                        {
                            // A successful non-loopback start is restricted to Ubuntu's default port.
                            self.started_xrdp = Some((
                                action.key.clone(),
                                verified_loopback_port.unwrap_or(3389),
                                verified_loopback_port.is_some(),
                            ));
                        }
                        // For destructive actions (Uninstall) or successful installs, clear the
                        // stale cached result immediately so the UI shows the scan placeholder
                        // instead of the old state while the post-action rescan runs.
                        if matches!(
                            action.intent,
                            super::setup::plan::Intent::Uninstall
                                | super::setup::plan::Intent::InstallAndStart
                        ) {
                            self.last = None;
                        }
                        if result.is_ok()
                            && action.protocol == DesktopProtocol::Vnc
                            && action.intent == Intent::InstallAndStart
                        {
                            self.active_tab = ServiceTab::Setup;
                        }
                        match &result {
                            Ok(_) => append_setup_output(&mut self.action_logs, "Done"),
                            Err(error) => append_setup_output(&mut self.action_logs, error),
                        }
                        self.action_result = Some(result);
                        self.start(action.host.clone(), action.key.clone(), timeout, ui.ctx().clone());
                    }
                    self.action_password.clear();
                    self.action_vnc_password.clear();
                    self.action_vnc_password_confirm.clear();
                }
            }
        }
        if let Some((_, receiver)) = &self.pending {
            use std::sync::mpsc::TryRecvError;
            match receiver.try_recv() {
                Ok(result) => {
                    self.last = self
                        .pending
                        .take()
                        .map(|(key, _)| (key, result, Instant::now()));
                }
                Err(TryRecvError::Disconnected) => {
                    self.last = self.pending.take().map(|(key, _)| {
                        (
                            key,
                            Err("The server scan stopped unexpectedly.".into()),
                            Instant::now(),
                        )
                    });
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        let can_scan = !host.host.trim().is_empty() && !host.user.trim().is_empty();
        let has_current_result = self
            .last
            .as_ref()
            .is_some_and(|(tested, _, _)| tested == &key);
        let current_report = self
            .last
            .as_ref()
            .filter(|(tested, result, _)| tested == &key && result.is_ok())
            .and_then(|(_, result, _)| result.as_ref().ok())
            .cloned();
        let partial_scan = current_report.as_ref().is_some_and(|report| report.scan_issue.is_some());
        let scan_failed = self.last.as_ref().is_some_and(|(tested, result, _)| tested == &key && result.is_err());
        let busy = self.action_review.is_some()
            || self.action_pending.is_some()
            || self
                .vnc_session_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.pending.is_some())
            || self
                .vnc_login_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.pending.is_some())
            || self.vnc_stop_pending.is_some();
        let pending_intent = self.action_review.as_ref().map(|action| action.intent);
        let checking = self.pending.is_some();
        let test_enabled = can_scan && match protocol {
            DesktopProtocol::Rdp => host.rdp.as_ref().is_some_and(|profile| profile.enabled),
            DesktopProtocol::Vnc => host.vnc.as_ref().is_some_and(|profile| profile.enabled),
        };
        let auth_result = if protocol == DesktopProtocol::Vnc {
            self.vnc_auth_result
                .as_ref()
                .filter(|(tested, _)| tested == &key)
                .map(|(_, result)| result.clone())
        } else {
            None
        };

        let mut requested_intent = None;
        let mut requested_setup_action = None;
        let mut requested_undo = None;
        let mut requested_vnc_action = None;
        let mut requested_manual_install = false;
        let mut request_manual_scan = false;
        let mut test_connection = false;
        let mut open = self.scan_window_open;
        if open {
            let window_title = match protocol {
                DesktopProtocol::Rdp => "Service Manager — xrdp",
                DesktopProtocol::Vnc => "Service Manager — TigerVNC",
            };
            let screen = ui.ctx().screen_rect();
            let window_w = 600.0_f32.min((screen.width() - 72.0).max(220.0));
            let window_h = 680.0_f32.min((screen.height() - 64.0).max(260.0));
            egui::Window::new(window_title)
                .id(egui::Id::new(("service_manager_window", protocol as u8)))
                .order(Order::Foreground)
                .title_bar(false)
                .resizable(false)
                .fixed_size(egui::vec2(window_w, window_h))
                .frame(
                    egui::Frame::window(&ui.ctx().style())
                        .inner_margin(egui::Margin::symmetric(20.0, 16.0))
                        .stroke(Stroke::NONE)
                        .shadow(egui::epaint::Shadow {
                            offset: egui::vec2(0.0, 6.0),
                            blur: 18.0,
                            spread: 2.0,
                            color: egui::Color32::from_black_alpha(140),
                        }),
                )
                .show(ui.ctx(), |ui| {
                    kit::apply_text_styles(ui);
                    *ui.visuals_mut() = palette.egui_visuals();
                    // — compact custom title bar —
                    ui.horizontal(|ui| {
                        ui.add_space(2.0);
                        egui::Frame::none()
                            .fill(palette.accent)
                            .rounding(Rounding::same(10.0))
                            .inner_margin(egui::Margin::same(9.0))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(crate::lucide::MONITOR)
                                    .size(20.0).color(palette.accent_text));
                            });
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(match protocol {
                                DesktopProtocol::Rdp => "xrdp",
                                DesktopProtocol::Vnc => "TigerVNC",
                            }).size(16.0).strong().color(palette.text_primary));
                            ui.label(egui::RichText::new("Service Manager").size(10.5).color(palette.text_muted));
                        });
                        if self.pending.is_some() {
                            ui.add_space(2.0);
                            ui.spinner();
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            // Close button: x icon, ghost style
                            if icon_button(ui, crate::lucide::X, "Close", palette).clicked() {
                                open = false;
                            }
                            let scan_enabled = can_scan && self.pending.is_none();
                            let scan_resp = if scan_enabled && (scan_failed || partial_scan) {
                                let (label, color) = if scan_failed { ("Scan failed", palette.danger) } else { ("Scan incomplete", palette.warning) };
                                ui.add(compact_tonal_button(label, tonal_fill(palette.bg_card, color, 20.0), color))
                                    .on_hover_text("Retry the service scan")
                            } else {
                                icon_button(ui, crate::lucide::REFRESH_CW, "Scan again", palette)
                            };
                            if scan_enabled && scan_resp.clicked() {
                                self.start(host.clone(), key.clone(), timeout, ui.ctx().clone());
                            }
                        });
                    });
                    ui.add_space(4.0);
                    // Top tab bar: Status | Host details | Manual steps | Recent service changes.
                    egui::Frame::none()
                        .fill(tier_fill(palette, 1))
                        .rounding(Rounding::same(10.0))
                        .stroke(Stroke::NONE)
                        .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                        .show(ui, |ui| {
                            egui::ScrollArea::horizontal()
                                .id_salt(("service_manager_tabs", protocol as u8))
                                .scroll_bar_visibility(
                                    egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden,
                                )
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let tabs: &[(&str, ServiceTab)] = &[
                                            ("Status", ServiceTab::Status),
                                            ("Host details", ServiceTab::HostDetails),
                                            ("Setup", ServiceTab::Setup),
                                            ("Manual steps", ServiceTab::ManualSteps),
                                            ("Recent service changes", ServiceTab::RecentChanges),
                                        ];
                                        for &(label, tab) in tabs {
                                            let active = self.active_tab == tab;
                                            let btn = egui::Button::new(
                                                egui::RichText::new(label)
                                                    .size(11.0)
                                                    .strong()
                                                    .color(if active {
                                                        palette.accent_text
                                                    } else {
                                                        palette.text_muted
                                                    }),
                                            )
                                            .fill(if active {
                                                palette.accent
                                            } else {
                                                Color32::TRANSPARENT
                                            })
                                            .stroke(Stroke::NONE)
                                            .rounding(Rounding::same(8.0))
                                            .min_size(egui::vec2(72.0, 30.0));
                                            if ui.add(btn).clicked() {
                                                self.active_tab = tab;
                                            }
                                        }
                                    });
                                });
                        });
                    let footer_height = if window_w < 460.0 { 92.0 } else { 54.0 }
                        + if self.desktop_sign_in_error.is_some() { 26.0 } else { 0.0 };
                    let content_height = (ui.available_height() - footer_height).max(80.0);
                    ui.style_mut().spacing.scroll.floating = false;
                    ui.style_mut().spacing.scroll.bar_width = 6.0;
                    ui.style_mut().spacing.scroll.bar_inner_margin = 2.0;
                    ui.style_mut().spacing.scroll.bar_outer_margin = 2.0;
                    ui.style_mut().spacing.scroll.handle_min_length = 24.0;
                    egui::ScrollArea::vertical()
                        .id_salt((
                            "service_manager_scroll",
                            protocol as u8,
                            self.active_tab as u8,
                        ))
                        .max_height(content_height)
                        .min_scrolled_height(content_height)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_min_width(0.0);
                    if self.pending.is_some() && !has_current_result {
                        show_service_scan_placeholder(ui, protocol);
                    }
                    if let Some((_, result, _)) = self.last.as_ref().filter(|(tested, _, _)| tested == &key) {
                        match result {
                            Ok(report) => {
                                let report = (*report).clone();
                                if let Some(issue) = &report.scan_issue {
                                    ui.colored_label(palette.warning, "Scan incomplete · showing recognized data");
                                    ui.weak("Scan again before changing the service.");
                                    show_scan_details(ui, issue, &report.raw_output, palette);
                                }
                                let history = self
                                    .history_cache
                                    .as_ref()
                                    .filter(|(history_key, _)| history_key == &key)
                                    .map(|(_, result)| result);
                                match self.active_tab {
                                    ServiceTab::Status => {
                                        let exposure_action = show_service_inventory(
                                            ui,
                                            &report,
                                            protocol,
                                            host.vnc.as_ref().map_or(0, |profile| profile.port),
                                            busy || checking || partial_scan,
                                            auth_result.as_ref(),
                                            palette,
                                        );
                                        match exposure_action {
                                            ExposureAction::Setup => self.active_tab = ServiceTab::Setup,
                                            ExposureAction::Fix => requested_setup_action = Some((protocol, Intent::RestrictXrdp)),
                                            ExposureAction::ManualSteps => {
                                                self.manual_protocol = Some(protocol);
                                                self.active_tab = ServiceTab::ManualSteps;
                                            }
                                            ExposureAction::None => {}
                                        }
                                    }
                                    ServiceTab::Setup => {
                                        if show_setup_inventory(
                                            ui,
                                            host,
                                            &report,
                                            palette,
                                            protocol,
                                            busy || checking,
                                            &mut request_manual_scan,
                                            &mut requested_setup_action,
                                            &mut self.manual_protocol,
                                        ) {
                                            self.active_tab = ServiceTab::ManualSteps;
                                        }
                                    }
                                    ServiceTab::HostDetails => {
                                        Self::show_accordion_panel(
                                            ui,
                                            &report,
                                            protocol,
                                            host.vnc.as_ref().map_or(0, |profile| profile.port),
                                                                                        &mut request_manual_scan,
                                            &mut self.manual_copied,
                                            palette,
                                            ServiceTab::
HostDetails,
                                        );
                                    }
                                    ServiceTab::ManualSteps => {
                                        let mut manual_protocol = self.manual_protocol.unwrap_or(protocol);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.selectable_value(&mut manual_protocol, DesktopProtocol::Rdp, "RDP");
                                            ui.selectable_value(&mut manual_protocol, DesktopProtocol::Vnc, "VNC");
                                        });
                                        self.manual_protocol = Some(manual_protocol);
                                        Self::show_accordion_panel(
                                            ui,
                                            &report,
                                            manual_protocol,
                                            host.vnc.as_ref().map_or(5901, |profile| profile.port),
                                            &mut request_manual_scan,
                                            &mut self.manual_copied,
                                            palette,
                                            ServiceTab::ManualSteps,
                                        );
                                        ui.add_space(8.0);
                                        ui.collapsing("OS reference", |ui| {
                                            let entries = super::setup::registry::references();
                                            if entries.is_empty() {
                                                ui.label("Installer reference unavailable.");
                                                return;
                                            }
                                            let current = self.manual_reference.unwrap_or(0).min(entries.len() - 1);
                                            let mut selected = current;
                                            egui::ComboBox::from_id_salt("setup_os_reference")
                                                .selected_text(&entries[current].label)
                                                .show_ui(ui, |ui| {
                                                    for (index, entry) in entries.iter().enumerate() {
                                                        ui.selectable_value(&mut selected, index, &entry.label);
                                                    }
                                                });
                                            self.manual_reference = Some(selected);
                                            let reference = &entries[selected];
                                            ui.weak(format!(
                                                "Priority {} · {} · RDP {} · VNC {}",
                                                reference.priority,
                                                reference.release,
                                                reference.rdp_difficulty,
                                                reference.vnc_difficulty,
                                            ));
                                            ui.weak(format!(
                                                "Init: {} · RDP service: {} · VNC service: {}",
                                                reference.init,
                                                reference.rdp_service,
                                                reference.vnc_service,
                                            ));
                                            ui.weak(format!(
                                                "Support: RDP {} · VNC {} · RDP audio: {} · VNC audio: Linux output over SSH",
                                                reference.rdp_support,
                                                reference.vnc_support,
                                                reference.rdp_audio,
                                            ));
                                            ui.label(&reference.note);
                                            for (title, protocol, port) in [
                                                ("RDP guide", DesktopProtocol::Rdp, 3389),
                                                ("VNC guide", DesktopProtocol::Vnc, 5901),
                                            ] {
                                                ui.collapsing(title, |ui| {
                                                    if let Some(instructions) = super::setup::manual::instructions(
                                                        &reference.report,
                                                        protocol,
                                                        port,
                                                    ) {
                                                        ui.label(instructions.note);
                                                        if !instructions.install.is_empty() {
                                                            show_manual_commands(ui, "Install", &instructions.install, &mut self.manual_copied, palette);
                                                        }
                                                        if !instructions.start.is_empty() {
                                                            show_manual_commands(ui, "Start", &instructions.start, &mut self.manual_copied, palette);
                                                        }
                                                        if !instructions.verify.is_empty() {
                                                            show_manual_commands(ui, "Verify", &instructions.verify, &mut self.manual_copied, palette);
                                                        }
                                                    } else {
                                                        ui.label("No automatic recipe is recorded; follow the distribution's official manual steps.");
                                                    }
                                                    let (note, commands) = super::setup::manual::uninstall_instructions(&reference.report, protocol);
                                                    ui.weak(note);
                                                    show_manual_commands(ui, "Uninstall", &commands, &mut self.manual_copied, palette);
                                                    if protocol == DesktopProtocol::Vnc {
                                                        ui.weak("VNC does not carry audio.");
                                                    }
                                                });
                                            }
                                        });
                                    }
                                    ServiceTab::RecentChanges => {
                                        requested_undo = show_service_history(
                                            ui,
                                            host,
                                            protocol,
                                            &report,
                                            history,
                                            !partial_scan && self.action_review.is_none() && self.action_pending.is_none(),
                                            palette,
                                        );
                                    }
                                }
                            }
                            Err(error) => {
                                ui.colored_label(
                                    ui.visuals().error_fg_color,
                                    scan_error_hint(error).unwrap_or("Remote service scan failed."),
                                );
                                let (detail, output) = error.split_once(super::setup::detect::SCAN_OUTPUT_SEPARATOR)
                                    .unwrap_or((error.as_str(), "SSH returned no output."));
                                show_scan_details(ui, detail, output, palette);
                            }
                        }
                    }
                        }); // end ScrollArea
                    ui.add_space(6.0);
                    card_frame(palette, 2, 12.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                        if protocol == DesktopProtocol::Vnc
                            && !current_report.as_ref().is_some_and(|report| report.os_id.as_deref() == Some("windows"))
                        {
                            show_vnc_footer(
                                ui,
                                current_report.as_ref(),
                                palette,
                                busy || partial_scan,
                                checking,
                                &mut requested_vnc_action,
                                &mut requested_intent,
                                &mut requested_manual_install,
                                &mut open_desktop,
                                test_enabled,
                                &mut test_connection,
                            );
                        } else {
                            show_service_footer(
                                ui,
                                current_report.as_ref(),
                                protocol,
                                palette,
                                busy || partial_scan,
                                checking,
                                pending_intent,
                                &mut requested_intent,
                                &mut requested_manual_install,
                                &mut open_desktop,
                                test_enabled,
                                &mut test_connection,
                            );
                        }
                        if self.action_review.is_none() {
                            if let Some(error) = &self.desktop_sign_in_error {
                                ui.colored_label(palette.warning, error);
                            }
                        }
                    });
                });
            self.scan_window_open = open;
        }
        if requested_manual_install {
            self.active_tab = ServiceTab::ManualSteps;
        }
        if test_connection {
            self.active_tab = ServiceTab::Status;
            self.start_scan(host.clone(), key.clone(), timeout, ui.ctx().clone(), Some(protocol));
        } else if request_manual_scan && self.pending.is_none() {
            self.start(host.clone(), key.clone(), timeout, ui.ctx().clone());
        }

        if let Some(action) = requested_vnc_action {
            let detected_display = current_report.as_ref().and_then(Self::report_vnc_display);
            match action {
                VncFooterAction::StartSession | VncFooterAction::RestartSession => {
                    let restart = action == VncFooterAction::RestartSession;
                    let display = if restart {
                        detected_display.unwrap_or_else(|| self.vnc_display.max(1))
                    } else {
                        self.vnc_display.max(1)
                    };
                    self.vnc_display = display;
                    self.vnc_session_dialog = Some(VncSessionDialog {
                        host: host.clone(),
                        key: key.clone(),
                        timeout,
                        restart,
                        display,
                        resolution_idx: VNC_RESOLUTIONS
                            .iter()
                            .position(|&(_, resolution)| resolution == "1280x720")
                            .unwrap_or_default(),
                        depth_idx: self.vnc_depth_idx,
                        custom_res: self.vnc_custom_res.clone(),
                        prefill_note: restart,
                        owner: current_report
                            .as_ref()
                            .map(Self::report_owner)
                            .unwrap_or_else(|| report_owner_from_host(host)),
                        output: String::new(),
                        result: None,
                        copied: None,
                        pending: None,
                    });
                }
                VncFooterAction::StopSession => {
                    if let Some(report) = current_report.as_ref() {
                        self.vnc_stop_confirm = Some(VncStopConfirm {
                            host: host.clone(),
                            key: key.clone(),
                            timeout,
                            display: detected_display.unwrap_or_else(|| self.vnc_display.max(1)),
                            pid: Self::report_pid(report),
                            owner: Self::report_owner(report),
                            copied: None,
                            output: String::new(),
                            result: None,
                        });
                    }
                }
                VncFooterAction::TestLogin => {
                    self.vnc_login_dialog = Some(VncLoginDialog {
                        host: host.clone(),
                        key: key.clone(),
                        config_path: config_path.to_path_buf(),
                        display: detected_display.unwrap_or_else(|| self.vnc_display.max(1)),
                        password: zeroize::Zeroizing::new(String::new()),
                        visible: false,
                        status: None,
                        pending: None,
                    });
                }
            }
        }

        if let Some((protocol, intent)) =
            requested_setup_action.or(requested_intent.map(|intent| (protocol, intent)))
        {
            if let Some((_, Ok(report), _)) =
                self.last.as_ref().filter(|(tested, _, _)| tested == &key)
            {
                if let Ok(plan) = setup_action_plan(host, report, protocol, intent) {
                    self.action_password.clear();
                    self.action_vnc_password.clear();
                    self.action_vnc_password_confirm.clear();
                    let plan_needs_sudo = plan.steps.iter().any(|step| step.needs_root);
                    self.action_review = Some(PendingAction {
                        host: host.clone(),
                        key: key.clone(),
                        protocol,
                        plan,
                        intent,
                        remove_desktop_confirmed: false,
                        needs_password: plan_needs_sudo
                            && report.uid != Some(0)
                            && report.passwordless_sudo != Some(true),
                        sudo_available: !plan_needs_sudo || report.uid == Some(0)
                            || report.sudo_available != Some(false),
                        password_attempts: 0,
                        focus_requested: false,
                        review_copied: None,
                        distro: report
                            .os_pretty_name
                            .clone()
                            .or_else(|| report.os_id.clone()),
                        os_id: report.os_id.clone(),
                        os_version: report.os_version.clone(),
                        prior_unit_active: report.service(protocol).unit_active,
                        prior_unit_enabled: report.service(protocol).unit_enabled,
                    });
                }
            }
        }

        if let Some(record) = requested_undo {
            if protocol == DesktopProtocol::Rdp {
                if let Some((_, Ok(report), _)) =
                    self.last.as_ref().filter(|(tested, _, _)| tested == &key)
                {
                    let service = report.service(protocol);
                    if report.init_system == Some(super::setup::model::InitSystem::Systemd)
                        && service.unit_present == Some(true)
                    {
                        if let Ok(plan) = super::setup::plan::build_restore_plan(
                            report,
                            record.prior_unit_active,
                            record.prior_unit_enabled,
                            service.unit_active,
                            service.unit_enabled,
                            service.configured_loopback,
                        ) {
                            self.action_password.clear();
                            self.action_review = Some(PendingAction {
                                host: host.clone(),
                                key: key.clone(),
                                protocol,
                                plan,
                                intent: super::setup::plan::Intent::RestoreState,
                                remove_desktop_confirmed: false,
                                needs_password: report.uid != Some(0)
                                    && report.passwordless_sudo != Some(true),
                                sudo_available: report.uid == Some(0)
                                    || report.sudo_available != Some(false),
                                password_attempts: 0,
                                focus_requested: false,
                                review_copied: None,
                                distro: report
                                    .os_pretty_name
                                    .clone()
                                    .or_else(|| report.os_id.clone()),
                                os_id: report.os_id.clone(),
                                os_version: report.os_version.clone(),
                                prior_unit_active: service.unit_active,
                                prior_unit_enabled: service.unit_enabled,
                            });
                        }
                    }
                }
            }
        }

        self.show_action_review(ui, &key, palette);
        self.show_vnc_session_dialog(ui, palette);
        self.show_vnc_stop_review(ui, palette);
        self.show_vnc_login_dialog(ui, palette);
        open_desktop
    }

    fn show_vnc_session_dialog(&mut self, ui: &mut egui::Ui, palette: &crate::theme::ThemePalette) {
        if self.vnc_session_dialog.is_none() {
            return;
        }
        let id = egui::Id::new("vnc_session_dialog");
        let ctx = ui.ctx().clone();
        let allow_cancel = self
            .vnc_session_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.pending.is_none());
        let mut cancel = false;
        let mut run = false;
        subdialog_backdrop(&ctx, id, palette, &mut cancel, allow_cancel);
        if let Some(dialog) = &mut self.vnc_session_dialog {
            if let Some(result) = dialog.pending.as_ref()
                .and_then(|receiver| poll_vnc_session_output(receiver, &mut dialog.output))
            {
                dialog.pending = None;
                dialog.result = Some(result);
                let (host, key, timeout) = (dialog.host.clone(), dialog.key.clone(), dialog.timeout);
                self.last = None;
                self.history_cache = None;
                self.start(host, key, timeout, ctx.clone());
            }
        }

        let screen = ctx.screen_rect();
        let width = (screen.width() - 40.0).clamp(220.0, 440.0);
        dialog_window(
            if self.vnc_session_dialog.as_ref().is_some_and(|dialog| dialog.restart) {
                "Restart session"
            } else {
                "Start a session"
            },
            id.with("window"),
            palette,
            screen,
        )
        // egui 0.29 places ComboBox popups on Foreground.
        .order(Order::Foreground)
        .default_width(width)
        .min_width(width)
        .max_width(width)
        .frame(card_frame(palette, 1, 14.0))
        .show(&ctx, |ui| {
            apply_dialog_style(ui, palette);
            kit::apply_text_styles(ui);
            ui.set_width(width);
            let Some(dialog) = self.vnc_session_dialog.as_mut() else {
                return;
            };
            ui.horizontal(|ui| {
                ui.strong(if dialog.restart { "Restart session" } else { "Start a session" });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = dialog_button(ui, crate::lucide::X, "Close", palette);
                    kit::focus_ring(ui, palette, &close, close.rect, 8.0);
                    if allow_cancel && close.clicked() {
                        cancel = true;
                    }
                });
            });
            if dialog.pending.is_some() || dialog.result.is_some() {
                cancel |= show_vnc_action_output(ui, id.with("output"), &mut dialog.output, dialog.result.as_ref(), palette);
                return;
            }
            if dialog.prefill_note {
                ui.weak("Could not read the running session settings. Defaults are shown.");
            }

            let resolutions: Vec<_> = VNC_RESOLUTIONS
                .iter()
                .enumerate()
                .map(|(index, &(label, _))| (index, label))
                .collect();
            let depths: Vec<_> = VNC_DEPTHS
                .iter()
                .enumerate()
                .map(|(index, &(label, _))| (index, label))
                .collect();
            let custom_index = VNC_RESOLUTIONS.len() - 1;
            ui.add_enabled_ui(allow_cancel, |ui| {
                ui.columns(3, |columns| {
                    kit::drag_field(
                        &mut columns[0], palette, "Display", &mut dialog.display,
                        1..=99, ":", false, None,
                    );
                    kit::select_field(
                        &mut columns[1], palette, "Resolution", &mut dialog.resolution_idx,
                        &resolutions, None,
                    );
                    kit::select_field(
                        &mut columns[2], palette, "Color depth", &mut dialog.depth_idx,
                        &depths, None,
                    );
                });
                if dialog.resolution_idx == custom_index {
                    kit::field_label(ui, "Custom resolution", false, palette);
                    kit::text_field(
                        ui, dialog.custom_res.get_or_insert_with(|| "1920x1080".to_owned()),
                        "1920x1080", false, palette,
                    );
                }
            });
            ui.weak("VNC listens on localhost through the SSH tunnel.");
            let command = vnc_session_command(dialog);
            if let Some(command) = &command {
                modal_code_block(ui, &format!("$ {command}"), id.with("preview"), palette, &mut dialog.copied);
            } else {
                ui.colored_label(palette.danger, "Use a display from :1 to :99 and a resolution from 320×240 to 8192×8192.");
            }
            let owner = dialog.owner.clone();
            ui.label(egui::RichText::new(format!("Runs as {owner}")).small().color(palette.text_muted));
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 28.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let cancel_btn = ui.add_enabled(
                        allow_cancel,
                        compact_tonal_button("Cancel", palette.bg_button, palette.text_primary),
                    );
                    kit::focus_ring(ui, palette, &cancel_btn, cancel_btn.rect, 8.0);
                    if allow_cancel && cancel_btn.clicked() {
                        cancel = true;
                    }
                    let run_label = if dialog.restart { "Restart VNC" } else { "▶  Start VNC" };
                    let run_btn = ui.add_enabled(
                        allow_cancel && command.is_some(),
                        compact_tonal_button(run_label, palette.accent, palette.accent_text),
                    );
                    kit::focus_ring(ui, palette, &run_btn, run_btn.rect, 8.0);
                    if run_btn.clicked() {
                        run = true;
                    }
                },
            );
        });
        if cancel && allow_cancel {
            self.vnc_session_dialog = None;
            return;
        }
        if run && allow_cancel {
            self.spawn_vnc_session(&ctx);
        }
    }

    fn spawn_vnc_session(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.vnc_session_dialog.as_mut() else {
            return;
        };
        let Some(command) = vnc_session_command(dialog) else {
            return;
        };
        let display = dialog.display;
        let steps: Vec<(&'static str, String)> = if dialog.restart {
            vec![
                (
                    "Stopping old session",
                    format!("vncserver -kill :{display} || true"),
                ),
                ("Starting new session", command),
            ]
        } else {
            vec![("Starting session", command)]
        };
        dialog.pending = Some(run_vnc_session_steps(dialog.host.clone(), dialog.timeout, steps, ctx.clone()));
    }

    fn show_vnc_login_dialog(&mut self, ui: &mut egui::Ui, palette: &crate::theme::ThemePalette) {
        if self.vnc_login_dialog.is_none() {
            return;
        }
        let id = egui::Id::new("vnc_login_dialog");
        let ctx = ui.ctx().clone();
        let results = self
            .vnc_login_dialog
            .as_ref()
            .and_then(|dialog| dialog.pending.as_ref())
            .map(|receiver| receiver.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        if let Some(result) = results.into_iter().last() {
            let key = self.vnc_login_dialog.as_ref().unwrap().key.clone();
            if let Some(dialog) = self.vnc_login_dialog.as_mut() {
                dialog.status = Some(result.clone());
                dialog.pending = None;
            }
            self.vnc_auth_result = Some((key, result));
        }

        let allow_cancel = self
            .vnc_login_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.pending.is_none());
        let mut cancel = false;
        let mut test = false;
        if allow_cancel && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        subdialog_backdrop(&ctx, id, palette, &mut cancel, allow_cancel);

        let width = (ctx.screen_rect().width() - 64.0).clamp(220.0, 440.0);
        dialog_window("Test VNC login", id.with("window"), palette, ctx.screen_rect())
            .default_height(0.0)
            .min_width(width)
            .max_width(width)
            .show(&ctx, |ui| {
                apply_dialog_style(ui, palette);
                ui.set_width(width);
                let Some(dialog) = self.vnc_login_dialog.as_mut() else {
                    return;
                };
                let pending = dialog.pending.is_some();
                let local_port = 5900u16.saturating_add(dialog.display as u16);

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(crate::lucide::LOCK).size(17.0).color(palette.accent));
                    ui.label(egui::RichText::new("Test VNC login").size(17.0).strong());
                    ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close = ui.add_enabled_ui(!pending, |ui| {
                            dialog_button(ui, crate::lucide::X, "Close", palette)
                        }).inner;
                        cancel |= close.clicked();
                    });
                });

                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&dialog.host.name).size(12.0).color(palette.text_secondary));
                    ui.label(egui::RichText::new(format!("Display :{} · Local port {local_port}", dialog.display))
                        .monospace().small().color(palette.text_muted));
                });
                ui.add_space(10.0);

                ui.label(egui::RichText::new("VNC password").size(12.0).strong());
                let enter_pressed = ui.add_enabled_ui(!pending, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().interact_size.y = 26.0;
                        let eye_width = 30.0;
                        let field_width = (ui.available_width() - eye_width - ui.spacing().item_spacing.x).max(0.0);
                        let password = ui.add_sized(
                            [field_width, 26.0],
                            egui::TextEdit::singleline(&mut *dialog.password)
                                .password(!dialog.visible)
                                .hint_text(egui::RichText::new("Enter your VNC password").color(palette.text_muted)),
                        );
                        focus_lock(&ctx, &password, id.with("password_focus"), true);
                        let (icon, hint) = if dialog.visible {
                            (crate::lucide::EYE_OFF, "Hide password")
                        } else {
                            (crate::lucide::EYE, "Show password")
                        };
                        if ui.add(
                            compact_tonal_button(icon, palette.bg_input, palette.text_secondary)
                                .min_size(egui::vec2(eye_width, password.rect.height())),
                        ).on_hover_text(hint).clicked()
                        {
                            dialog.visible = !dialog.visible;
                        }
                        password.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    }).inner
                }).inner;
                ui.label(egui::RichText::new("Classic VNC passwords are limited to 8 bytes.")
                    .small().color(palette.text_muted));

                if pending || dialog.status.is_some() {
                    ui.add_space(6.0);
                    let (label, color, detail) = match &dialog.status {
                        Some(Ok(message)) => ("Login verified", palette.success, message.as_str()),
                        Some(Err(error)) => ("Login test failed", palette.danger, error.as_str()),
                        None => ("Testing login…", palette.accent, "Connecting through SSH and checking VNC authentication."),
                    };
                    egui::Frame::none()
                        .fill(tonal_fill(palette.bg_subtle, color, 9.0))
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 9.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if pending {
                                    ui.add(egui::Spinner::new().size(13.0));
                                }
                                ui.label(egui::RichText::new(label).size(12.0).strong().color(color));
                            });
                            ui.label(egui::RichText::new(detail).size(11.5).color(palette.text_secondary));
                        });
                }

                ui.collapsing("Connection details", |ui| {
                    ui.label(egui::RichText::new(format!(
                        "SSH tunnel → 127.0.0.1:{local_port} → VNC authentication"
                    )).monospace().small().color(palette.text_muted));
                });
                ui.add_space(3.0);
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 28.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let can_test = !pending && !dialog.password.is_empty();
                    let test_btn = ui.add_enabled(
                        can_test,
                        egui::Button::new(egui::RichText::new(if pending { "Testing…" } else { "Test login" })
                            .strong().color(palette.accent_text))
                            .fill(palette.accent)
                            .stroke(Stroke::NONE)
                            .rounding(Rounding::same(8.0))
                            .min_size(egui::vec2(84.0, 28.0)),
                    );
                    test |= test_btn.clicked() || (can_test && enter_pressed);
                    let cancel_btn = ui.add_enabled_ui(!pending, |ui| {
                        dialog_button(ui, "Cancel", "Cancel", palette)
                    }).inner;
                    cancel |= cancel_btn.clicked();
                });
            });
        if cancel && allow_cancel {
            ctx.data_mut(|data| data.remove::<bool>(id.with("password_focus")));
            self.vnc_login_dialog = None;
            return;
        }
        if test && allow_cancel {
            self.spawn_vnc_login(&ctx);
        }
    }

    fn spawn_vnc_login(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.vnc_login_dialog.as_ref() else {
            return;
        };
        let host = dialog.host.clone();
        let config_path = dialog.config_path.clone();
        let password = dialog.password.clone();
        let port = 5900u16.saturating_add(dialog.display as u16);
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let dialog = self.vnc_login_dialog.as_mut().unwrap();
            dialog.status = None;
            dialog.pending = Some(rx);
            dialog.password.clear();
            dialog.visible = false;
        }
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result =
                super::vnc::authenticate_session(&host, Some(&config_path), port, &password);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn show_vnc_stop_review(&mut self, ui: &mut egui::Ui, palette: &crate::theme::ThemePalette) {
        if let (Some(receiver), Some(confirm)) = (&self.vnc_stop_pending, &mut self.vnc_stop_confirm) {
            if let Some(result) = poll_vnc_session_output(receiver, &mut confirm.output) {
                self.vnc_stop_pending = None;
                confirm.result = Some(result);
                let (host, key, timeout) = (confirm.host.clone(), confirm.key.clone(), confirm.timeout);
                self.last = None;
                self.history_cache = None;
                self.start(host, key, timeout, ui.ctx().clone());
            }
        }

        if self.vnc_stop_confirm.is_none() {
            return;
        }
        let id = egui::Id::new("vnc_stop_review");
        let ctx = ui.ctx().clone();
        let running = self.vnc_stop_pending.is_some();
        let mut cancel = false;
        let mut stop = false;
        if !running && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        subdialog_backdrop(&ctx, id, palette, &mut cancel, !running);

        let screen = ctx.screen_rect();
        let width = (screen.width() - 40.0).clamp(220.0, 440.0);
        dialog_window(
            "Stop VNC session",
            id.with("window"),
            palette,
            screen,
        )
        .default_width(width)
        .min_width(width)
        .max_width(width)
        .frame(card_frame(palette, 1, 14.0))
        .show(&ctx, |ui| {
            apply_dialog_style(ui, palette);
            kit::apply_text_styles(ui);
            ui.set_width(width);
            let Some(confirm) = self.vnc_stop_confirm.as_mut() else {
                return;
            };
            ui.horizontal(|ui| {
                ui.strong("Stop VNC session");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = dialog_button(ui, crate::lucide::X, "Close", palette);
                    focus_lock(&ctx, &close, id.with("close_focus"), false);
                    if !running && close.clicked() {
                        cancel = true;
                    }
                });
            });
            if running || confirm.result.is_some() {
                cancel |= show_vnc_action_output(ui, id.with("output"), &mut confirm.output, confirm.result.as_ref(), palette);
                return;
            }
            ui.add(
                egui::Label::new(egui::RichText::new(format!(
                    "Stopping display :{} will disconnect everyone currently using it.",
                    confirm.display
                )))
                .wrap(),
            );
            ui.add_space(8.0);
            let detail = match confirm.pid {
                Some(pid) => format!("PID {pid} · owned by {}", confirm.owner),
                None => format!("Owner {}", confirm.owner),
            };
            ui.label(
                egui::RichText::new(detail)
                    .small()
                    .color(palette.text_muted),
            );
            ui.add_space(8.0);
            let command = format!("$ vncserver -kill :{}", confirm.display);
            modal_code_block(
                ui,
                &command,
                id.with("command"),
                palette,
                &mut confirm.copied,
            );
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 28.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    cancel |= ui.add(compact_tonal_button("Cancel", palette.bg_button, palette.text_primary)).clicked();
                    stop |= ui.add(compact_tonal_button("■  Stop session", palette.danger, Color32::WHITE)).clicked();
                },
            );
        });
        if cancel && !running {
            self.vnc_stop_confirm = None;
            return;
        }
        if stop && !running {
            self.spawn_vnc_stop(&ctx);
        }
    }

    fn spawn_vnc_stop(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.vnc_stop_confirm.as_ref() else {
            return;
        };
        let steps = vec![("Stopping VNC session", format!("vncserver -kill :{}", confirm.display))];
        self.vnc_stop_pending = Some(run_vnc_session_steps(
            confirm.host.clone(), confirm.timeout, steps, ctx.clone(),
        ));
    }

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

    /// Expanded accordion panels appear in the scrollable body below the status card
    /// (one open at a time, scrolled into view).
    fn show_accordion_panel(
        ui: &mut egui::Ui,
        report: &super::setup::model::ServiceInventoryReport,
        protocol: DesktopProtocol,
        configured_port: u16,
        request_manual_scan: &mut bool,
        manual_copied: &mut Option<Instant>,
        palette: &crate::theme::ThemePalette,
        tab: ServiceTab,
    ) {
        use super::setup::model::InitSystem;
        match tab {
            ServiceTab::HostDetails => {
                let windows = report.os_id.as_deref() == Some("windows");
                status_card(ui, palette, crate::lucide::LAYERS, "Overview", |ui| {
                    ui.columns(2, |columns| {
                        columns[0].horizontal(|ui| {
                            card_frame(palette, 3, 9.0)
                                .inner_margin(egui::Margin::same(8.0))
                                .show(ui, |ui| {
                                    if let Some(logo) = report.os_id.as_deref()
                                        .and_then(|id| super::os_logo::texture(ui.ctx(), id))
                                    {
                                        ui.image((logo.id(), egui::Vec2::splat(26.0)));
                                    } else {
                                        ui.label(crate::lucide::MONITOR);
                                    }
                                });
                            ui.vertical(|ui| {
                                let name = report.os_pretty_name.as_deref()
                                    .or(report.os_id.as_deref())
                                    .unwrap_or("Operating system unknown");
                                ui.add(egui::Label::new(egui::RichText::new(name).strong()).wrap());
                                if let Some(version) = report.os_version.as_deref() {
                                    ui.weak(format!("Release {version}"));
                                }
                            });
                        });
                        let init = match report.init_system {
                            Some(InitSystem::Systemd) => "systemd",
                            Some(InitSystem::OpenRc) => "OpenRC",
                            Some(InitSystem::Other) => "Other",
                            Some(InitSystem::Unknown) | None => "Unknown",
                        };
                        host_detail_row(&mut columns[1], "Init system", init, palette, None);
                        if let Some(manager) = &report.package_manager {
                            host_detail_row(&mut columns[1], "Packages", manager, palette, None);
                        }
                    });
                });
            let audio_status = match (protocol, report.xrdp_audio_installed) {
                (DesktopProtocol::Vnc, _) if windows => "SSH audio playback requires a Linux desktop host.",
                (DesktopProtocol::Vnc, _) => "Enable Play remote audio over SSH in the VNC profile. Use the same SSH and desktop account with PulseAudio or PipeWire.",
                (DesktopProtocol::Rdp, _) if report.os_id.as_deref() == Some("windows") => "Windows Remote Desktop manages audio through Windows settings and policy.",
                (_, Some(true)) if report.xrdp_audio_stack_mismatch() => "The installed module differs from the SSH user sound server. Check the XRDP desktop sound server or select SSH playback in the RDP profile.",
                (_, Some(true)) if report.xrdp_audio_files_present == Some(true) => "Module and startup entry found. Audio routing in the XRDP desktop still needs verification.",
                (_, Some(true)) => "Package installed. Module or startup files could not be confirmed. Check audio routing inside the XRDP desktop.",
                (_, Some(false)) if report.audio_stack.is_none() => "Module missing. Sound server unknown. Check the intended XRDP session in Manual steps.",
                (_, Some(false)) if report.xrdp_audio_candidate.is_some() => "The SSH user's sound server has a matching package candidate. See Setup for prerequisites.",
                (_, Some(false)) => "No matching module was found in the configured repositories.",
                _ => "The scan could not identify an active sound server and matching module. Use Manual Steps.",
            };
                status_card(ui, palette, crate::lucide::MONITOR, "Display & session", |ui| {
                    ui.columns(2, |columns| {
                        let desktops = &mut columns[0];
                        if !windows {
                            desktops.weak("Available X11 desktops");
                            if report.desktop_sessions.is_empty() {
                                desktops.label("None detected");
                            } else {
                                desktops.horizontal_wrapped(|ui| {
                                    for session in &report.desktop_sessions {
                                        egui::Frame::none()
                                            .fill(tier_fill(palette, 3))
                                            .rounding(Rounding::same(8.0))
                                            .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                                            .show(ui, |ui| { ui.label(session); });
                                    }
                                });
                            }
                        }
                        let audio = &mut columns[1];
                        audio.label(format!("{}  Session audio", crate::lucide::VOLUME_2));
                        audio.add(egui::Label::new(audio_status).wrap());
                        if let Some(stack) = &report.audio_stack {
                            audio.weak(format!("SSH user sound server · {stack}"));
                        }
                        if protocol == DesktopProtocol::Rdp && !windows && report.rdp.installed == Some(true) {
                            audio.add(egui::Label::new("Play a test sound inside the intended XRDP desktop, then run these commands in that desktop's terminal. Check that the default sink is the XRDP sink and the test stream appears under that sink's index.").wrap());
                            let commands = [
                                "pactl info".to_owned(),
                                "pactl get-default-sink".to_owned(),
                                "pactl list short sinks".to_owned(),
                                "pactl list short sink-inputs".to_owned(),
                            ];
                            show_manual_commands(audio, "Check the XRDP desktop audio route", &commands, manual_copied, palette);
                        }
                    });
                });
                if report.os_id.is_some() && !windows {
                    status_card(ui, palette, crate::lucide::FILE_TEXT, "Startup files", |ui| {
                        for (label, present) in [
                            ("RDP startup file", report.rdp_session_file),
                            ("VNC startup file", report.vnc_session_file),
                        ] {
                            let (status, confirmed) = match (report.uid, present) {
                                (Some(0), _) => ("Use a regular desktop user to check session files.", None),
                                (_, Some(true)) => ("Found for the SSH user. Session startup unverified.", Some(true)),
                                (_, Some(false)) => ("No startup file found at the usual paths.", None),
                                _ => ("Startup file status unknown.", None),
                            };
                            check_item(ui, label, confirmed, status, palette);
                        }
                    });
                }
                status_card(ui, palette, crate::lucide::CPU, "Resources", |ui| {
                    for (icon, label, available, total, description) in [
                        (crate::lucide::CPU, "Memory", report.available_memory_mb, report.total_memory_mb, "available"),
                        (crate::lucide::HARD_DRIVE, "Disk", report.free_disk_mb, report.total_disk_mb, "free in home"),
                    ] {
                        ui.columns(2, |columns| {
                            let value = available.map_or_else(
                                || "Unavailable".to_owned(),
                                |value| format!("{value} MiB {description}"),
                            );
                            columns[0].label(format!("{icon}  {label}"));
                            columns[0].weak(value);
                            if let (Some(available), Some(total)) = (available, total) {
                                if total > 0 && available <= total {
                                    let fraction = available as f32 / total as f32;
                                    columns[1].add(
                                        egui::ProgressBar::new(fraction)
                                            .desired_height(7.0)
                                            .fill(palette.accent),
                                    );
                                    columns[1].weak(format!("{:.0}% of {:.2} GiB", fraction * 100.0, total as f64 / 1024.0));
                                }
                            }
                        });
                    }
                });
                status_card(ui, palette, crate::lucide::LOCK, "Access", |ui| {
                    if windows {
                        host_detail_row(ui, "OpenSSH Server", report.windows_sshd_state.as_deref().unwrap_or("Unknown"), palette, None);
                    } else {
                        let sudo = match (report.sudo_available, report.passwordless_sudo) {
                            (Some(true), Some(true)) => "Available without a password",
                            (Some(true), _) => "Available · may require a password",
                            (Some(false), _) => "Unavailable",
                            (None, _) => "Unknown",
                        };
                        host_detail_row(ui, "sudo", sudo, palette, None);
                    }
                    for hint in &report.firewall_hints {
                        let (label, tooltip) = friendly_firewall_hint(hint);
                        host_detail_row(ui, "Firewall", label, palette, tooltip);
                    }
                    if let Some(Ok(info)) = report.handshake(protocol) {
                        host_detail_row(ui, "Last check", &with_auth_notice_once(info), palette, None);
                    }
                });
            }
            ServiceTab::ManualSteps => {
                egui::Frame::none()
                .fill(tier_fill(palette, 2))
                .rounding(Rounding::same(12.0))
                .stroke(Stroke::NONE)
                .inner_margin(egui::Margin::same(16.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(egui::RichText::new("Manual steps").size(14.0).strong().color(palette.text_primary));
                    ui.add_space(8.0);
                    let Some(instructions) = super::setup::manual::instructions(
                        report,
                        protocol,
                        if protocol == DesktopProtocol::Rdp {
                            report.rdp.configured_port.unwrap_or(3389)
                        } else {
                            configured_port
                        },
                    ) else {
                        ui.label("No automatic guidance is available for this distribution. Use its official xrdp/TigerVNC documentation. The app will not guess package or service commands.");
                        return;
                    };
                    ui.label(instructions.note);
                    if report.service(protocol).exposure() == super::setup::model::Exposure::AllInterfaces {
                        let guidance = match protocol {
                            DesktopProtocol::Rdp => "Use the xrdp documentation for your installed version to bind the listener to loopback. Verify the SSH tunnel before depending on it.",
                            DesktopProtocol::Vnc => "Use the TigerVNC documentation for your installed version to bind the session to loopback. Restarting the session disconnects its viewers.",
                        };
                        ui.label(guidance);
                    }
                    if !instructions.install.is_empty() {
                        show_manual_commands(ui, "Install manually", &instructions.install, manual_copied, palette);
                    }
                    let (uninstall_note, uninstall_commands) =
                        super::setup::manual::uninstall_instructions(report, protocol);
                    ui.label(uninstall_note);
                    if !instructions.uninstall.is_empty() {
                        show_manual_commands(ui, "Uninstall detected packages", &instructions.uninstall, manual_copied, palette);
                    }
                    show_manual_commands(ui, "Uninstall manually", &uninstall_commands, manual_copied, palette);
                    if !instructions.start.is_empty() {
                        show_manual_commands(ui, "Start manually", &instructions.start, manual_copied, palette);
                    }
                    if !instructions.verify.is_empty() {
                        show_manual_commands(ui, "Verify", &instructions.verify, manual_copied, palette);
                    }
                    if let Ok(plan) = super::setup::plan::build_plan(
                        report, protocol, super::setup::plan::Intent::Uninstall,
                    ) {
                        for warning in &plan.warnings {
                            ui.colored_label(palette.warning, warning.as_str());
                        }
                        let commands: Vec<_> = plan.steps.iter()
                            .map(|step| step.command.to_string())
                            .collect();
                        show_manual_commands(ui, "Current automatic uninstall plan", &commands, manual_copied, palette);
                    }
                    if report.os_id.as_deref() != Some("windows") {
                        let commands = super::setup::manual::xfce_uninstall_commands(report);
                        if !commands.is_empty() {
                            ui.weak("Log out of all XFCE sessions. Preview and review package changes before removing a manually installed desktop.");
                            show_manual_commands(ui, "Uninstall XFCE manually", &commands, manual_copied, palette);
                        }
                    }
                    if ui.button("I did it manually, check again").clicked() {
                        *request_manual_scan = true;
                    }
                });
            }
            ServiceTab::Status | ServiceTab::Setup | ServiceTab::RecentChanges => {}
        }
    }

    fn show_action_review(
        &mut self,
        ui: &mut egui::Ui,
        key: &str,
        palette: &crate::theme::ThemePalette,
    ) {
        let Some(action) = self
            .action_review
            .as_ref()
            .filter(|action| action.key == key)
        else {
            return;
        };
        let running = self.action_pending.is_some();
        let xfce_settings_only = action.intent == Intent::RemoveDesktopData
            && !action.plan.steps.iter().any(|step| step.id == "uninstall");
        let focus_once = !action.focus_requested;
        let destructive = is_destructive_intent(action.intent);
        let mut review_copied = action.review_copied;
        let mut remove_desktop_confirmed = action.remove_desktop_confirmed;
        let offer_rdp_stop_choices = action.intent == Intent::Stop
            && action.plan.steps.iter().any(|step| step.id == "end-xrdp-sessions");
        let reset_intent = if action.intent == Intent::RemoveDesktop {
            Intent::RemoveDesktopData
        } else {
            Intent::UninstallReset
        };
        let reset_plan = if matches!(action.intent, Intent::Uninstall | Intent::RemoveDesktop)
            && !action.plan.steps.iter().any(|step| step.id == "sign-out-xfce")
        {
            self.last.as_ref().and_then(|(tested, result, _)| {
                if tested != key {
                    return None;
                }
                let report = result.as_ref().ok()?;
                setup_action_plan(&action.host, report, action.protocol, reset_intent).ok()
            })
        } else {
            None
        };
        let offer_xfce_sign_out = matches!(action.intent, Intent::RemoveDesktop | Intent::RemoveDesktopData)
            && self.action_result.as_ref().is_some_and(|result| {
                result.as_ref().is_err_and(|error| error.contains("XFCE is still running"))
            })
            && self.last.as_ref().is_some_and(|(tested, result, _)| {
                tested == key && result.as_ref().is_ok_and(|report| {
                    report.scan_issue.is_none() && report.init_system == Some(super::setup::model::InitSystem::Systemd)
                })
            });
        let mut review_xfce_sign_out = false;
        let mut review_reset = false;
        let mut review_dependencies = None;
        let mut approve = false;
        let mut stop_rdp_only = false;
        let mut cancel = false;
        let mut cancel_after_step = false;
        let id = egui::Id::new(("service_action_review", key));
        let ctx = ui.ctx().clone();
        let confirmation_id = id.with("cancel-confirmation");
        let mut confirmation = ctx.data(|data| data.get_temp::<bool>(confirmation_id));
        if confirmation.is_none() && !running && ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        subdialog_backdrop(&ctx, id, palette, &mut cancel, !running && confirmation.is_none());
        let screen = ctx.screen_rect();
        let width = (screen.width() - 56.0).clamp(220.0, 510.0);
        dialog_window("Review remote service action", id.with("window"), palette, screen)
            .interactable(confirmation.is_none())
            .min_width(width)
            .max_width(width)
            .frame(card_frame(palette, 1, 14.0))
            .show(&ctx, |ui| {
                apply_dialog_style(ui, palette);
                kit::apply_text_styles(ui);
                ui.spacing_mut().interact_size.y = 24.0;
                ui.set_width(width);
                let Some(action) = self.action_review.as_ref().filter(|action| action.key == key) else {
                    return;
                };
                ui.horizontal(|ui| {
                    egui::Frame::none()
                        .fill(palette.accent_subtle)
                        .rounding(Rounding::same(9.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(crate::lucide::MONITOR).size(18.0).color(palette.accent));
                        });
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(action.plan.summary).size(15.0).strong());
                        if let (Some(os), Some(version)) = (&action.os_id, &action.os_version) {
                            ui.weak(format!("{os} {version}"));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !running && dialog_button(ui, crate::lucide::X, "Close", palette).clicked() {
                            cancel = true;
                        }
                    });
                });
                ui.add_space(8.0);

                if running || self.action_result.is_some() {
                    ui.add_space(8.0);
                    if let Some(result) = &self.action_result {
                        match result {
                            Ok(_) => {
                                ui.colored_label(palette.success, "Action completed");
                            }
                            Err(error) => {
                                let (status, color) = if error.starts_with("Cancelled") {
                                    ("Action cancelled", palette.warning)
                                } else {
                                    ("Action failed", palette.danger)
                                };
                                ui.colored_label(color, status);
                                if let Some(hint) = action_error_hint(error) {
                                    ui.label(egui::RichText::new(hint).small());
                                }
                            }
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.vertical(|ui| {
                                if let Some((completed, total)) = self.action_progress {
                                    if completed < total {
                                        ui.strong(format!("Step {} of {total}", completed + 1));
                                    } else {
                                        ui.strong("Verifying action");
                                    }
                                } else {
                                    ui.strong("Checking service state");
                                }
                                if !self.action_status.is_empty() {
                                    ui.weak(self.action_status.as_str());
                                }
                            });
                        });
                        if let Some((completed, total)) = self.action_progress.filter(|(_, total)| *total > 0) {
                            ui.add(egui::ProgressBar::new(completed as f32 / total as f32)
                                .desired_height(5.0)
                                .fill(palette.accent));
                        }
                    }
                    if let Some(error) = &self.desktop_sign_in_error {
                        ui.colored_label(palette.warning, error);
                    }
                    if let Some(warning) = &self.action_history_warning {
                        ui.colored_label(palette.warning, warning);
                    }
                    let offer_dependencies = self.action_result.as_ref().is_some_and(Result::is_ok)
                        && !self.unused_apt_packages.is_empty();
                    let output_height = if offer_dependencies {
                        (screen.height() - 305.0).clamp(65.0, 180.0)
                    } else {
                        (screen.height() - 170.0).clamp(90.0, 280.0)
                    };
                    show_setup_terminal(ui, id.with("logs"), &mut self.action_logs, output_height, palette);
                    if offer_dependencies {
                        status_card(ui, palette, crate::lucide::PACKAGE, "Remove unused dependencies?", |ui| {
                            ui.add(egui::Label::new("APT lists unused packages for the whole host. Select only packages you want to remove.").wrap());
                            egui::ScrollArea::vertical().id_salt(id.with("unused-packages"))
                                .max_height(90.0).auto_shrink([false, true]).show(ui, |ui| {
                                    for (package, selected) in &mut self.unused_apt_packages {
                                        ui.checkbox(selected, package.as_str());
                                    }
                                });
                            ui.horizontal_wrapped(|ui| {
                                let selected = self.unused_apt_packages.iter()
                                    .filter_map(|(package, selected)| selected.then(|| package.clone()))
                                    .collect::<Vec<_>>();
                                if ui.add_enabled(!selected.is_empty(), compact_tonal_button(
                                    "Review selected removal", palette.danger_subtle, palette.danger,
                                )).clicked() {
                                    review_dependencies = super::setup::plan::apt_dependency_removal(&selected);
                                }
                                if kit::secondary_button(ui, "Keep packages", palette).clicked() {
                                    self.unused_apt_packages.clear();
                                }
                            });
                        });
                    }
                    if offer_xfce_sign_out {
                        review_xfce_sign_out = ui.add(compact_tonal_button(
                            "Review XFCE sign-out", palette.danger_subtle, palette.danger,
                        )).clicked();
                    }
                    ui.add_space(6.0);
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 30.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                        if running {
                            if kit::secondary_button(ui, "■  Cancel after step", palette).clicked() {
                                cancel_after_step = true;
                            }
                        } else if kit::secondary_button(ui, "Close", palette).clicked() {
                            cancel = true;
                        }
                    });
                    return;
                }

                if action.intent == Intent::RemoveUnusedAptDependencies {
                    show_setup_terminal(ui, id.with("logs"), &mut self.action_logs, 95.0, palette);
                }
                let commands: Vec<Result<String, String>> = action
                    .plan
                    .steps
                    .iter()
                    .map(|step| {
                        super::setup::exec::command_for_step(
                            step,
                            action.host.user == "root",
                            action.needs_password,
                        )
                    })
                    .collect();
                let credentials_height = if action.needs_password { 54.0 } else { 26.0 }
                    + if action.intent == Intent::SetVncPassword { 100.0 } else { 0.0 };
                let footer_height = credentials_height
                    + if matches!(action.intent, Intent::RemoveDesktop | Intent::RemoveDesktopData) { 58.0 } else { 0.0 }
                    + if offer_rdp_stop_choices { 76.0 } else { 42.0 }
                    + if self.action_status.starts_with("Sudo password was rejected") { 22.0 } else { 0.0 };
                let prior_output_height = if action.intent == Intent::RemoveUnusedAptDependencies { 135.0 } else { 0.0 };
                let steps_height = (screen.height() - 132.0 - footer_height - prior_output_height).clamp(60.0, 310.0);
                card_frame(palette, 2, 10.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt(id.with("steps"))
                        .max_height(steps_height)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if offer_rdp_stop_choices {
                                ui.colored_label(
                                    palette.warning,
                                    "Stopping RDP + desktop sessions signs out active and disconnected XRDP desktops registered with systemd. Unsaved work may be lost.",
                                );
                                ui.weak("Stop RDP only stops the listener. The host’s service dependencies can also stop the session manager.");
                            }
                            if let Some((_, Ok(report), _)) =
                                self.last.as_ref().filter(|(tested, _, _)| tested == key)
                            {
                                let port = report.service(action.protocol).configured_port.unwrap_or(
                                    if action.protocol == DesktopProtocol::Rdp { 3389 } else { 5901 },
                                );
                                if let Some(instructions) = super::setup::manual::instructions(report, action.protocol, port) {
                                    ui.collapsing("Manual guidance", |ui| {
                                        ui.label(&instructions.note);
                                        if action.intent == Intent::InstallAndStart {
                                            show_manual_commands(ui, "Install manually", &instructions.install, &mut review_copied, palette);
                                        }
                                        show_manual_commands(ui, "Verify", &instructions.verify, &mut review_copied, palette);
                                    });
                                }
                            }
                            for (idx, step) in action.plan.steps.iter().enumerate() {
                                card_frame(palette, 2, 10.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal_top(|ui| {
                                        let badge_color = if destructive { palette.danger } else { palette.accent };
                                        egui::Frame::none()
                                            .fill(tonal_fill(palette.bg_card, badge_color, 22.0))
                                            .rounding(Rounding::same(6.0))
                                            .inner_margin(egui::Margin::symmetric(7.0, 4.0))
                                            .show(ui, |ui| {
                                                ui.label(egui::RichText::new(format!("{:02}", idx + 1))
                                                    .small().strong().color(badge_color));
                                            });
                                        ui.label(
                                            egui::RichText::new(step.title)
                                                .strong()
                                                .color(palette.text_primary),
                                        );
                                    });
                                    if offer_rdp_stop_choices && step.id != "stop" {
                                        ui.weak("Stop RDP + desktop sessions only");
                                    }
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(step.effect)
                                            .small()
                                            .color(palette.text_secondary),
                                    );
                                    ui.label(
                                        egui::RichText::new(format!("↩ {}", step.undo_note))
                                            .small()
                                            .color(palette.text_muted),
                                    );
                                    ui.add_space(6.0);
                                    if let Some(script) = super::setup::exec::reviewed_powershell(step) {
                                        ui.collapsing("PowerShell script", |ui| {
                                            modal_code_block(ui, script, id.with(("powershell", idx)), palette, &mut review_copied);
                                        });
                                    }
                                    match &commands[idx] {
                                        Ok(command) if command.contains('\n') => {
                                            ui.collapsing("View command", |ui| {
                                                modal_code_block(ui, command, id.with(("command", idx)), palette, &mut review_copied);
                                            });
                                        }
                                        Ok(command) => modal_code_block(
                                            ui,
                                            command,
                                            id.with(("command", idx)),
                                            palette,
                                            &mut review_copied,
                                        ),
                                        Err(error) => {
                                            ui.colored_label(palette.danger, error.as_str());
                                        }
                                    }
                                });
                                if idx + 1 < action.plan.steps.len() {
                                    ui.add_space(8.0);
                                }
                            }
                            if !action.plan.warnings.is_empty() {
                                ui.add_space(6.0);
                                egui::Frame::none()
                                    .fill(tonal_fill(palette.bg_card, palette.warning, 14.0))
                                    .rounding(Rounding::same(8.0))
                                    .inner_margin(egui::Margin::same(8.0))
                                    .show(ui, |ui| {
                                        for warning in &action.plan.warnings {
                                            ui.add(egui::Label::new(
                                                egui::RichText::new(format!("⚠  {warning}")).small().color(palette.warning),
                                            ).wrap());
                                        }
                                    });
                            }
                        });
                });

                ui.add_space(8.0);
                card_frame(palette, 2, 10.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if matches!(action.intent, Intent::RemoveDesktop | Intent::RemoveDesktopData) {
                        ui.add_space(6.0);
                        ui.checkbox(
                            &mut remove_desktop_confirmed,
                            if xfce_settings_only {
                                "I want to delete this SSH user’s XFCE settings."
                            } else {
                                "I reviewed the XFCE packages and understand this can remove the host’s desktop."
                            },
                        );
                    }

                    // — sudo / password section —
                    if !action.sudo_available {
                        ui.colored_label(
                            palette.danger,
                            "sudo is not available for this SSH user. Use the manual instructions.",
                        );
                    } else if action.needs_password {
                        ui.label(
                            egui::RichText::new(format!(
                                "{}  Administrator password · attempt {}/3",
                                crate::lucide::LOCK,
                                action.password_attempts + 1
                            ))
                            .size(12.0),
                        );
                        let password_palette = crate::theme::ThemePalette {
                            accent: palette.text_muted,
                            ..palette.clone()
                        };
                        let password_resp = kit::text_field(
                            ui,
                            &mut self.action_password,
                            "Enter sudo password…",
                            true,
                            &password_palette,
                        );
                        focus_lock(
                            &ctx,
                            &password_resp,
                            id.with("password_focus"),
                            focus_once && self.action_password.is_empty(),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new("✓ No administrator password required for this action.")
                                .small()
                                .weak(),
                        );
                    }

                    if action.intent == Intent::SetVncPassword {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new("TigerVNC uses the first eight password characters; enter 6–8 printable ASCII characters.").small());
                        ui.add(egui::TextEdit::singleline(&mut *self.action_vnc_password)
                            .password(true).hint_text("New VNC password…").desired_width(f32::INFINITY));
                        ui.add(egui::TextEdit::singleline(&mut *self.action_vnc_password_confirm)
                            .password(true).hint_text("Confirm VNC password…").desired_width(f32::INFINITY));
                        if !self.action_vnc_password.is_empty()
                            && !super::setup::plan::valid_vnc_password(&self.action_vnc_password)
                        {
                            ui.colored_label(palette.danger, "Use 6–8 printable ASCII characters.");
                        } else if !self.action_vnc_password_confirm.is_empty()
                            && self.action_vnc_password != self.action_vnc_password_confirm
                        {
                            ui.colored_label(palette.danger, "The passwords do not match.");
                        }
                    }

                    if self.action_status.starts_with("Sudo password was rejected") {
                        ui.add_space(2.0);
                        ui.colored_label(palette.danger, &self.action_status);
                    }

                    if offer_rdp_stop_choices {
                        let can_stop = action.sudo_available
                            && (!action.needs_password || !self.action_password.is_empty());
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            let listener_only = ui.add_enabled(
                                can_stop && commands.first().is_some_and(Result::is_ok),
                                compact_tonal_button("Stop RDP only", tier_fill(palette, 3), palette.text_primary),
                            );
                            if listener_only.clicked() {
                                stop_rdp_only = true;
                                approve = true;
                            }
                            let all = ui.add_enabled(
                                can_stop && commands.iter().all(Result::is_ok),
                                compact_tonal_button("Stop RDP + desktop sessions", palette.danger_subtle, palette.danger),
                            );
                            if all.clicked() {
                                approve = true;
                            }
                            if kit::secondary_button(ui, "Cancel", palette).clicked() {
                                cancel = true;
                            }
                        });
                        return;
                    }

                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 28.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            let cancel_btn = ui.add(compact_tonal_button("Cancel", palette.bg_button, palette.text_primary));
                            if cancel_btn.clicked() {
                                cancel = true;
                            }
                            let can_run = action.sudo_available
                                && commands.iter().all(Result::is_ok)
                                && (!matches!(action.intent, Intent::RemoveDesktop | Intent::RemoveDesktopData) || remove_desktop_confirmed)
                                && (!action.needs_password || !self.action_password.is_empty())
                                && (action.intent != Intent::SetVncPassword
                                    || (super::setup::plan::valid_vnc_password(&self.action_vnc_password)
                                        && self.action_vnc_password == self.action_vnc_password_confirm));
                            if reset_plan.is_some() {
                                review_reset = ui.add(compact_tonal_button(
                                    "Uninstall & Delete Data",
                                    palette.danger_subtle,
                                    palette.danger,
                                )).on_hover_text("Review the package removal and cleanup commands before confirming.").clicked();
                            }
                            let run_fill = if destructive { palette.danger } else { palette.accent };
                            let run_text = if destructive { Color32::WHITE } else { palette.accent_text };
                            let run_btn = ui.add_enabled(
                                can_run,
                                compact_tonal_button(
                                    match action.intent {
                                        Intent::RemoveDesktop | Intent::RemoveDesktopData
                                            if action.plan.steps.iter().any(|step| step.id == "sign-out-xfce") =>
                                        {
                                            "Sign out and uninstall"
                                        }
                                        Intent::Uninstall | Intent::RemoveDesktop if reset_plan.is_some() => "Uninstall",
                                        Intent::Uninstall | Intent::RemoveDesktop => "Confirm uninstall",
                                        Intent::RemoveDesktopData if xfce_settings_only => "Confirm settings deletion",
                                        Intent::UninstallReset | Intent::RemoveDesktopData => "Confirm uninstall & delete data",
                                        Intent::RemoveUnusedAptDependencies => "Remove selected packages",
                                        _ if destructive => "Run destructive action",
                                        _ => "▶  Run",
                                    },
                                    run_fill,
                                    run_text,
                                ),
                            );
                            focus_lock(&ctx, &run_btn, id.with("run_focus"), focus_once && can_run && !destructive && !action.needs_password);
                            if run_btn.clicked() {
                                approve = true;
                            }
                        },
                    );
                });
            });
        if cancel_after_step || cancel {
            confirmation = Some(cancel_after_step);
            cancel = false;
            cancel_after_step = false;
        }
        if let Some(after_step) = confirmation {
            let title = if after_step { "Cancel after this step?" } else { "Close the action window?" };
            dialog_window(title, confirmation_id, palette, screen)
                .default_width(310.0)
                .min_width(240.0)
                .max_width(330.0)
                .frame(card_frame(palette, 1, 12.0))
                .show(&ctx, |ui| {
                    apply_dialog_style(ui, palette);
                    ui.strong(title);
                    ui.label(if after_step {
                        "The current command will finish. Any remaining steps will be skipped."
                    } else {
                        "This closes the review and discards the output shown in this window."
                    });
                    ui.horizontal_wrapped(|ui| {
                        if kit::secondary_button(ui, "Keep open", palette).clicked() {
                            confirmation = None;
                        }
                        let label = if after_step { "Confirm cancellation" } else { "Close window" };
                        if kit::destructive_button(ui, label, palette).clicked() {
                            confirmation = None;
                            cancel_after_step = after_step && running;
                            cancel = !running;
                        }
                    });
                });
        }
        ctx.data_mut(|data| match confirmation {
            Some(after_step) => data.insert_temp(confirmation_id, after_step),
            None => data.remove::<bool>(confirmation_id),
        });

        if let Some(current) = self
            .action_review
            .as_mut()
            .filter(|current| current.key == key)
        {
            current.review_copied = review_copied;
            current.remove_desktop_confirmed = remove_desktop_confirmed;
            if let Some(plan) = review_dependencies {
                current.intent = Intent::RemoveUnusedAptDependencies;
                current.plan = plan;
                current.review_copied = None;
                current.focus_requested = false;
                self.action_result = None;
                self.action_progress = None;
                self.unused_apt_packages.clear();
                ctx.request_repaint();
            }
            if review_xfce_sign_out {
                current.plan = super::setup::plan::with_xfce_sign_out(current.plan.clone());
                current.remove_desktop_confirmed = false;
                self.action_result = None;
                self.action_progress = None;
                ctx.request_repaint();
            }
            if review_reset {
                if let Some(plan) = reset_plan {
                    current.intent = reset_intent;
                    current.remove_desktop_confirmed = false;
                    current.plan = plan;
                    current.focus_requested = false;
                    ctx.request_repaint();
                }
            }
            if focus_once {
                current.focus_requested = true;
            }
        }
        if cancel_after_step {
            if let Some(cancel) = &self.action_cancel {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                self.action_status =
                    "Cancellation requested; the current step will finish first.".into();
            }
        }
        if cancel {
            self.action_password.clear();
            self.action_vnc_password.clear();
            self.action_vnc_password_confirm.clear();
            self.action_review = None;
            self.action_result = None;
            self.desktop_sign_in_error = None;
            self.action_history_warning = None;
            self.action_status.clear();
            self.action_progress = None;
            self.unused_apt_packages.clear();
            self.action_logs.clear();
        }
        if approve {
            if let Some(action) = self.action_review.as_ref() {
                let mut host = action.host.clone();
                host.strict_host_key = true;
                let plan = reviewed_stop_scope(action.plan.clone(), stop_rdp_only);
                let protocol = action.protocol;
                let intent = action.intent;
                let distro = action.distro.clone();
                let os_id = action.os_id.clone();
                let os_version = action.os_version.clone();
                let prior_unit_active = action.prior_unit_active;
                let prior_unit_enabled = action.prior_unit_enabled;
                let password = if action.needs_password {
                    Some(std::mem::take(&mut self.action_password))
                } else {
                    None
                };
                let vnc_password = (intent == Intent::SetVncPassword)
                    .then(|| std::mem::take(&mut self.action_vnc_password));
                self.action_vnc_password_confirm.clear();
                let (sender, receiver) = std::sync::mpsc::channel();
                self.action_pending = Some(receiver);
                self.action_status.clear();
                self.action_progress = None;
                self.unused_apt_packages.clear();
                if intent == Intent::RemoveUnusedAptDependencies {
                    append_setup_output(&mut self.action_logs, "\nRemoving selected unused APT packages\n");
                } else if plan.steps.iter().any(|step| step.id == "sign-out-xfce") {
                    append_setup_output(&mut self.action_logs, "\nRetrying with reviewed XFCE sign-out\n");
                } else {
                    self.action_logs.clear();
                }
                self.action_result = None;
                self.desktop_sign_in_error = None;
                self.action_history_warning = None;
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                self.action_cancel = Some(cancel.clone());
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    let mut completed_steps = Vec::new();
                    let mut completed_step_titles = Vec::new();
                    let verify_xrdp_start = protocol == DesktopProtocol::Rdp
                        && os_id.as_deref() != Some("windows")
                        && (matches!(intent, Intent::Start | Intent::Restart | Intent::RestrictXrdp)
                            || plan.steps.iter().any(|step| step.id == "restore-start"));
                    let verify_vnc_start = protocol == DesktopProtocol::Vnc
                        && matches!(intent, Intent::Start | Intent::Restart);
                    let verify_service_stop = intent == Intent::Stop;
                    let restore_exposure = intent == Intent::RestoreState
                        && plan.steps.iter().any(|step| matches!(step.id, "restore-start" | "restore-enable"));
                    let mut ownership_before = None;
                    let preflight = if verify_xrdp_start || verify_vnc_start || verify_service_stop || restore_exposure || intent.changes_packages() || matches!(intent, Intent::ConfigureSession | Intent::RemoveSession | Intent::SetVncPassword | Intent::DisableWindowsRdp | Intent::EnableBuilderRepository | Intent::GrantXrdpKeyAccess) {
                        super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                            .map_err(|error| format!("Could not refresh service state before running the approved plan: {error}"))
                            .and_then(|report| {
                                if report.os_id != os_id || report.os_version != os_version {
                                    return Err("The host OS release changed. Scan again and review a new plan.".into());
                                }
                                if matches!(intent, Intent::InstallAndStart | Intent::InstallDesktop | Intent::InstallAudio) {
                                    ownership_before = Some(report.clone());
                                }
                                if restore_exposure {
                                    if report.init_system == Some(super::setup::model::InitSystem::Systemd)
                                        && report.rdp.unit_present == Some(true)
                                        && report.rdp.configured_loopback == Some(true)
                                        && report.rdp.unit_active == prior_unit_active
                                        && report.rdp.unit_enabled == prior_unit_enabled
                                    {
                                        return Ok(());
                                    }
                                    return Err("XRDP service state or loopback configuration changed. Scan again and review the restore.".into());
                                }
                                if intent == Intent::RemoveUnusedAptDependencies {
                                    if report.package_manager.as_deref() == Some("apt")
                                        && report.package_scan_complete == Some(true)
                                    {
                                        return Ok(());
                                    }
                                    return Err("A complete APT package inventory is required before removing dependencies.".into());
                                }
                                let current_plan = setup_action_plan(&host, &report, protocol, intent)
                                    .map(|current| reviewed_stop_scope(current, stop_rdp_only))
                                    .and_then(|current| {
                                        if plan.steps.iter().any(|step| step.id == "sign-out-xfce") {
                                            if report.init_system != Some(super::setup::model::InitSystem::Systemd) {
                                                return Err("Automatic XFCE sign-out requires systemd-logind.".into());
                                            }
                                            Ok(super::setup::plan::with_xfce_sign_out(current))
                                        } else {
                                            Ok(current)
                                        }
                                    });
                                match current_plan {
                                    Ok(current) if current == plan => Ok(()),
                                    Ok(_) => Err("The service plan changed. Review it again after the scan.".into()),
                                    Err(reason) => Err(format!("Service action conditions changed: {reason}")),
                                }
                            })
                    } else {
                        Ok(())
                    };
                    let result = preflight.and_then(|()| {
                        super::setup::exec::run_approved_plan(
                            &host,
                            &plan,
                            password,
                            vnc_password,
                            &cancel,
                            |event| {
                                if let super::setup::exec::ActionEvent::StepFinished { index, .. } =
                                    &event
                                {
                                    if let Some(step) = plan.steps.get(index.saturating_sub(1)) {
                                        completed_steps.push(step.id.to_owned());
                                        completed_step_titles.push(step.title.to_owned());
                                    }
                                }
                                let _ = sender.send(event);
                                ctx.request_repaint();
                            },
                        )
                    });
                    let mut verified_loopback_port = None;
                    let result = result.and_then(|completed| {
                        if verify_service_stop {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify service stop: {error}"))?;
                            if let Some(reason) = service_stop_verification_failure(report.service(protocol)) {
                                return Err(format!("Stop could not be verified: {reason}."));
                            }
                            if plan.steps.iter().any(|step| step.id == "stop-sesman")
                                && report.xrdp_sesman_unit_active != Some(false)
                            {
                                return Err("Stop could not be verified: the XRDP session manager is not confirmed stopped.".into());
                            }
                        } else if matches!(intent, Intent::Uninstall | Intent::UninstallReset) {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify package removal: {error}"))?;
                            if let Some(reason) = removal_verification_failure(&report, protocol) {
                                return Err(format!("Removal could not be verified: {reason}"));
                            }
                            if plan.steps.iter().any(|step| step.id == "remove-session") {
                                if let Some(reason) = session_removal_verification_failure(&report, protocol) {
                                    return Err(format!("Server removal was verified, but session cleanup could not be confirmed: {reason}."));
                                }
                            }
                            let ownership_scope = if protocol == DesktopProtocol::Rdp { "rdp" } else { "vnc" };
                            let ownership_update = super::setup::ownership::forget_absent(&host, &report)
                                .and_then(|_| super::setup::ownership::forget_component(&host, &report, ownership_scope));
                            if let Err(error) = ownership_update {
                                let _ = sender.send(super::setup::exec::ActionEvent::HistoryWarning(
                                    format!("Package removal was verified, but local ownership records could not be updated: {error}."),
                                ));
                                ctx.request_repaint();
                            }
                        } else if intent == Intent::GrantXrdpKeyAccess {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify XRDP key access: {error}"))?;
                            if report.xrdp_ssl_cert_member != Some(true) {
                                return Err("The scan did not confirm XRDP membership in ssl-cert for the packaged key.".into());
                            }
                        } else if intent == Intent::InstallEpelRelease {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify EPEL installation: {error}"))?;
                            let requires_next = plan.steps.iter().any(|step| step.command.ends_with(" epel-next-release"));
                            let enabled = |repo| report.enabled_extra_repositories.as_deref()
                                .is_some_and(|repos| repos.split(", ").any(|id| id == repo));
                            let expected_repo = plan.steps.iter().find(|step| step.id == "enable-epel")
                                .and_then(|step| step.command.split_whitespace().last())
                                .unwrap_or("epel");
                            if report.epel_release_installed != Some(true) || !enabled(expected_repo)
                                || (requires_next && (report.epel_next_release_installed != Some(true) || !enabled("epel-next")))
                            {
                                return Err("The scan did not confirm the requested release packages and enabled repositories.".into());
                            }
                        } else if intent == Intent::EnableBuilderRepository {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify repository enablement: {error}"))?;
                            let expected = plan.steps.first().and_then(|step| step.command.split_whitespace().last());
                            if !expected.is_some_and(|repo| report.enabled_extra_repositories.as_deref()
                                .is_some_and(|repos| repos.split(", ").any(|id| id == repo)))
                            {
                                return Err("The scan did not confirm that the selected repository is enabled.".into());
                            }
                        } else if intent == Intent::DisableWindowsRdp {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify Windows RDP disable: {error}"))?;
                            if let Some(reason) = windows_rdp_disable_verification_failure(&report) {
                                return Err(reason.into());
                            }
                        } else if intent == Intent::RemoveAudio {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify xrdp audio removal: {error}"))?;
                            let expected = plan.steps.iter().find(|step| step.id == "uninstall")
                                .and_then(|step| step.command.split_whitespace().last());
                            if !expected.is_some_and(|package| report.xrdp_audio_removed.iter().any(|removed| removed == package)) {
                                return Err("The scan could not confirm removal of the selected audio package.".into());
                            }
                            let ownership_update = super::setup::ownership::forget_absent(&host, &report)
                                .and_then(|_| super::setup::ownership::forget_component(&host, &report, "audio"));
                            if let Err(error) = ownership_update {
                                let _ = sender.send(super::setup::exec::ActionEvent::HistoryWarning(
                                    format!("Audio package removal was verified, but local ownership records could not be updated: {error}."),
                                ));
                                ctx.request_repaint();
                            }
                        } else if matches!(intent, Intent::RemoveDesktop | Intent::RemoveDesktopData) {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify XFCE package removal: {error}"))?;
                            let expected = plan.steps.iter().find(|step| step.id == "uninstall")
                                .map(|step| step.command.split_ascii_whitespace().filter(|token| {
                                    super::setup::model::XFCE_REMOVAL_PACKAGES.contains(token)
                                }).collect::<Vec<_>>()).unwrap_or_default();
                            if report.package_scan_complete != Some(true)
                                || report.installed_packages.iter().any(|installed| expected.contains(&installed.name.as_str()))
                            {
                                return Err("The scan could not confirm removal of all selected XFCE packages.".into());
                            }
                            if report.has_xfce_session() {
                                return Err("The selected packages were removed, but an XFCE session entry remains. Review the remaining desktop components manually.".into());
                            }
                            match report.xfce_core_executables.as_deref() {
                                Some("") => {}
                                Some(remaining) => return Err(format!("The selected XFCE packages were removed, but core executables remain: {remaining}.")),
                                None => return Err("The scan could not verify whether core XFCE executables remain.".into()),
                            }
                            let _ = sender.send(super::setup::exec::ActionEvent::Output(
                                "\nVerified: the selected XFCE packages, X11 session entry and core executables are absent.\n".into(),
                            ));
                            if intent == Intent::RemoveDesktopData && report.xfce_settings_present != Some(false) {
                                if expected.is_empty() {
                                    return Err("The scan could not confirm deletion of the SSH user’s XFCE settings.".into());
                                }
                                let _ = sender.send(super::setup::exec::ActionEvent::HistoryWarning(
                                    "XFCE was uninstalled. Optional settings cleanup could not be confirmed. Review the output or retry Delete XFCE settings.".into(),
                                ));
                            }
                            let ownership_update = super::setup::ownership::forget_absent(&host, &report)
                                .and_then(|_| super::setup::ownership::forget_component(&host, &report, "desktop"));
                            if let Err(error) = ownership_update {
                                let _ = sender.send(super::setup::exec::ActionEvent::HistoryWarning(
                                    format!("XFCE package removal was verified, but local ownership records could not be updated: {error}."),
                                ));
                                ctx.request_repaint();
                            }
                        } else if intent == Intent::InstallVncClipboard {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify xclip installation: {error}"))?;
                            if !report.installed_packages.iter().any(|package| package.name == "xclip") {
                                return Err("The scan could not confirm that xclip was installed.".into());
                            }
                        } else if intent == Intent::InstallAudio {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify xrdp audio installation: {error}"))?;
                            let expected = plan.steps.iter().find(|step| step.id == "install")
                                .and_then(|step| step.command.split_whitespace().last());
                            if expected.is_none() || report.xrdp_audio_package.as_deref() != expected
                                || report.xrdp_audio_files_present != Some(true)
                            {
                                return Err("The scan could not confirm the selected audio package, playback module, and startup entry.".into());
                            }
                        } else if intent == Intent::InstallDesktop {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify XFCE installation: {error}"))?;
                            if !report.has_xfce_session() {
                                return Err("The package command finished, but the scan did not find an XFCE X11 session entry.".into());
                            }
                        } else if intent == Intent::RemoveSession {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify session-file removal: {error}"))?;
                            if let Some(reason) =
                                session_removal_verification_failure(&report, protocol)
                            {
                                return Err(format!(
                                    "Session-file removal could not be verified: {reason}"
                                ));
                            }
                        } else if intent == Intent::ConfigureSession {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify the desktop startup file: {error}"))?;
                            let present = match protocol {
                                DesktopProtocol::Rdp => report.rdp_session_file,
                                DesktopProtocol::Vnc => Some(plan.steps.iter().any(|step| match step.command.as_ref() {
                                    "setup-vnc-xstartup xdg" => report.vnc_xstartup_xdg,
                                    "setup-vnc-xstartup legacy" => report.vnc_xstartup_legacy,
                                    "setup-vnc-xstartup fedora"
                                    | "setup-vnc-xstartup rpm-legacy"
                                    | "setup-vnc-xstartup rpm-xdg" => report.vnc_managed_session_config,
                                    _ => false,
                                })),
                            };
                            if present != Some(true) {
                                return Err("The scan could not confirm the desktop startup file.".into());
                            }
                            if plan.steps.iter().any(|step| step.id == "vnc-display-one-mapping")
                                && report.vnc_display_one_mapping != Some(super::setup::model::VncDisplayMapping::SshUser)
                            {
                                return Err("The scan could not confirm TigerVNC display :1 is mapped to the SSH user.".into());
                            }
                        } else if intent == Intent::SetVncPassword {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify the TigerVNC password file: {error}"))?;
                            if report.vnc_password_file_status != Some(super::setup::model::VncPasswordFileStatus::Ready) {
                                return Err("The scan could not confirm a safe TigerVNC password file for this user.".into());
                            }
                        } else if intent == Intent::InstallAndStart || verify_xrdp_start || verify_vnc_start {
                            let report = super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify the server after the action: {error}"))?;
                            if report.service(protocol).installed != Some(true) {
                                return Err("The action completed, but the scan could not confirm the server is installed.".into());
                            }
                            if verify_vnc_start
                                && report.vnc_display_one_unit_active != Some(true)
                            {
                                return Err("TigerVNC start or restart finished, but the display :1 unit is not confirmed active.".into());
                            }
                            if verify_vnc_start
                                && (report.vnc_display_one_mapping != Some(super::setup::model::VncDisplayMapping::SshUser)
                                    || report.vnc_localhost_config != Some(super::setup::model::VncLocalhostConfig::Confirmed))
                            {
                                return Err("The fresh scan no longer confirms the :1 mapping and localhost configuration.".into());
                            }
                            if intent == Intent::InstallAndStart && protocol == DesktopProtocol::Rdp
                                && super::setup::manual::rpm_rdp_packages(&report).is_some()
                                && !report.rpm_rdp_companions
                            {
                                return Err("The scan could not confirm the Xorg backend and XRDP SELinux policy packages.".into());
                            }
                            if plan.steps.iter().any(|step| step.id == "sesman")
                                && report.xrdp_sesman_unit_active != Some(true)
                            {
                                return Err("The scan could not confirm that xrdp-sesman is running.".into());
                            }
                            let existing_network_listener = matches!(intent, Intent::Start | Intent::Restart)
                                && plan.warnings.iter().any(|warning| warning == super::setup::plan::XRDP_NETWORK_START_WARNING)
                                && report.rdp.listener_scan_complete
                                && report.rdp.unit_active == Some(true)
                                && report.rdp.listeners.iter().any(|listener| listener.port == 3389);
                            if protocol == DesktopProtocol::Rdp
                                && (!report.rdp.listener_scan_complete
                                    || ((verify_xrdp_start || plan.steps.iter().any(|step| step.id == "start")
                                        || report.rdp.unit_active == Some(true)
                                        || !report.rdp.listeners.is_empty())
                                        && !report.rdp.has_configured_loopback_listener()
                                        && !existing_network_listener))
                            {
                                return Err("The XRDP action ran, but the scan could not verify its listener state. Review the service and its bind address before connecting.".into());
                            }
                            if verify_vnc_start && setup_vnc_display_one_loopback_port(&report.vnc).is_none() {
                                return Err("TigerVNC is not confirmed listening on a localhost-only VNC port. Review its service and binding before connecting.".into());
                            }
                            let loopback_port = match protocol {
                                DesktopProtocol::Rdp if report.rdp.has_configured_loopback_listener() => report.rdp.configured_port,
                                DesktopProtocol::Vnc if verify_vnc_start => setup_vnc_display_one_loopback_port(&report.vnc),
                                _ => None,
                            };
                            if let Some(port) = loopback_port {
                                let request = setup_tunnel_probe(&host, protocol, port);
                                let message = run_with_target(&request, None, Duration::from_secs(5))
                                    .map_err(|error| format!("{} is listening locally, but its SSH tunnel handshake failed: {error}", protocol.label()))?;
                                verified_loopback_port = Some(request.port);
                                let _ = sender.send(super::setup::exec::ActionEvent::Output(message));
                                ctx.request_repaint();
                            }
                        }
                        Ok(completed)
                    });
                    if matches!(intent, Intent::InstallAndStart | Intent::InstallDesktop | Intent::InstallAudio)
                        && completed_steps.iter().any(|step| step == "install")
                    {
                        let mut requested = plan.steps.iter()
                            .filter(|step| step.id == "install")
                            .flat_map(|step| super::setup::ownership::requested_packages(&step.command))
                            .collect::<Vec<_>>();
                        if intent == Intent::InstallDesktop {
                            requested.extend(super::setup::model::XFCE_REMOVAL_PACKAGES.iter().copied().map(str::to_owned));
                        }
                        let component = match intent {
                            Intent::InstallAndStart if protocol == DesktopProtocol::Rdp => "rdp",
                            Intent::InstallAndStart => "vnc",
                            Intent::InstallDesktop => "desktop",
                            Intent::InstallAudio => "audio",
                            _ => "unknown",
                        };
                        let ownership_result = ownership_before.as_ref()
                            .ok_or_else(|| "The pre-install package scan was unavailable.".to_string())
                            .and_then(|before| super::setup::detect::scan(&host, super::setup::detect::SERVICE_SCAN_TIMEOUT)
                                .map_err(|error| format!("Could not verify package ownership after install: {error}"))
                                .and_then(|after| super::setup::ownership::record_install(&host, before, &after, &requested, component)));
                        match ownership_result {
                            Ok(0) => {
                                let _ = sender.send(super::setup::exec::ActionEvent::HistoryWarning(
                                    "Install completed, but no newly installed component packages were found in the inventory. Server Launcher did not record package ownership, so automatic uninstall may be unavailable; review the distro's package transaction before removing anything.".into(),
                                ));
                            },
                            Ok(count) => {
                                let _ = sender.send(super::setup::exec::ActionEvent::Output(
                                    format!("Recorded ownership for {count} newly installed remote desktop package(s).")));
                            },
                            Err(error) => {
                                let _ = sender.send(super::setup::exec::ActionEvent::HistoryWarning(
                                    format!("Install completed, but package ownership was not recorded: {error}. Review packages manually before uninstalling.")));
                            }
                        }
                        ctx.request_repaint();
                    }
                    if !completed_steps.is_empty() {
                        let action_completed =
                            result.is_ok()
                                || (!verify_xrdp_start && !verify_vnc_start && !verify_service_stop && !matches!(intent, Intent::InstallAndStart | Intent::Uninstall | Intent::UninstallReset | Intent::ConfigureSession | Intent::RemoveSession | Intent::SetVncPassword | Intent::InstallDesktop | Intent::RemoveDesktop | Intent::RemoveDesktopData | Intent::InstallVncClipboard | Intent::InstallAudio | Intent::RemoveAudio | Intent::DisableWindowsRdp | Intent::EnableBuilderRepository | Intent::InstallEpelRelease | Intent::GrantXrdpKeyAccess)
                                    && completed_steps.len() == plan.steps.len());
                        if let Err(warning) = super::setup::history::record_action(
                            &host,
                            protocol.label(),
                            plan.summary,
                            distro.as_deref(),
                            prior_unit_active,
                            prior_unit_enabled,
                            completed_steps,
                            action_completed,
                            match (result.is_ok(), intent) {
                                (true, Intent::InstallAndStart) => Some(true),
                                (true, Intent::Uninstall | Intent::UninstallReset) => Some(false),
                                _ => None,
                            },
                        ) {
                            let _ = sender
                                .send(super::setup::exec::ActionEvent::HistoryWarning(warning));
                        }
                    }
                    if result.is_ok() && matches!(intent, Intent::Uninstall | Intent::UninstallReset)
                        && plan.steps.iter().any(|step| {
                            step.id == "uninstall" && step.command.split_ascii_whitespace().any(|word| word == "apt-get")
                        })
                    {
                        let _ = sender.send(super::setup::exec::ActionEvent::Output(
                            "\nChecking for unused APT packages…\n".into(),
                        ));
                        ctx.request_repaint();
                        let event = match super::setup::exec::unused_apt_packages(&host) {
                            Ok(packages) => super::setup::exec::ActionEvent::UnusedAptPackages(packages),
                            Err(error) => super::setup::exec::ActionEvent::Output(format!("{error}\n")),
                        };
                        let _ = sender.send(event);
                    }
                    let _ = sender.send(super::setup::exec::ActionEvent::Finished {
                        result,
                        completed_step_titles,
                        total_steps: plan.steps.len(),
                        verified_loopback_port,
                    });
                    ctx.request_repaint();
                });
            }
        }
    }

    pub(crate) fn indicator(
        &self,
        host: &crate::config::SshRemoteHost,
        protocol: DesktopProtocol,
    ) -> Option<&'static str> {
        let key = detection_key(host);
        let (_, result, _) = self.last.as_ref().filter(|(tested, _, scanned)| {
            tested == &key && scanned.elapsed() < Duration::from_secs(60)
        })?;
        let Ok(report) = result.as_ref() else { return Some("!") };
        if report.scan_issue.is_some() {
            return Some("◐");
        }
        if let Some(handshake) = report.handshake(protocol) {
            return Some(match (handshake, report.service(protocol).state()) {
                (
                    Ok(_),
                    super::setup::model::ServiceState::RunningSystemd
                    | super::setup::model::ServiceState::RunningManual,
                ) => "●",
                _ => "◐",
            });
        }
        Some(match report.service(protocol).state() {
            super::setup::model::ServiceState::NotInstalled => "○",
            super::setup::model::ServiceState::InstalledStopped
            | super::setup::model::ServiceState::RunningSystemd
            | super::setup::model::ServiceState::RunningManual => "◐",
            super::setup::model::ServiceState::Failed => "!",
            super::setup::model::ServiceState::Unknown => "?",
        })
    }

    pub(crate) fn suggested_port(
        &self,
        host: &crate::config::SshRemoteHost,
        protocol: DesktopProtocol,
        configured_port: u16,
    ) -> Option<u16> {
        let key = detection_key(host);
        let (_, result, _) = self.last.as_ref().filter(|(tested, _, scanned)| {
            tested == &key && scanned.elapsed() < Duration::from_secs(60)
        })?;
        let report = result.as_ref().ok().filter(|report| report.scan_issue.is_none())?;
        find_port_suggestion(
            report.service(protocol),
            protocol,
            configured_port,
        )
    }

    pub(crate) fn retain_scan_after_port_edit(
        &mut self,
        old: &crate::config::SshRemoteHost,
        updated: &crate::config::SshRemoteHost,
        protocol: DesktopProtocol,
    ) {
        if let Some((key, Ok(report), _)) = &mut self.last {
            if *key == detection_key(old) {
                *key = detection_key(updated);
                match protocol {
                    DesktopProtocol::Rdp => report.rdp_handshake = None,
                    DesktopProtocol::Vnc => report.vnc_handshake = None,
                }
            }
        }
    }

    pub(crate) fn take_started_xrdp(
        &mut self,
        host: &crate::config::SshRemoteHost,
    ) -> Option<(u16, bool)> {
        self.started_xrdp.take().and_then(|(key, port, loopback)| {
            (key == detection_key(host)).then_some((port, loopback))
        })
    }

    pub(crate) fn report_desktop_sign_in_error(&mut self, message: Option<String>) {
        self.desktop_sign_in_error = message;
    }

    pub(crate) fn desktop_sign_in_error(&self) -> Option<&str> {
        if self.scan_window_open || self.action_review.is_some() {
            None
        } else {
            self.desktop_sign_in_error.as_deref()
        }
    }

    pub(crate) fn take_action_port_update(
        &mut self,
        host: &crate::config::SshRemoteHost,
        protocol: DesktopProtocol,
    ) -> Option<(u16, bool)> {
        let (action_host_id, key, action_protocol, started, verified_loopback_port) = self.action_port_update.as_ref()?;
        if action_host_id != &host.id || *action_protocol != protocol {
            return None;
        }
        if key != &detection_key(host) {
            self.action_port_update = None;
            return None;
        }
        if self.pending.is_some() && verified_loopback_port.is_none() {
            return None;
        }
        let auto_assign_allowed = match protocol {
            DesktopProtocol::Rdp => host.rdp.as_ref().map_or(true, |profile| {
                (profile.port_auto || profile.port_manual == Some(false))
                    && (verified_loopback_port.is_none() || profile.gateway.trim().is_empty())
            }),
            DesktopProtocol::Vnc => host.vnc.as_ref().map_or(true, |profile| {
                profile.port_auto || profile.port_manual == Some(false)
            }),
        };
        let report = self
            .last
            .as_ref()
            .filter(|(tested, _, scanned)| tested == key && scanned >= started)
            .and_then(|(_, result, _)| result.as_ref().ok())
            .filter(|report| report.scan_issue.is_none());
        let verified = *verified_loopback_port;
        let port = verified.map(|port| (port, true)).or_else(|| report.and_then(|report| {
            let configured = match protocol {
                DesktopProtocol::Rdp => host.rdp.as_ref().map_or(3389, |profile| profile.port),
                DesktopProtocol::Vnc => host.vnc.as_ref().map_or(DEFAULT_VNC_PORT, |profile| profile.port),
            };
            find_port_suggestion(report.service(protocol), protocol, configured).map(|port| (port, false))
        }));
        self.action_port_update = None;
        if auto_assign_allowed {
            port
        } else {
            None
        }
    }

    pub(crate) fn vnc_displays(
        &self,
        host: &crate::config::SshRemoteHost,
    ) -> Vec<super::setup::model::VncDisplay> {
        let key = detection_key(host);
        self.last
            .as_ref()
            .filter(|(tested, _, scanned)| {
                tested == &key && scanned.elapsed() < Duration::from_secs(60)
            })
            .and_then(|(_, result, _)| result.as_ref().ok())
            .filter(|report| report.scan_issue.is_none())
            .map_or_else(Vec::new, |report| report.vnc.displays.clone())
    }

    fn start(
        &mut self,
        host: crate::config::SshRemoteHost,
        key: String,
        timeout: Duration,
        ctx: egui::Context,
    ) {
        self.start_scan(host, key, timeout, ctx, None);
    }

    fn start_scan(
        &mut self,
        host: crate::config::SshRemoteHost,
        key: String,
        timeout: Duration,
        ctx: egui::Context,
        test_protocol: Option<DesktopProtocol>,
    ) {
        let (sender, receiver) = std::sync::mpsc::channel();
        self.vnc_auth_result = None;
        self.pending = Some((key, receiver));
        std::thread::spawn(move || {
            let _ = sender.send(detect_servers(&host, timeout, test_protocol));
            ctx.request_repaint();
        });
    }
}

fn action_error_hint(error: &str) -> Option<&'static str> {
    let message = error
        .chars()
        .take(8192)
        .collect::<String>()
        .to_ascii_lowercase();
    if message.contains("could not get lock")
        || message.contains("unable to acquire")
        || message.contains("lock-frontend")
    {
        Some("The package manager is busy. Let the current update finish, then retry.")
    } else if message.contains("unable to locate package")
        || message.contains("has no installation candidate")
    {
        Some("The package is unavailable from the configured repositories. Check the distribution and repository setup.")
    } else if message.contains("not in the sudoers")
        || message.contains("not allowed to execute")
        || message.contains("sudo is not available")
    {
        Some("This SSH account does not have permission to run the approved administrator command.")
    } else if message.contains("no space left on device") {
        Some("The remote system is out of disk space. Free space before retrying.")
    } else if message.contains("address already in use")
        || message.contains("port is already allocated")
    {
        Some("The requested port is already in use. Rescan the host and choose an available port.")
    } else if message.contains("selinux")
        && (message.contains("denied") || message.contains("avc:"))
    {
        Some("SELinux blocked the service operation. Review the audit log and use the distribution's documented policy; do not disable SELinux.")
    } else if message.contains("no desktop environment")
        || message.contains("unable to start the session")
        || message.contains("failed to start the desktop")
    {
        Some("The remote desktop service needs an installed desktop session. Check the manual instructions before adding one.")
    } else if message.contains("temporary failure resolving")
        || message.contains("could not resolve")
        || message.contains("network is unreachable")
        || message.contains("failed to fetch")
    {
        Some("The remote system could not reach its package source. Check its network and repository configuration.")
    } else if message.contains("unit ") && message.contains("not found") {
        Some("The expected systemd unit is missing. Rescan the host and use the manual instructions if it remains absent.")
    } else if message.contains("timed out") || message.contains("deadline") {
        Some("The remote command timed out. Check the server and retry when it is responsive.")
    } else {
        None
    }
}

fn show_scan_details(ui: &mut egui::Ui, detail: &str, output: &str, palette: &crate::theme::ThemePalette) {
    ui.collapsing("Scan details", |ui| {
        ui.add(egui::Label::new(detail).wrap());
        let tail = output.char_indices().rev().nth(8191).map_or(0, |(offset, _)| offset);
        let output: String = output[tail..].chars()
            .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
            .collect();
        if ui.button("Copy SSH output").clicked() {
            ui.ctx().copy_text(output.clone());
        }
        egui::Frame::none()
            .fill(palette.bg_input)
            .inner_margin(egui::Margin::same(8.0))
            .show(ui, |ui| {
                egui::ScrollArea::both().max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(output).monospace()).extend());
                });
            });
    });
}

fn scan_error_hint(error: &str) -> Option<&'static str> {
    let message = error
        .chars()
        .take(8192)
        .collect::<String>()
        .to_ascii_lowercase();
    if message.contains("permission denied") || message.contains("authentication failed") {
        Some("SSH authentication failed. Check the username, password, key path, and key permissions.")
    } else if message.contains("could not resolve hostname")
        || message.contains("temporary failure in name resolution")
        || message.contains("name or service not known")
    {
        Some("The SSH host name could not be resolved. Check the host address and DNS settings.")
    } else if message.contains("connection refused") {
        Some("The SSH server refused the connection. Check the SSH port and server status.")
    } else if message.contains("timed out") || message.contains("operation timeout") {
        Some("The SSH connection timed out. Check the server and network; a firewall or security-group rule may be blocking it.")
    } else if message.contains("no route to host") || message.contains("network is unreachable") {
        Some("The SSH host is unreachable from this computer. Check its address and network route.")
    } else {
        None
    }
}

fn probe_error_summary(error: &str) -> &'static str {
    let message = error
        .chars()
        .take(8192)
        .collect::<String>()
        .to_ascii_lowercase();
    if message.contains("connection refused") {
        "No service accepted the connection. Check the remote service and port."
    } else if message.contains("timed out") || message.contains("timeout") {
        "The connection timed out. Check the server and network; a firewall or security-group rule may be blocking it."
    } else if message.contains("dns:") {
        "The host name could not be resolved. Check the remote address and DNS settings."
    } else if message.contains("ssh tunnel:") {
        "The SSH tunnel could not reach the remote desktop service. Check SSH access, the detected listener, and the port."
    } else if message.contains("handshake:")
        && (message.contains("unsupported") || message.contains("security type"))
    {
        "The server offered a protocol or security type this client does not support. Check the server's RDP/VNC security settings."
    } else if message.contains("handshake:") {
        "The port answered, but the protocol handshake failed. Confirm that the selected protocol and port match the server."
    } else {
        "The connection check failed. Expand the details to review the reported reason."
    }
}

fn detection_key(host: &crate::config::SshRemoteHost) -> String {
    use sha2::{Digest, Sha256};

    let password_fingerprint = format!("{:x}", Sha256::digest(host.password.as_bytes()));
    let rdp = host.rdp.as_ref();
    let vnc = host.vnc.as_ref();
    let rdp_security = rdp.map_or_else(
        || "none".into(),
        |profile| format!("{:?}", profile.security),
    );
    format!(
        "{}:{}@{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        host.id,
        host.port,
        host.host,
        host.user,
        host.key_path,
        host.credential_ref.as_deref().unwrap_or_default(),
        host.use_agent,
        host.strict_host_key,
        host.remote_cwd,
        password_fingerprint,
        rdp.is_some_and(|profile| profile.enabled),
        rdp.map_or(0, |profile| profile.port),
        rdp_security,
        rdp.is_some_and(|profile| profile.tunnel_via_ssh),
        rdp.map_or("", |profile| profile.gateway.as_str()),
        vnc.is_some_and(|profile| profile.enabled),
        vnc.map_or(0, |profile| profile.port),
        vnc.is_some_and(|profile| profile.tunnel_via_ssh)
    )
}

fn detect_servers(
    host: &crate::config::SshRemoteHost,
    timeout: Duration,
    test_protocol: Option<DesktopProtocol>,
) -> DetectionResult {
    let scan_timeout = timeout.max(super::setup::detect::SERVICE_SCAN_TIMEOUT);
    let mut report = super::setup::detect::scan_for_display(host, scan_timeout)?;
    if report.scan_issue.is_some() {
        return Ok(report);
    }
    if let Some(profile) = host.rdp.as_ref().filter(|profile| profile.enabled) {
        if let Some(port) = if test_protocol == Some(DesktopProtocol::Rdp) {
            Some(profile.port)
        } else {
            detected_port(&report.rdp, DesktopProtocol::Rdp, profile.port)
        } {
            let mut ssh_host = host.clone();
            ssh_host.password.clear();
            let request = ProbeRequest {
                host: host.host.trim().trim_matches(['[', ']']).to_owned(),
                port,
                protocol: DesktopProtocol::Rdp,
                rdp_security: profile.security,
                ssh_host: Some(ssh_host),
                tunnel_via_ssh: profile.tunnel_via_ssh,
                gateway: (!profile.gateway.trim().is_empty()).then(|| profile.gateway.clone()),
                config_path: None,
            };
            report.rdp_handshake = Some(run_with_target(
                &request,
                tunnel_target(&report.rdp.listeners, port),
                timeout,
            ));
        }
    }
    if let Some(profile) = host.vnc.as_ref().filter(|profile| profile.enabled) {
        if let Some(port) = if test_protocol == Some(DesktopProtocol::Vnc) {
            Some(profile.port)
        } else {
            detected_port(&report.vnc, DesktopProtocol::Vnc, profile.port)
        } {
            let mut ssh_host = host.clone();
            ssh_host.password.clear();
            let request = ProbeRequest {
                host: host.host.trim().trim_matches(['[', ']']).to_owned(),
                port,
                protocol: DesktopProtocol::Vnc,
                rdp_security: RdpSecurity::default(),
                ssh_host: Some(ssh_host),
                tunnel_via_ssh: profile.tunnel_via_ssh,
                gateway: None,
                config_path: None,
            };
            report.vnc_handshake = Some(run_with_target(
                &request,
                tunnel_target(&report.vnc.listeners, port),
                timeout,
            ));
        }
    }
    Ok(report)
}

fn detected_port(
    service: &super::setup::model::ServiceInventory,
    protocol: DesktopProtocol,
    configured_port: u16,
) -> Option<u16> {
    let detected_display = (protocol == DesktopProtocol::Vnc)
        .then(|| {
            service
                .displays
                .iter()
                .find(|display| display.port == configured_port)
                .or_else(|| service.displays.iter().min_by_key(|display| display.port))
                .map(|display| display.port)
        })
        .flatten();
    detected_display.or_else(|| {
        let candidates = || service.listeners.iter().filter(|listener| {
            protocol != DesktopProtocol::Vnc || listener.process.as_deref().is_none_or(|name| {
                matches!(name, "Xtigervnc" | "Xvnc" | "tigervncserver" | "vncserver")
            })
        });
        candidates()
            .find(|listener| listener.port == configured_port)
            .or_else(|| candidates().min_by_key(|listener| listener.port))
            .map(|listener| listener.port)
    })
}

fn tunnel_target(
    listeners: &[super::setup::model::Listener],
    port: u16,
) -> Option<std::net::IpAddr> {
    use std::net::{IpAddr, Ipv4Addr};

    let mut specific = None;
    for listener in listeners.iter().filter(|listener| listener.port == port) {
        let address = listener.address.trim_matches(['[', ']']);
        if address == "*" || address == "localhost" {
            return Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        }
        if let Ok(address) = address.parse::<IpAddr>() {
            if address.is_unspecified() || address.is_loopback() {
                return Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
            }
            specific = Some(address);
        }
    }
    specific
}

pub(crate) fn tunnel_target_for_session(
    host: &crate::config::SshRemoteHost,
    protocol: DesktopProtocol,
    port: u16,
) -> std::net::IpAddr {
    use std::net::{IpAddr, Ipv4Addr};

    super::setup::detect::scan(host, Duration::from_secs(5))
        .ok()
        .and_then(|report| tunnel_target(&report.service(protocol).listeners, port))
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

fn find_port_suggestion(
    service: &super::setup::model::ServiceInventory,
    protocol: DesktopProtocol,
    configured_port: u16,
) -> Option<u16> {
    let detected = detected_port(service, protocol, configured_port)?;
    (detected != configured_port).then_some(detected)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExposureAction {
    None,
    Fix,
    Setup,
    ManualSteps,
}

fn show_service_inventory(
    ui: &mut egui::Ui,
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    configured_port: u16,
    busy: bool,
    auth_result: Option<&Result<String, String>>,
    p: &crate::theme::ThemePalette,
) -> ExposureAction {
    let _ = configured_port;
    let service = report.service(protocol);
    let handshake = report.handshake(protocol);

    card_frame(p, 2, 12.0).inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        show_status_hero(ui, report, protocol, p);
        ui.add_space(5.0);
        egui::Frame::none()
            .fill(tier_fill(p, 3))
            .rounding(Rounding::same(10.0))
            .stroke(Stroke::NONE)
            .inner_margin(egui::Margin::same(8.0))
            .show(ui, |ui| {
                show_check_strip(ui, report, protocol, handshake.or(auth_result), p);
            });
    });

    let mut action = ExposureAction::None;
    if service.exposure() == super::setup::model::Exposure::AllInterfaces {
        action = show_exposure_warning(ui, report, protocol, busy, p);
    }
    if report.os_id.as_deref() != Some("windows") {
        let mut packages = super::setup::registry::status_packages(report, protocol);
        if protocol == DesktopProtocol::Vnc {
            packages.retain(|package| *package != "pulseaudio-utils");
            packages.push("xclip");
        }
        if !packages.is_empty() {
            status_card(ui, p, crate::lucide::LAYERS, "Setup prerequisites", |ui| {
                ui.add_space(3.0);
                let mut prerequisite = |label: &str, status: &str, present: Option<bool>, divider: bool| {
                    if divider {
                        let row = ui.available_rect_before_wrap();
                        let y = row.top() - ui.spacing().item_spacing.y / 2.0;
                        ui.painter().hline(
                            row.x_range(),
                            y,
                            Stroke::new(1.0_f32, p.text_muted.gamma_multiply(0.15)),
                        );
                    }
                    ui.horizontal_top(|ui| {
                        let (mark, color) = match present {
                            Some(true) => (crate::lucide::CHECK, p.success),
                            Some(false) => (crate::lucide::CIRCLE_DOT, p.warning),
                            None => (crate::lucide::INFO, p.text_muted),
                        };
                        ui.label(egui::RichText::new(mark).color(color));
                        let label_width = (ui.available_width() * 0.48).min(200.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(label_width, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(label_width);
                                ui.add(egui::Label::new(label).wrap());
                            },
                        );
                        ui.add(egui::Label::new(status).wrap());
                    });
                };
                let xfce = report.has_xfce_session().then_some(true);
                prerequisite("XFCE desktop", if xfce.is_some() { "Detected" } else { "Session entry not detected" }, xfce, false);
                for package in packages {
                    let installed = report.installed_packages.iter().find(|entry| entry.name == package);
                    let (status, present) = match installed {
                        Some(entry) => (format!("Installed · {}", entry.version), Some(true)),
                        None if report.package_scan_complete == Some(true) => ("Not installed".into(), Some(false)),
                        None => ("Unknown".into(), None),
                    };
                    let label = if package == "xclip" { "xclip · VNC clipboard image sharing" } else { package };
                    prerequisite(label, &status, present, true);
                }
            });
        }
    }

    let mut setup_method = |ui: &mut egui::Ui| {
        status_card(ui, p, crate::lucide::SETTINGS, "Setup method", |ui| {
            ui.horizontal_wrapped(|ui| {
                let automatic = format!("{}  Automatic setup", crate::lucide::ZAP);
                if ui.add(compact_tonal_button(&automatic, p.accent, p.accent_text)).clicked() {
                    action = ExposureAction::Setup;
                }
                let manual = format!("{}  Manual steps", crate::lucide::CLIPBOARD);
                if ui.add(compact_tonal_button(&manual, p.bg_button, p.text_primary)).clicked() {
                    action = ExposureAction::ManualSteps;
                }
            });
            ui.add(
                egui::Label::new(
                    egui::RichText::new("Review the available setup actions and their commands.")
                        .color(p.text_muted),
                )
                .wrap()
                .halign(egui::Align::Min),
            );
        });
    };
    let next_steps = |ui: &mut egui::Ui| {
        status_card(ui, p, crate::lucide::MONITOR, "Next steps", |ui| {
            let mut number = 0;
            let mut step = |text: &str| {
                number += 1;
                ui.horizontal_top(|ui| {
                    egui::Frame::none()
                        .fill(tier_fill(p, 3))
                        .rounding(Rounding::same(999.0))
                        .inner_margin(egui::Margin::symmetric(6.0, 2.0))
                        .show(ui, |ui| { ui.small(number.to_string()); });
                    ui.add(egui::Label::new(text).wrap());
                });
            };
            if service.installed != Some(true) {
                step("Review and install missing packages in Setup.");
            }
            if protocol == DesktopProtocol::Vnc && report.os_id.as_deref() != Some("windows") {
                if report.vnc_session_file != Some(true) {
                    step("Configure the VNC desktop session in Setup.");
                }
                if report.vnc_password_file_status == Some(super::setup::model::VncPasswordFileStatus::Missing) {
                    step("Set a VNC password in Setup.");
                }
            }
            if !matches!(service.state(), super::setup::model::ServiceState::RunningSystemd | super::setup::model::ServiceState::RunningManual) {
                step("Start the service when setup is complete.");
            }
            step("Use Test connection to check the desktop handshake.");
        });
    };
    if handshake.is_some_and(Result::is_ok) {
        setup_method(ui);
    } else if ui.available_width() >= 440.0 {
        ui.columns(2, |columns| {
            setup_method(&mut columns[0]);
            next_steps(&mut columns[1]);
        });
    } else {
        setup_method(ui);
        next_steps(ui);
    }
    action
}

fn status_card(
    ui: &mut egui::Ui,
    palette: &crate::theme::ThemePalette,
    icon: &str,
    title: &str,
    content: impl FnOnce(&mut egui::Ui),
) {
    ui.add_space(6.0);
    card_frame(palette, 2, 12.0)
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(icon).size(15.0).color(palette.text_secondary));
                ui.label(egui::RichText::new(title).size(13.0).strong());
            });
            ui.add_space(4.0);
            content(ui);
        });
}

fn status_divider(palette: &crate::theme::ThemePalette) -> Stroke {
    Stroke::new(1.0_f32, tonal_fill(tier_fill(palette, 2), palette.text_muted, 38.0))
}

fn status_line(
    readiness: super::setup::model::Readiness,
    palette: &crate::theme::ThemePalette,
) -> (&'static str, Color32) {
    use super::setup::model::Readiness::*;
    match readiness {
        Ready => ("Running and ready", palette.success),
        InstalledStopped => ("Installed, not running", palette.warning),
        Failed => ("Service failed", palette.danger),
        RunningSystemd => ("Running · handshake not tested", palette.warning),
        RunningManual => ("Running process · handshake not tested", palette.warning),
        RunningNotReachable => ("Running, not reachable", palette.warning),
        NotReachable => ("Connection check failed", palette.warning),
        HandshakeSucceededUnconfirmed => ("Handshake succeeded", palette.warning),
        NotInstalled => ("Not installed", palette.text_muted),
        LimitedDetection => ("Limited detection", palette.text_muted),
        Unknown => ("Status unknown", palette.text_muted),
    }
}

#[test]
fn readiness_status_colors_follow_every_theme() {
    use super::setup::model::Readiness;
    for theme in crate::theme::ThemeMode::all() {
        let palette = theme.palette();
        assert_eq!(status_line(Readiness::Ready, &palette).1, palette.success);
        assert_eq!(status_line(Readiness::Failed, &palette).1, palette.danger);
        assert_eq!(status_line(Readiness::Unknown, &palette).1, palette.text_muted);
    }
}

fn reviewed_stop_scope(
    mut plan: super::setup::plan::ActionPlan,
    rdp_only: bool,
) -> super::setup::plan::ActionPlan {
    if rdp_only {
        plan.steps.retain(|step| step.id == "stop");
    }
    plan
}

fn is_destructive_intent(intent: Intent) -> bool {
    matches!(
        intent,
        Intent::Stop | Intent::RestrictXrdp | Intent::Uninstall | Intent::UninstallReset | Intent::RemoveUnusedAptDependencies | Intent::RemoveAudio | Intent::RemoveDesktop | Intent::RemoveDesktopData | Intent::DisableWindowsRdp
    )
}

fn service_stop_verification_failure(
    service: &super::setup::model::ServiceInventory,
) -> Option<&'static str> {
    match service.unit_active {
        Some(false) => None,
        Some(true) => Some("the service is still active"),
        None => Some("the service state is unknown"),
    }
}

fn windows_rdp_disable_verification_failure(
    report: &super::setup::model::ServiceInventoryReport,
) -> Option<&'static str> {
    if report.os_id.as_deref() != Some("windows")
        || report.rdp.connection_enabled != Some(false)
        || report.rdp.unit_active != Some(false)
        || report.rdp.unit_enabled != Some(false)
    {
        return Some("The scan did not confirm disabled RDP connections, a stopped service, and disabled TermService startup.");
    }
    None
}

fn removal_verification_failure(
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
) -> Option<String> {
    use super::setup::model::InitSystem;

    let service = report.service(protocol);
    let mut reasons = Vec::new();
    match service.installed {
        Some(false) => {}
        Some(true) => reasons.push("the package is still reported installed".to_owned()),
        None => reasons.push("package installation state is unknown".to_owned()),
    }
    if !service.listener_scan_complete {
        reasons.push("the listener scan did not complete".into());
    }
    for listener in &service.listeners {
        reasons.push(format!(
            "{} still listens on {}:{} (PID: {}, owner: {})",
            listener.process.as_deref().unwrap_or("Unknown process"),
            listener.address,
            listener.port,
            listener.pid.map_or_else(|| "unknown".into(), |pid| pid.to_string()),
            listener.owner.as_deref().unwrap_or("unknown")
        ));
    }
    for display in &service.displays {
        reasons.push(format!(
            "display {} remains on port {} (owner: {})",
            display.display,
            display.port,
            display.user.as_deref().unwrap_or("unknown")
        ));
    }
    if service.manual_process == Some(true) {
        reasons.push("a matching manually started server process remains".into());
    }
    if service.unit_active == Some(true) {
        reasons.push("the service is still active".into());
    }
    if protocol == DesktopProtocol::Rdp && report.init_system == Some(InitSystem::Systemd) {
        if service.unit_active.is_none() {
            reasons.push("the xrdp service state is unknown".into());
        }
        match service.unit_enabled {
            Some(false) => {}
            Some(true) => reasons.push("the xrdp service is still enabled".into()),
            None => reasons.push("the xrdp enablement state is unknown".into()),
        }
        match report.xrdp_sesman_unit_active {
            Some(false) => {}
            Some(true) => reasons.push("the xrdp session manager is still active".into()),
            None => reasons.push("the xrdp session-manager state is unknown".into()),
        }
        match report.xrdp_sesman_unit_enabled {
            Some(false) => {}
            Some(true) => reasons.push("the xrdp session manager is still enabled".into()),
            None => reasons.push("the xrdp session-manager enablement state is unknown".into()),
        }
    }
    if protocol == DesktopProtocol::Vnc {
        if service.manual_process.is_none() {
            reasons.push("the VNC process scan is unknown".into());
        }
        match (service.unit_present, service.unit_active, service.unit_enabled) {
            (Some(false), _, Some(true)) => {
                reasons.push("a VNC service is reported enabled although no unit is present".into())
            }
            (Some(false), _, _) => {}
            (Some(true), Some(false), Some(false)) => {}
            (Some(true), Some(false), Some(true)) => {
                reasons.push("a VNC service is still enabled".into())
            }
            (Some(true), Some(true), _) => {}
            (Some(true), _, _) => reasons.push("the VNC service state is unknown".into()),
            (None, _, _) => reasons.push("the VNC service inventory is unknown".into()),
        }
    }
    (!reasons.is_empty()).then(|| reasons.join("; "))
}

fn session_removal_verification_failure(
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
) -> Option<&'static str> {
    let (owned, present) = match protocol {
        DesktopProtocol::Rdp => (report.rdp_session_owned.is_some(), report.rdp_session_file),
        DesktopProtocol::Vnc => (report.vnc_session_owned.is_some(), report.vnc_session_file),
    };
    if owned {
        Some("the Server Launcher ownership marker remains")
    } else {
        match present {
            Some(false) => None,
            Some(true) => Some("a session file remains"),
            None => Some("session-file state is unknown"),
        }
    }
}

fn show_status_hero(
    ui: &mut egui::Ui,
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    p: &crate::theme::ThemePalette,
) {
    use super::setup::model::Readiness;
    let readiness = report.readiness(protocol);
    let (headline, dot_color) = status_line(readiness, p);
    let host = report.user.as_deref().unwrap_or("the host");

    let subtitle = match readiness {
        Readiness::Ready => format!("{} handshake succeeded on {host}", protocol_label(protocol)),
        _ => report.os_pretty_name.as_deref().unwrap_or_default().to_owned(),
    };

    let badge = match readiness {
        Readiness::Ready | Readiness::RunningSystemd | Readiness::RunningManual => "Running",
        Readiness::InstalledStopped => "Not running",
        Readiness::Failed => "Failed",
        Readiness::NotInstalled => "Not installed",
        Readiness::RunningNotReachable | Readiness::NotReachable => "Unreachable",
        Readiness::HandshakeSucceededUnconfirmed => "Handshake OK",
        Readiness::LimitedDetection | Readiness::Unknown => "Unconfirmed",
    };
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 36.0),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            egui::Frame::none()
                .fill(tonal_fill(p.bg_card, dot_color, 14.0))
                .rounding(Rounding::same(999.0))
                .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(format!("●  {badge}")).small().color(dot_color));
                });
            let port = match protocol {
                DesktopProtocol::Vnc => service_display_pill(report),
                DesktopProtocol::Rdp => service_listener_pill(report),
            };
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 36.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    card_frame(p, 3, 9.0).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                        if let Some(logo) = report.os_id.as_deref()
                            .and_then(|id| super::os_logo::texture(ui.ctx(), id))
                        {
                            ui.image((logo.id(), egui::Vec2::splat(22.0)));
                        } else {
                            ui.label(egui::RichText::new(crate::lucide::MONITOR).size(18.0).color(p.text_secondary));
                        }
                    });
                    ui.vertical(|ui| {
                        ui.add(egui::Label::new(egui::RichText::new(headline).size(18.0).strong()).wrap());
                        let detail = match (subtitle.is_empty(), port) {
                            (true, Some(port)) => port,
                            (false, Some(port)) => format!("{subtitle} · {port}"),
                            (_, None) => subtitle,
                        };
                        if !detail.is_empty() {
                            ui.add(egui::Label::new(egui::RichText::new(detail).small().color(p.text_muted)).wrap());
                        }
                    });
                },
            );
        },
    );
}

fn service_display_pill(report: &super::setup::model::ServiceInventoryReport) -> Option<String> {
    report
        .vnc
        .displays
        .first()
        .map(|d| format!("Display {} → :{}", d.display, d.port))
}

fn service_listener_pill(report: &super::setup::model::ServiceInventoryReport) -> Option<String> {
    report
        .rdp
        .listeners
        .first()
        .map(|l| format!("Port {}", l.port))
}

fn show_check_strip(
    ui: &mut egui::Ui,
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    handshake: Option<&Result<String, String>>,
    p: &crate::theme::ThemePalette,
) {
    let service = report.service(protocol);
    let installed_val = match (service.installed, service.version.as_deref()) {
        (Some(true), Some(v)) => v.to_owned(),
        (Some(true), None) => "Detected".into(),
        (Some(false), _) => "Not installed".into(),
        (None, _) => "Unknown".into(),
    };
    let svc_active = service.unit_active == Some(true) || service.manual_process == Some(true);
    let svc_val = if service.connection_enabled == Some(false) {
        "Remote access disabled"
    } else if service.manual_process == Some(true) {
        "Manual process"
    } else if service.unit_active == Some(true) {
        "Active"
    } else if service.unit_active == Some(false) {
        "Inactive"
    } else {
        "Unavailable"
    };
    let hs_val = match handshake {
        Some(Ok(_)) => {
            if protocol == DesktopProtocol::Vnc {
                "VNC 3.8"
            } else {
                "RDP OK"
            }
        }
        Some(Err(_)) => "Failed",
        None => "Not tested",
    };
    let ssh_user = report.user.as_deref().unwrap_or("unknown");

    let service_status = if service.unit_failed == Some(true) {
        Some(false)
    } else if svc_active && service.connection_enabled != Some(false) {
        Some(true)
    } else {
        None
    };
    let (package_label, service_label) = match (protocol, report.os_id.as_deref()) {
        (DesktopProtocol::Rdp, Some("windows")) => ("RDP package", "RDP service"),
        (DesktopProtocol::Rdp, _) => ("xrdp package", "xrdp service"),
        (DesktopProtocol::Vnc, _) => ("VNC package", "VNC service"),
    };
    let items: &[(&str, Option<bool>, &str)] = &[
        ("SSH", Some(true), ssh_user),
        (package_label, service.installed.filter(|installed| *installed), &installed_val),
        (service_label, service_status, if service.unit_failed == Some(true) { "Failed" } else { svc_val }),
        ("Handshake", handshake.map(Result::is_ok), hs_val),
    ];

    let gap = 10.0;
    let columns = if ui.available_width() >= 480.0 { 4 } else { 2 };
    let column_width = (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;
    for (index, chunk) in items.chunks(columns).enumerate() {
        if index > 0 { ui.add_space(3.0); }
        let row = ui.horizontal_top(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.x = gap;
            for &(title, ok, val) in chunk {
                ui.allocate_ui_with_layout(
                    egui::vec2(column_width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(column_width);
                        check_item(ui, title, ok, val, p);
                    },
                );
            }
        }).response.rect;
        for column in 1..chunk.len() {
            let x = row.left() + (column_width + gap) * column as f32 - gap / 2.0;
            ui.painter().vline(x, (row.top() + 2.0)..=(row.bottom() - 2.0), status_divider(p));
        }
    }

}

fn check_item(ui: &mut egui::Ui, title: &str, ok: Option<bool>, val: &str, p: &crate::theme::ThemePalette) {
    let (glyph, color) = match ok {
        Some(true) => ("✓", p.success),
        Some(false) => ("✗", p.danger),
        None => ("–", p.text_muted),
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(egui::RichText::new(glyph).strong().color(color));
        ui.vertical(|ui| {
            ui.set_min_width(0.0);
            ui.add(egui::Label::new(egui::RichText::new(title).small().color(p.text_muted)).wrap());
            let val_resp = ui.add(
                egui::Label::new(
                    egui::RichText::new(val)
                        .small()
                        .strong()
                        .color(p.text_primary),
                )
                .wrap(),
            );
            if val.len() > 22 {
                val_resp.on_hover_text(val);
            }
        });
    });
}

fn show_exposure_warning(
    ui: &mut egui::Ui,
    report: &super::setup::model::ServiceInventoryReport,
    protocol: DesktopProtocol,
    busy: bool,
    p: &crate::theme::ThemePalette,
) -> ExposureAction {
    let port = match protocol {
        DesktopProtocol::Rdp => report
            .rdp
            .listeners
            .iter()
            .find(|l| l.port != 0)
            .map_or(3389, |l| l.port),
        DesktopProtocol::Vnc => report
            .vnc
            .displays
            .iter()
            .map(|d| d.port)
            .chain(report.vnc.listeners.iter().map(|l| l.port))
            .max()
            .unwrap_or(DEFAULT_VNC_PORT),
    };

    let fix = (protocol == DesktopProtocol::Rdp)
        .then(|| super::setup::plan::build_plan(report, protocol, Intent::RestrictXrdp));
    let mut action = ExposureAction::None;
    let frame = egui::Frame::none()
        .fill(tonal_fill(p.bg_card, p.warning, 18.0))
        .rounding(Rounding::same(10.0))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::symmetric(10.0, 6.0));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let body = format!(
            "Port {port} accepts connections from other machines. Restrict the listener to localhost to use SSH tunnel access."
        );
        let button = |width: f32| {
            egui::Button::new(
                egui::RichText::new("Fix")
                    .size(11.0)
                    .strong()
                    .color(p.warning),
            )
            .fill(tonal_fill(p.bg_card, p.warning, 22.0))
            .stroke(Stroke::NONE)
            .rounding(Rounding::same(8.0))
            .min_size(egui::vec2(width, 28.0))
        };

        if ui.available_width() >= 460.0 {
            let button_width = 96.0;
            let text_width = (ui.available_width() - button_width - 46.0).max(160.0);
            ui.horizontal(|ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(egui::RichText::new("⚠").size(16.0).color(p.warning));
                ui.allocate_ui_with_layout(
                    egui::vec2(text_width, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(text_width);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new("Open to your whole network")
                                    .size(12.0)
                                    .strong()
                                    .color(p.warning),
                            )
                            .wrap(),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(body).small().color(p.text_secondary),
                            )
                            .wrap(),
                        );
                    },
                );
                if let Some(fix) = &fix {
                    let response = ui.add_enabled(!busy && fix.is_ok(), button(button_width));
                    let response = if let Err(reason) = fix {
                        response.on_disabled_hover_text(*reason)
                    } else {
                        response
                    };
                    if response.clicked() {
                        action = ExposureAction::Fix;
                    }
                }
            });
        } else {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.label(egui::RichText::new("⚠").size(16.0).color(p.warning));
                    ui.add_space(8.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new("Open to your whole network")
                                .size(12.0)
                                .strong()
                                .color(p.warning),
                        )
                        .wrap(),
                    );
                });
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(egui::RichText::new(body).small().color(p.text_secondary))
                        .wrap(),
                );
                ui.add_space(8.0);
                let full_width = ui.available_width();
                if let Some(fix) = &fix {
                    let response = ui.add_enabled(!busy && fix.is_ok(), button(full_width));
                    let response = if let Err(reason) = fix {
                        response.on_disabled_hover_text(*reason)
                    } else {
                        response
                    };
                    if response.clicked() {
                        action = ExposureAction::Fix;
                    }
                }
            });
        }
    });
    action
}

fn show_service_history(
    ui: &mut egui::Ui,
    host: &crate::config::SshRemoteHost,
    protocol: DesktopProtocol,
    report: &super::setup::model::ServiceInventoryReport,
    history: Option<&Result<Vec<super::setup::history::HistoryRecord>, String>>,
    allow_undo: bool,
    palette: &crate::theme::ThemePalette,
) -> Option<super::setup::history::HistoryRecord> {
    let records = match history {
        Some(Ok(records)) => records
            .iter()
            .filter(|record| record.protocol == protocol.label())
            .collect::<Vec<_>>(),
        Some(Err(error)) => {
            egui::Frame::none()
                .fill(tier_fill(palette, 2))
                .rounding(Rounding::same(12.0))
                .stroke(Stroke::NONE)
                .inner_margin(egui::Margin::same(16.0))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("Recent service changes")
                            .size(14.0)
                            .strong()
                            .color(palette.text_primary),
                    );
                    ui.add_space(8.0);
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("History unavailable: {error}"),
                    );
                });
            return None;
        }
        None => return None,
    };
    if records.is_empty() {
        egui::Frame::none()
            .fill(tier_fill(palette, 2))
            .rounding(Rounding::same(12.0))
            .stroke(Stroke::NONE)
            .inner_margin(egui::Margin::same(16.0))
            .show(ui, |ui| {
                ui.label(
                    egui::RichText::new("Recent service changes")
                        .size(14.0)
                        .strong()
                        .color(palette.text_primary),
                );
                ui.add_space(8.0);
                ui.label("No service changes recorded yet.");
            });
        return None;
    }

    let mut requested_undo = None;
    egui::Frame::none()
        .fill(tier_fill(palette, 2))
        .rounding(Rounding::same(12.0))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new("Recent service changes")
                    .size(14.0)
                    .strong()
                    .color(palette.text_primary),
            );
            ui.add_space(8.0);
            for (index, record) in records.iter().enumerate() {
                egui::Frame::none()
                    .fill(tier_fill(palette, 3))
                    .rounding(Rounding::same(10.0))
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin::same(10.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.set_width(ui.available_width());
                            ui.strong(&record.action);
                            let timestamp = format_history_timestamp(&record.at);
                            let response = ui.label(
                                egui::RichText::new(timestamp)
                                    .small()
                                    .color(palette.text_muted),
                            );
                            response.on_hover_text(&record.at);
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
                            if let Some(distro) = &record.distro {
                                ui.weak(distro);
                            }
                            ui.weak(if record.completed { "Complete" } else { "Partial" });
                            if let Some(installed) = record.verified_server_installed {
                                ui.weak(if installed {
                                    "Scan confirmed server installed"
                                } else {
                                    "Scan confirmed server removed"
                                });
                            }
                            ui.weak(format!("{} step(s)", record.completed_steps.len()));
                            if index == 0 && protocol == DesktopProtocol::Rdp {
                                let service = report.service(protocol);
                                let reason = if !allow_undo {
                                    Some("Wait for the current action to finish.")
                                } else if report.init_system != Some(super::setup::model::InitSystem::Systemd)
                                    || service.unit_present != Some(true)
                                {
                                    Some("Undo needs a known prior state and current systemd status.")
                                } else {
                                    super::setup::plan::build_restore_plan(
                                        report,
                                        record.prior_unit_active,
                                        record.prior_unit_enabled,
                                        service.unit_active,
                                        service.unit_enabled,
                                        service.configured_loopback,
                                    )
                                    .err()
                                };
                                let response = ui.add_enabled(
                                    reason.is_none(),
                                    egui::Button::new("Undo").min_size(egui::vec2(54.0, 24.0)),
                                );
                                if let Some(reason) = reason {
                                    response.on_disabled_hover_text(reason);
                                } else if response.clicked() {
                                    requested_undo = Some((**record).clone());
                                }
                            }
                        });
                    });
                ui.add_space(8.0);
            }
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "History for {} · {}@{}:{}",
                        host.name, host.user, host.host, host.port
                    ))
                    .small()
                    .color(palette.text_muted),
                )
                .wrap(),
            );
        });
    requested_undo
}

fn show_service_scan_placeholder(ui: &mut egui::Ui, protocol: DesktopProtocol) {
    let service_name = match protocol {
        DesktopProtocol::Rdp => "xrdp",
        DesktopProtocol::Vnc => "TigerVNC",
    };
    egui::Frame::group(ui.style())
        .rounding(egui::Rounding::same(10.0))
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_min_height(180.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.strong(format!("Checking {service_name} over SSH…"));
            });
            ui.add_space(8.0);
            for check in [
                "SSH host",
                "Operating system and service package",
                "Service state",
                "Listening port and bind address",
                "Protocol handshake",
            ] {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("◌").color(ui.visuals().weak_text_color()));
                    ui.label(egui::RichText::new(check).color(ui.visuals().weak_text_color()));
                });
            }
        });
}

fn show_manual_commands(
    ui: &mut egui::Ui,
    title: &str,
    commands: &[String],
    copied: &mut Option<Instant>,
    palette: &crate::theme::ThemePalette,
) {
    egui::CollapsingHeader::new(title)
        .id_salt(title)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if ui
                .add(compact_tonal_button(
                    "Copy all",
                    tonal_fill(palette.bg_card, palette.accent, 14.0),
                    palette.accent_text,
                ))
                .clicked()
            {
                ui.ctx().copy_text(commands.join("\n"));
                *copied = Some(Instant::now());
            }
            if copied.is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
                ui.label(egui::RichText::new("Copied").small().color(palette.success));
            } else {
                *copied = None;
            }
            ui.add_space(8.0);
            for (index, command) in commands.iter().enumerate() {
                ui.push_id((title, index), |ui| {
                    egui::Frame::none()
                        .fill(tier_fill(palette, 3))
                        .rounding(Rounding::same(8.0))
                        .stroke(Stroke::NONE)
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_top(|ui| {
                                ui.set_width(ui.available_width());
                                let code_width = (ui.available_width() - 40.0).max(80.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(code_width, 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        ui.set_width(code_width);
                                        egui::ScrollArea::horizontal()
                                            .id_salt((title, index, "command"))
                                            .auto_shrink([false, true])
                                            .show(ui, |ui| {
                                                ui.monospace(command);
                                            });
                                    },
                                );
                                ui.add_space(6.0);
                                if icon_button(ui, crate::lucide::COPY, "Copy command", palette)
                                    .clicked()
                                {
                                    ui.ctx().copy_text(command.clone());
                                    *copied = Some(Instant::now());
                                }
                            });
                        });
                    ui.add_space(6.0);
                });
            }
        });
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProbeRequest {
    pub host: String,
    pub port: u16,
    pub protocol: DesktopProtocol,
    pub rdp_security: RdpSecurity,
    pub ssh_host: Option<crate::config::SshRemoteHost>,
    pub tunnel_via_ssh: bool,
    pub gateway: Option<String>,
    pub config_path: Option<std::path::PathBuf>,
}

fn setup_vnc_display_one_loopback_port(service: &super::setup::model::ServiceInventory) -> Option<u16> {
    if !service.listener_scan_complete {
        return None;
    }
    let display = service.displays.iter().find(|display| display.display == ":1")?;
    let listeners: Vec<_> = service.listeners.iter()
        .filter(|listener| listener.port == display.port)
        .collect();
    (!listeners.is_empty() && listeners.iter().all(|listener| {
        matches!(listener.process.as_deref(), Some("Xtigervnc" | "Xvnc"))
            && listener.address.trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .map_or(false, |address| address.is_loopback())
    }))
    .then_some(display.port)
}

fn setup_tunnel_probe(
    host: &crate::config::SshRemoteHost,
    protocol: DesktopProtocol,
    port: u16,
) -> ProbeRequest {
    let mut ssh_host = host.clone();
    ssh_host.password.clear();
    ssh_host.credential_ref = None;
    ssh_host.strict_host_key = true;
    ProbeRequest {
        host: host.host.trim().trim_matches(['[', ']']).to_owned(),
        port,
        protocol,
        rdp_security: host.rdp.as_ref().map_or_else(RdpSecurity::default, |profile| profile.security),
        ssh_host: Some(ssh_host),
        tunnel_via_ssh: true,
        gateway: None,
        config_path: None,
    }
}

pub(crate) fn run(request: &ProbeRequest, timeout: Duration) -> Result<String, String> {
    let target = if request.tunnel_via_ssh {
        request.ssh_host.as_ref().and_then(|host| {
            super::setup::detect::scan(host, timeout.min(Duration::from_secs(5)))
                .ok()
                .and_then(|report| {
                    tunnel_target(&report.service(request.protocol).listeners, request.port)
                })
        })
    } else {
        None
    };
    run_with_target(request, target, timeout)
}

fn run_with_target(
    request: &ProbeRequest,
    tunnel_target: Option<std::net::IpAddr>,
    timeout: Duration,
) -> Result<String, String> {
    if request.tunnel_via_ssh
        && request
            .gateway
            .as_deref()
            .is_some_and(|gateway| !gateway.trim().is_empty())
    {
        return Err("RD Gateway and Tunnel via SSH cannot be used together.".into());
    }

    if request.tunnel_via_ssh {
        let ssh_host = request
            .ssh_host
            .as_ref()
            .ok_or_else(|| "SSH tunnel: host settings are unavailable.".to_owned())?;
        let mut stream = super::tunnel::open(
            ssh_host,
            tunnel_target.unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)),
            request.port,
            timeout,
            request.config_path.as_deref(),
        )
        .map_err(|error| format!("SSH tunnel: {error}"))?;
        return check_handshake(request, &mut *stream)
            .map(|info| format!("{info} through the SSH tunnel. Authentication was not tested."));
    }

    if let Some(gateway) = request
        .gateway
        .as_deref()
        .filter(|gateway| !gateway.trim().is_empty())
    {
        if request.protocol != DesktopProtocol::Rdp {
            return Err("RD Gateway can only be used for RDP.".into());
        }
        let host = request
            .ssh_host
            .as_ref()
            .ok_or_else(|| "RD Gateway: host settings are unavailable.".to_owned())?;
        let profile = host
            .rdp
            .as_ref()
            .ok_or_else(|| "RD Gateway: save the RDP profile before testing.".to_owned())?;
        let configured_gateway = super::rdp::gateway_endpoint(&profile.gateway).map_err(|_| {
            "RD Gateway: enter a valid gateway address in the RDP profile.".to_owned()
        })?;
        let requested_gateway = super::rdp::gateway_endpoint(gateway).map_err(|_| {
            "RD Gateway: enter a valid gateway address in the RDP profile.".to_owned()
        })?;
        if configured_gateway != requested_gateway || profile.port != request.port {
            return Err(
                "RD Gateway: save the current RDP connection settings before testing.".into(),
            );
        }
        let password = super::credentials::load(host, DesktopProtocol::Rdp)
            .map_err(|error| format!("RD Gateway credentials: {error}"))?
            .ok_or_else(|| "RD Gateway: save the RDP password before testing.".to_owned())?;
        let username = if profile.same_username_as_ssh {
            &host.user
        } else {
            &profile.username
        };
        let (mut stream, _) = super::rdp::open_gateway(
            gateway,
            &request.host,
            request.port,
            username,
            &profile.domain,
            &password,
        )
        .map_err(|error| format!("RD Gateway: {error}"))?;
        return check_handshake(request, &mut *stream)
            .map(|info| format!("{info} through RD Gateway. RDP authentication was not tested."));
    }

    let deadline = Instant::now() + timeout;
    let addresses = (request.host.as_str(), request.port)
        .to_socket_addrs()
        .map_err(|_| "DNS: could not resolve the host. Check the address in General.".to_owned())?;
    let mut connection = None;
    let mut last_connect_error = None;
    for address in addresses.take(16) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&address, remaining.min(Duration::from_secs(3))) {
            Ok(socket) => {
                connection = Some(socket);
                break;
            }
            Err(error) => last_connect_error = Some(error.kind()),
        }
    }
    let hint = match request.protocol {
        DesktopProtocol::Rdp => "Check that Remote Desktop or xrdp is listening.",
        DesktopProtocol::Vnc => "Check that your VNC server is listening on this port.",
    };
    let socket = connection.ok_or_else(|| {
        let reason = match last_connect_error {
            Some(std::io::ErrorKind::ConnectionRefused) => "connection refused",
            Some(std::io::ErrorKind::TimedOut) => "connection timed out",
            _ => "could not connect",
        };
        format!("TCP: {reason} on port {}. {hint}", request.port)
    })?;
    let mut stream = TimedSocket { socket, deadline };
    check_handshake(request, &mut stream)
        .map(|info| format!("{info}. Authentication was not tested."))
}

fn check_handshake<S: Read + Write + ?Sized>(
    request: &ProbeRequest,
    stream: &mut S,
) -> Result<String, String> {
    let hint = match request.protocol {
        DesktopProtocol::Rdp => "Check that Remote Desktop or xrdp is listening.",
        DesktopProtocol::Vnc => "Check that your VNC server is listening on this port.",
    };
    let info = match request.protocol {
        DesktopProtocol::Rdp => rdp(stream, request.rdp_security),
        DesktopProtocol::Vnc => vnc(stream),
    }
    .map_err(|error| format!("Handshake: {error}. {hint}"))?;
    Ok(info)
}

struct TimedSocket {
    socket: TcpStream,
    deadline: Instant,
}

impl TimedSocket {
    fn remaining(&self) -> io::Result<Duration> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            Err(io::Error::new(io::ErrorKind::TimedOut, "probe timed out"))
        } else {
            Ok(remaining)
        }
    }
}

impl Read for TimedSocket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.socket.set_read_timeout(Some(self.remaining()?))?;
        self.socket.read(buffer)
    }
}

impl Write for TimedSocket {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.socket.set_write_timeout(Some(self.remaining()?))?;
        self.socket.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason.to_owned())
}

fn rdp<S: Read + Write + ?Sized>(stream: &mut S, security: RdpSecurity) -> io::Result<String> {
    let offered: u8 = match security {
        RdpSecurity::Auto => 1 | 2 | 8,
        RdpSecurity::Nla => 2 | 8,
        RdpSecurity::Tls => 1,
    };
    let request = [
        3, 0, 0, 19, 14, 0xe0, 0, 0, 0, 0, 0, 1, 0, 8, 0, offered, 0, 0, 0,
    ];
    stream.write_all(&request)?;
    let mut header = [0; 4];
    stream.read_exact(&mut header)?;
    let size = u16::from_be_bytes([header[2], header[3]]);
    if header[..2] != [3, 0] || !matches!(size, 11 | 19) {
        return Err(invalid("expected an RDP packet header"));
    }
    let mut body = [0; 15];
    let length = usize::from(size - 4);
    stream.read_exact(&mut body[..length])?;
    if usize::from(body[0]) + 1 != length || body[1] != 0xd0 || body[6] != 0 {
        return Err(invalid("expected an X.224 connection confirmation"));
    }
    if size == 11 {
        return Err(invalid(
            "the server did not negotiate encrypted RDP security",
        ));
    }
    if body[9..11] != [8, 0] {
        return Err(invalid("invalid RDP negotiation length"));
    }
    let protocol = u32::from_le_bytes([body[11], body[12], body[13], body[14]]);
    match (body[7], protocol, security) {
        (2, 2 | 8, RdpSecurity::Auto | RdpSecurity::Nla) => Ok("RDP endpoint agreed to NLA".into()),
        (2, 1, RdpSecurity::Auto | RdpSecurity::Tls) => Ok("RDP endpoint agreed to TLS".into()),
        (3, 5, _) => Err(invalid("the server requires NLA")),
        (3, _, _) => Err(invalid(&format!(
            "the server rejected RDP negotiation (code {protocol})"
        ))),
        _ => Err(invalid(
            "the server selected an unexpected RDP security mode",
        )),
    }
}

fn vnc<S: Read + Write + ?Sized>(stream: &mut S) -> io::Result<String> {
    let mut banner = [0; 12];
    stream.read_exact(&mut banner)?;
    let version = match &banner {
        b"RFB 003.003\n" => "3.3",
        b"RFB 003.007\n" => "3.7",
        b"RFB 003.008\n" => "3.8",
        _ => {
            return Err(invalid(
                "expected a supported VNC version (3.3, 3.7, or 3.8)",
            ))
        }
    };
    stream.write_all(&banner)?;
    let security = if version == "3.3" {
        let mut kind = [0; 4];
        stream.read_exact(&mut kind)?;
        vec![u8::try_from(u32::from_be_bytes(kind))
            .map_err(|_| invalid("unsupported VNC security type"))?]
    } else {
        let mut count = [0];
        stream.read_exact(&mut count)?;
        let mut types = vec![0; usize::from(count[0])];
        stream.read_exact(&mut types)?;
        types
    };
    let kind = if security.contains(&2) {
        "VNC password authentication offered"
    } else if security.contains(&1) {
        "no authentication offered"
    } else {
        return Err(invalid(
            "the server offered no supported VNC authentication method",
        ));
    };
    Ok(format!("VNC {version} endpoint confirmed, {kind}"))
}

fn menu_request(
    host: &crate::config::SshRemoteHost,
    protocol: DesktopProtocol,
    config_path: &std::path::Path,
) -> Option<ProbeRequest> {
    let (port, rdp_security, tunnel_via_ssh, gateway) = match protocol {
        DesktopProtocol::Rdp => match host.rdp.as_ref().filter(|profile| profile.enabled) {
            Some(profile) => (
                profile.port,
                profile.security,
                profile.tunnel_via_ssh,
                (!profile.gateway.trim().is_empty()).then(|| profile.gateway.clone()),
            ),
            None => return None,
        },
        DesktopProtocol::Vnc => match host.vnc.as_ref().filter(|profile| profile.enabled) {
            Some(profile) => (
                profile.port,
                RdpSecurity::Auto,
                profile.tunnel_via_ssh,
                None,
            ),
            None => return None,
        },
    };
    let mut ssh_host = host.clone();
    ssh_host.password.clear();
    Some(ProbeRequest {
        host: host.host.trim().trim_matches(['[', ']']).into(),
        port,
        protocol,
        rdp_security,
        ssh_host: Some(ssh_host),
        tunnel_via_ssh,
        gateway,
        config_path: Some(config_path.to_owned()),
    })
}

pub(crate) fn test_from_menu(
    ctx: &egui::Context,
    host: &crate::config::SshRemoteHost,
    protocol: DesktopProtocol,
    config_path: &std::path::Path,
    timeout: Duration,
) {
    let Some(request) = menu_request(host, protocol, config_path) else { return };
    let result_id = probe_result_id(&host.id, protocol);
    let pending_id = result_id.with("pending");
    let start = ctx.data_mut(|data| {
        if data.get_temp::<ProbeRequest>(pending_id).as_ref() == Some(&request) {
            return false;
        }
        data.insert_temp(pending_id, request.clone());
        true
    });
    if start {
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = run(&request, timeout);
            ctx.data_mut(|data| {
                if data.get_temp::<ProbeRequest>(pending_id).as_ref() == Some(&request) {
                    data.remove::<ProbeRequest>(pending_id);
                    data.insert_temp(result_id, (request, result));
                }
            });
            ctx.request_repaint();
        });
    }
}

pub(crate) fn menu_status(
    ctx: &egui::Context,
    host: &crate::config::SshRemoteHost,
    protocol: DesktopProtocol,
    config_path: &std::path::Path,
) -> (&'static str, Option<String>) {
    let Some(request) = menu_request(host, protocol, config_path) else { return ("○ Not configured", None) };
    let result_id = probe_result_id(&host.id, protocol);
    if ctx.data(|data| data.get_temp::<ProbeRequest>(result_id.with("pending"))).as_ref() == Some(&request) {
        return ("Checking…", None);
    }
    let last = ctx.data_mut(|data| {
        data.get_temp::<(ProbeRequest, ProbeResult)>(probe_result_id(&host.id, protocol))
    });
    if let Some((_, result)) = last.filter(|(tested, _)| tested == &request) {
        return match result {
            Ok(info) => ("● Reachable", Some(info)),
            Err(error) => ("◐ Unreachable", Some(error)),
        };
    }
    ("○ Not tested", None)
}

fn probe_result_id(host_id: &str, protocol: DesktopProtocol) -> egui::Id {
    egui::Id::new(("remote_desktop_probe_result", host_id, protocol as u8))
}

type ProbeResult = Result<String, String>;

#[derive(Default)]
pub(crate) struct ProbeControl {
    pending: Option<(ProbeRequest, std::sync::mpsc::Receiver<ProbeResult>)>,
    last: Option<(ProbeRequest, ProbeResult)>,
}

impl ProbeControl {
    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        request: Option<ProbeRequest>,
        unavailable: &str,
        timeout: Duration,
        palette: &crate::theme::ThemePalette,
    ) {
        if let Some((tested, receiver)) = &self.pending {
            use std::sync::mpsc::TryRecvError;
            let result = match receiver.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Disconnected) => {
                    Some(Err("The connection check stopped unexpectedly.".into()))
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(result) = result {
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        probe_result_id(
                            tested
                                .ssh_host
                                .as_ref()
                                .map_or(tested.host.as_str(), |host| host.id.as_str()),
                            tested.protocol,
                        ),
                        (tested.clone(), result.clone()),
                    );
                });
                self.last = Some((tested.clone(), result));
                self.pending = None;
            }
        }

        let enabled = self.pending.is_none() && request.is_some();
        let ctx = ui.ctx().clone();
        let status = if self.pending.is_some() {
            kit::TestStatus::Checking
        } else if request.is_none() {
            kit::TestStatus::Unavailable(unavailable)
        } else if let Some((_, result)) = self
            .last
            .as_ref()
            .filter(|(tested, _)| request.as_ref() == Some(tested))
        {
            match result {
                Ok(info) => kit::TestStatus::Success(format!("Protocol reachable · {info}")),
                Err(error) => kit::TestStatus::Failure {
                    text: probe_error_summary(error).to_owned(),
                    tooltip: error.clone(),
                },
            }
        } else {
            kit::TestStatus::None
        };

        ui.horizontal(|ui| {
            kit::test_status(
                ui,
                palette,
                egui::RichText::new(format!("{} Test Connection", crate::lucide::ZAP))
                    .size(11.5)
                    .color(palette.text_primary)
                    .into(),
                enabled,
                status,
                move || {
                    if let Some(request) = request {
                        let (sender, receiver) = std::sync::mpsc::channel();
                        let target = request.clone();
                        self.pending = Some((request, receiver));
                        let ctx = ctx.clone();
                        std::thread::spawn(move || {
                            let _ = sender.send(run(&target, timeout));
                            ctx.request_repaint();
                        });
                    }
                },
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_tigervnc_suggests_setting_a_missing_password() {
        use super::super::setup::model::{InitSystem, ServiceInventoryReport, VncPasswordFileStatus};

        let mut report = ServiceInventoryReport {
            os_id: Some("ubuntu".into()),
            os_version: Some("24.04".into()),
            package_manager: Some("apt".into()),
            init_system: Some(InitSystem::Systemd),
            uid: Some(1000),
            vnc_session_file: Some(true),
            vnc_password_file_status: Some(VncPasswordFileStatus::Missing),
            ..Default::default()
        };
        assert_eq!(tiger_vnc_setup_step(&report), None);
        report.vnc.installed = Some(true);
        assert_eq!(
            tiger_vnc_setup_step(&report).map(|(_, intent)| intent),
            Some(Intent::SetVncPassword)
        );
        report.vnc_display_one_unit_active = Some(true);
        assert_eq!(tiger_vnc_setup_step(&report), None);
    }

    #[test]
    fn missing_components_keep_a_manual_install_route_but_unknown_states_do_not() {
        let mut report = crate::remote_desktop::setup::model::ServiceInventoryReport::default();
        report.rdp.installed = Some(false);
        assert!(setup_install_missing(
            &report,
            DesktopProtocol::Rdp,
            Intent::InstallAndStart
        ));
        report.rdp.installed = None;
        assert!(!setup_install_missing(
            &report,
            DesktopProtocol::Rdp,
            Intent::InstallAndStart
        ));

        report.rdp_session_file = Some(false);
        assert!(setup_install_missing(
            &report,
            DesktopProtocol::Rdp,
            Intent::ConfigureSession
        ));
        report.rdp_session_file = None;
        assert!(!setup_install_missing(
            &report,
            DesktopProtocol::Rdp,
            Intent::ConfigureSession
        ));
    }

    #[test]
    fn manual_uninstall_review_is_available_for_installed_or_unknown_packages() {
        let mut report = crate::remote_desktop::setup::model::ServiceInventoryReport::default();
        report.os_id = Some("alpine".into());
        report.package_scan_complete = Some(true);
        report.rdp.installed = Some(true);
        assert!(setup_manual_uninstall_available(
            &report,
            DesktopProtocol::Rdp,
            Intent::Uninstall
        ));
        report.package_scan_complete = Some(true);
        report.rdp.installed = Some(false);
        assert!(!setup_manual_uninstall_available(
            &report,
            DesktopProtocol::Rdp,
            Intent::Uninstall
        ));
    }

    #[test]
    fn service_stop_verification_requires_known_inactive_state() {
        use crate::remote_desktop::setup::model::ServiceInventory;

        assert_eq!(service_stop_verification_failure(&ServiceInventory {
            unit_active: Some(false),
            ..Default::default()
        }), None);
        assert_eq!(service_stop_verification_failure(&ServiceInventory {
            unit_active: Some(true),
            ..Default::default()
        }), Some("the service is still active"));
        assert_eq!(service_stop_verification_failure(&ServiceInventory::default()), Some("the service state is unknown"));
    }

    #[test]
    fn windows_rdp_verification_requires_service_start_mode() {
        let mut report = crate::remote_desktop::setup::model::ServiceInventoryReport {
            os_id: Some("windows".into()),
            windows_rdp_nla: Some(true),
            ..Default::default()
        };
        report.rdp.connection_enabled = Some(false);
        report.rdp.unit_active = Some(false);
        report.rdp.unit_enabled = Some(true);
        assert!(windows_rdp_disable_verification_failure(&report).is_some());
        report.rdp.unit_enabled = Some(false);
        assert_eq!(windows_rdp_disable_verification_failure(&report), None);
        report.windows_rdp_nla = Some(false);
        assert_eq!(windows_rdp_disable_verification_failure(&report), None);
    }

    #[test]
    fn vnc_session_command_keeps_loopback_and_rejects_hostile_geometry() {
        let mut dialog = VncSessionDialog {
            host: detection_host(),
            key: "host-key".into(),
            timeout: Duration::from_secs(10),
            restart: false,
            display: 1,
            resolution_idx: VNC_RESOLUTIONS.len() - 1,
            depth_idx: 0,
            custom_res: Some("1920x1080; touch /tmp/pwned".into()),
            prefill_note: false,
            owner: "user".into(),
            output: String::new(),
            result: None,
            copied: None,
            pending: None,
        };
        assert!(vnc_session_command(&dialog).is_none());
        assert!(!valid_vnc_geometry("1920x1080; id"));
        assert!(!valid_vnc_geometry("1920x1080$(id)"));
        assert!(!valid_vnc_geometry("0x1080"));
        assert!(!valid_vnc_geometry("1920x99999"));
        assert!(valid_vnc_geometry("1920x1080"));
        assert!(!valid_vnc_geometry("426x239"));
        for &(_, resolution) in &VNC_RESOLUTIONS[..VNC_RESOLUTIONS.len() - 1] {
            assert!(valid_vnc_geometry(resolution));
        }
        dialog.resolution_idx = 0;
        assert_eq!(
            vnc_session_command(&dialog).as_deref(),
            Some("vncserver :1 -localhost yes -geometry 426x240 -depth 24")
        );
        dialog.resolution_idx = VNC_RESOLUTIONS.len() - 1;

        dialog.custom_res = Some("1280x720".into());
        assert_eq!(
            vnc_session_command(&dialog).as_deref(),
            Some("vncserver :1 -localhost yes -geometry 1280x720 -depth 24")
        );
        dialog.resolution_idx = VNC_RESOLUTIONS
            .iter()
            .position(|&(_, resolution)| resolution == "1366x768")
            .expect("1366×768 must be available as a preset");
        assert_eq!(
            vnc_session_command(&dialog).as_deref(),
            Some("vncserver :1 -localhost yes -geometry 1366x768 -depth 24")
        );
        dialog.display = 0;
        assert!(vnc_session_command(&dialog).is_none());
    }

    #[test]
    fn setup_terminal_overwrites_carriage_return_progress_and_strips_ansi() {
        let mut output = String::new();
        append_setup_output(&mut output, "previous\n");
        append_setup_output(&mut output, "10%\r");
        append_setup_output(&mut output, "20%\r");
        assert_eq!(output, "previous\n20%\r");

        append_setup_output(&mut output, "\u{1b}[31mDone\u{1b}[0m\n");
        assert_eq!(output, "previous\nDone\n");
    }

    #[test]
    fn setup_terminal_caps_line_length_and_preserves_completed_lines() {
        let mut output = String::new();
        append_setup_output(&mut output, &"x".repeat(600));
        assert_eq!(output, format!("{}\n", "x".repeat(512)));
    }

    #[test]
    fn failed_actions_name_completed_steps_and_keep_cancellation_classifiable() {
        let completed = vec!["Update package index".to_owned()];
        let error =
            with_partial_progress(Err("Install xrdp failed".into()), &completed, 4).unwrap_err();
        assert!(error.starts_with("Partial completion (1/4"));
        assert!(error.contains("Update package index"));
        assert!(error.contains("Install xrdp failed"));

        let cancelled = with_partial_progress(
            Err("Cancelled after 1 completed step(s).".into()),
            &completed,
            4,
        )
        .unwrap_err();
        assert!(cancelled.starts_with("Cancelled"));
        assert!(cancelled.contains("Update package index"));
    }

    #[test]
    fn connection_failures_get_safe_actionable_summaries() {
        assert!(probe_error_summary("TCP: connection refused on port 3389")
            .contains("No service accepted"));
        assert!(
            probe_error_summary("TCP: connection timed out on port 5901")
                .contains("may be blocking")
        );
        assert!(probe_error_summary("Handshake: unsupported security type")
            .contains("does not support"));
        assert!(probe_error_summary("DNS: could not resolve host").contains("resolved"));
        assert!(probe_error_summary("unclassified error").contains("Expand the details"));
    }

    fn detection_host() -> crate::config::SshRemoteHost {
        crate::config::SshRemoteHost {
            id: "host".into(),
            name: "Host".into(),
            host: "example.test".into(),
            port: 22,
            user: "user".into(),
            key_path: String::new(),
            password: String::new(),
            credential_ref: None,
            remote_cwd: String::new(),
            use_agent: true,
            strict_host_key: false,
            rdp: Some(crate::remote_desktop::profile::RdpProfile::default()),
            vnc: Some(crate::remote_desktop::profile::VncProfile::default()),
        }
    }

    #[test]
    fn detection_cache_key_tracks_probe_settings_without_exposing_password() {
        let host = detection_host();
        let original = detection_key(&host);
        assert_eq!(original, detection_key(&host));

        let mut changed = host.clone();
        changed.rdp.as_mut().unwrap().port += 1;
        assert_ne!(original, detection_key(&changed));

        let mut changed = host.clone();
        changed.vnc.as_mut().unwrap().tunnel_via_ssh = false;
        assert_ne!(original, detection_key(&changed));

        let mut changed = host;
        changed.password = "private-test-password".into();
        let key = detection_key(&changed);
        assert_ne!(original, key);
        assert!(!key.contains("private-test-password"));
    }

    #[test]
    fn action_port_update_waits_for_the_post_action_scan_and_is_one_shot() {
        use super::super::setup::model::{Listener, ServiceInventory, ServiceInventoryReport};

        let host = detection_host();
        let key = detection_key(&host);
        let service = ServiceInventory {
            listeners: vec![Listener {
                address: "127.0.0.1".into(),
                port: 3390,
                process: Some("xrdp".into()),
                pid: None,
                owner: None,
            }],
            ..Default::default()
        };
        let report = ServiceInventoryReport {
            rdp: service,
            ..Default::default()
        };
        let started = Instant::now();
        let mut detection = ServerDetection {
            last: Some((key.clone(), Ok(report.clone()), started)),
            action_port_update: Some((
                host.id.clone(),
                key.clone(),
                DesktopProtocol::Rdp,
                started + Duration::from_secs(1),
                None,
            )),
            ..Default::default()
        };

        assert_eq!(
            detection.take_action_port_update(&host, DesktopProtocol::Rdp),
            None
        );
        detection.last = Some((key, Ok(report), started + Duration::from_secs(2)));
        assert_eq!(
            detection.take_action_port_update(&host, DesktopProtocol::Rdp),
            Some((3390, false))
        );
        assert_eq!(
            detection.take_action_port_update(&host, DesktopProtocol::Rdp),
            None
        );
    }

    #[test]
    fn installer_port_update_uses_the_verified_endpoint_and_respects_gateway() {
        let mut host = detection_host();
        host.rdp.as_mut().unwrap().port_auto = true;
        let mut detection = ServerDetection::default();
        for gateway in ["rdg.example.invalid", ""] {
            host.rdp.as_mut().unwrap().gateway = gateway.into();
            detection.action_port_update = Some((
                host.id.clone(), detection_key(&host), DesktopProtocol::Rdp, Instant::now(), Some(3390),
            ));
            assert_eq!(
                detection.take_action_port_update(&host, DesktopProtocol::Rdp),
                gateway.is_empty().then_some((3390, true)),
            );
        }
    }

    #[test]
    fn action_port_update_does_not_replace_legacy_or_manually_edited_ports() {
        use super::super::setup::model::{Listener, ServiceInventory, ServiceInventoryReport};

        for manual in [None, Some(true)] {
            let mut host = detection_host();
            host.rdp.as_mut().unwrap().port_manual = manual;
            let key = detection_key(&host);
            let started = Instant::now();
            let report = ServiceInventoryReport {
                rdp: ServiceInventory {
                    listeners: vec![Listener {
                        address: "127.0.0.1".into(),
                        port: 3390,
                        process: Some("xrdp".into()),
                        pid: None,
                        owner: None,
                    }],
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut detection = ServerDetection {
                last: Some((key.clone(), Ok(report), started + Duration::from_secs(2))),
                action_port_update: Some((host.id.clone(), key, DesktopProtocol::Rdp, started, None)),
                ..Default::default()
            };
            assert_eq!(
                detection.take_action_port_update(&host, DesktopProtocol::Rdp),
                None
            );
            assert!(detection.action_port_update.is_none());
        }
    }

    #[test]
    fn action_failures_get_specific_hints_without_treating_unknown_text_as_known() {
        assert!(
            action_error_hint("Could not get lock /var/lib/dpkg/lock-frontend")
                .unwrap()
                .contains("package manager is busy")
        );
        assert!(action_error_hint("Unable to locate package xrdp")
            .unwrap()
            .contains("unavailable"));
        assert!(action_error_hint("user is not in the sudoers file").is_some());
        assert!(action_error_hint("bind: Address already in use")
            .unwrap()
            .contains("port is already in use"));
        assert!(action_error_hint("SELinux AVC: denied")
            .unwrap()
            .contains("do not disable SELinux"));
        assert!(action_error_hint("Unable to start the session")
            .unwrap()
            .contains("desktop session"));
        assert_eq!(action_error_hint("unexpected remote output"), None);
    }

    #[test]
    fn scan_failures_distinguish_ssh_auth_dns_refusal_and_timeout() {
        assert!(
            scan_error_hint("SSH scan failed: Permission denied (publickey)")
                .unwrap()
                .contains("authentication failed")
        );
        assert!(scan_error_hint("Could not resolve hostname example")
            .unwrap()
            .contains("resolved"));
        assert!(scan_error_hint("connect: Connection refused")
            .unwrap()
            .contains("refused"));
        assert!(scan_error_hint("Connection timed out")
            .unwrap()
            .contains("may be blocking"));
        assert_eq!(scan_error_hint("unclassified remote error"), None);
    }

    #[test]
    fn port_suggestion_uses_detected_listener_without_overriding_matching_port() {
        use crate::remote_desktop::setup::model::{Listener, ServiceInventory, VncDisplay};

        let service = ServiceInventory {
            listeners: vec![Listener {
                address: "0.0.0.0".into(),
                port: 5901,
                process: Some("Xtigervnc".into()),
                pid: Some(42),
                owner: Some("ubuntu".into()),
            }],
            ..Default::default()
        };
        assert_eq!(
            find_port_suggestion(&service, DesktopProtocol::Vnc, 5900),
            Some(5901)
        );
        assert_eq!(
            find_port_suggestion(&service, DesktopProtocol::Vnc, 5901),
            None
        );
        assert_eq!(
            find_port_suggestion(&Default::default(), DesktopProtocol::Vnc, 5900),
            None
        );

        let mut mixed = service.clone();
        mixed.listeners.push(Listener {
            address: "127.0.0.1".into(),
            port: 5999,
            process: Some("python3".into()),
            pid: Some(21),
            owner: None,
        });
        assert_eq!(detected_port(&mixed, DesktopProtocol::Vnc, 5999), Some(5901));

        let process_only = ServiceInventory {
            displays: vec![VncDisplay {
                display: ":1".into(),
                port: 5901,
                user: Some("ubuntu".into()),
            }],
            ..Default::default()
        };
        assert_eq!(
            detected_port(&process_only, DesktopProtocol::Vnc, 5900),
            Some(5901)
        );

        let display_is_more_specific_than_an_unrelated_listener = ServiceInventory {
            listeners: vec![Listener {
                address: "0.0.0.0".into(),
                port: 5900,
                process: Some("other-service".into()),
                pid: Some(12),
                owner: None,
            }],
            displays: process_only.displays,
            ..Default::default()
        };
        assert_eq!(
            detected_port(
                &display_is_more_specific_than_an_unrelated_listener,
                DesktopProtocol::Vnc,
                5900
            ),
            Some(5901)
        );
    }

    #[test]
    fn protocol_probe_state_is_scoped_to_host() {
        assert_ne!(
            probe_result_id("host-a", DesktopProtocol::Rdp),
            probe_result_id("host-b", DesktopProtocol::Rdp)
        );
        assert_ne!(
            probe_result_id("host-a", DesktopProtocol::Rdp),
            probe_result_id("host-a", DesktopProtocol::Vnc)
        );
    }

    #[test]
    fn tunnel_target_uses_listener_bind_address_safely() {
        use crate::remote_desktop::setup::model::Listener;
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

        let listener = |address: &str| Listener {
            address: address.into(),
            port: 5901,
            process: None,
            pid: None,
            owner: None,
        };
        let loopback = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(tunnel_target(&[listener("0.0.0.0")], 5901), loopback);
        assert_eq!(tunnel_target(&[listener("[::]")], 5901), loopback);
        assert_eq!(tunnel_target(&[listener("127.0.0.1")], 5901), loopback);
        assert_eq!(tunnel_target(&[listener("localhost")], 5901), loopback);
        assert_eq!(
            tunnel_target(&[listener("192.0.2.12")], 5901),
            Some(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 12)))
        );
        assert_eq!(
            tunnel_target(&[listener("2001:db8::12")], 5901),
            Some(IpAddr::V6("2001:db8::12".parse::<Ipv6Addr>().unwrap()))
        );
        assert_eq!(tunnel_target(&[listener("unknown")], 5901), None);
        assert_eq!(tunnel_target(&[listener("192.0.2.12")], 5900), None);
    }

    #[test]
    fn requires_transport_settings_for_tunneled_probes() {
        let request = ProbeRequest {
            host: "127.0.0.1".into(),
            port: 5900,
            protocol: DesktopProtocol::Vnc,
            rdp_security: RdpSecurity::Auto,
            ssh_host: None,
            tunnel_via_ssh: true,
            gateway: None,
            config_path: None,
        };
        assert!(run(&request, Duration::from_secs(1))
            .unwrap_err()
            .contains("host settings are unavailable"));
    }

    #[test]
    fn rejects_gateway_route_for_vnc_before_connecting() {
        let request = ProbeRequest {
            host: "127.0.0.1".into(),
            port: 5900,
            protocol: DesktopProtocol::Vnc,
            rdp_security: RdpSecurity::Auto,
            ssh_host: None,
            tunnel_via_ssh: false,
            gateway: Some("gateway.example.test".into()),
            config_path: None,
        };
        assert!(run(&request, Duration::from_secs(1))
            .unwrap_err()
            .contains("only be used for RDP"));
    }

    struct Peer {
        response: io::Cursor<Vec<u8>>,
        request: Vec<u8>,
    }

    impl Peer {
        fn new(response: &[u8]) -> Self {
            Self {
                response: io::Cursor::new(response.to_vec()),
                request: Vec::new(),
            }
        }
    }

    impl Read for Peer {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            self.response.read(bytes)
        }
    }

    impl Write for Peer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.request.write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn checks_vnc_banner_and_security_without_sending_credentials() {
        let mut peer = Peer::new(b"RFB 003.008\n\x02\x01\x02");
        assert!(vnc(&mut peer).unwrap().contains("password"));
        assert_eq!(peer.request, b"RFB 003.008\n");
        assert!(vnc(&mut Peer::new(b"RFB 003.008\n\x01\x13")).is_err());
        assert!(vnc(&mut Peer::new(b"RFB 003.003\n\0\0\0\x02")).is_ok());
    }

    #[test]
    fn rejects_rdp_security_downgrade_and_malformed_reply() {
        let mut reply = [3, 0, 0, 19, 14, 0xd0, 0, 0, 0, 0, 0, 2, 0, 8, 0, 2, 0, 0, 0];
        let mut auto = Peer::new(&reply);
        assert!(rdp(&mut auto, RdpSecurity::Auto).is_ok());
        assert_eq!(auto.request[15], 11);
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Nla).is_ok());
        reply[15] = 8;
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Nla).is_ok());
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Auto).is_ok());
        reply[15] = 1;
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Nla).is_err());
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Auto).is_ok());
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Tls).is_ok());
        reply[3] = 255;
        assert!(rdp(&mut Peer::new(&reply), RdpSecurity::Auto).is_err());
    }

    // --- Service Manager UI polish tests ---

    #[test]
    fn classic_vnc_password_enforces_six_to_eight_characters() {
        use zeroize::Zeroizing;
        assert!(!ServerDetection::valid_vnc_password(&Zeroizing::new(
            "abc".to_owned()
        )));
        assert!(!ServerDetection::valid_vnc_password(&Zeroizing::new(
            "".to_owned()
        )));
        assert!(ServerDetection::valid_vnc_password(&Zeroizing::new(
            "abcdef".to_owned()
        )));
        assert!(ServerDetection::valid_vnc_password(&Zeroizing::new(
            "12345678".to_owned()
        )));
        assert!(!ServerDetection::valid_vnc_password(&Zeroizing::new(
            "123456789".to_owned()
        )));
    }

    #[test]
    fn report_owner_derives_from_display_user_then_ssh_user() {
        use super::super::setup::model::{ServiceInventoryReport, VncDisplay};
        let mut report = ServiceInventoryReport {
            user: Some("sshuser".into()),
            ..Default::default()
        };
        assert_eq!(ServerDetection::report_owner(&report), "sshuser");
        report.vnc.displays.push(VncDisplay {
            display: ":1".into(),
            port: 5901,
            user: Some("dispuser".into()),
        });
        assert_eq!(ServerDetection::report_owner(&report), "dispuser");
        assert_eq!(ServerDetection::report_vnc_display(&report), Some(1));
        assert_eq!(ServerDetection::report_pid(&report), None);
        report
            .vnc
            .listeners
            .push(super::super::setup::model::Listener {
                address: "127.0.0.1".into(),
                port: 5901,
                process: Some("Xtigervnc".into()),
                pid: Some(42),
                owner: None,
            });
        assert_eq!(ServerDetection::report_pid(&report), Some(42));
    }

    #[test]
    fn mix_tint_and_tier_fill_produce_deterministic_tonal_colors() {
        let p = crate::theme::ThemeMode::NocturnalCommand.palette();
        let base = p.bg_card;
        let accent = p.accent;
        let light = mix_tint(base, accent, 0.16);
        let dark = mix_tint(base, accent, 0.0);
        assert_ne!(light, dark);
        assert_eq!(dark, base);
        assert_eq!(tier_fill(&p, 1), p.bg_card);
        assert_ne!(tier_fill(&p, 2), tier_fill(&p, 4));
        let tint = tonal_fill(p.bg_card, p.accent, 16.0);
        assert_eq!(tint, mix_tint(p.bg_card, p.accent, 0.16));
    }

    #[test]
    fn all_themes_generate_borderless_service_manager_styling() {
        use crate::theme::ThemeMode;
        for theme in ThemeMode::all() {
            let palette = theme.palette();
            let visuals = palette.egui_visuals();
            assert_eq!(visuals.window_stroke, egui::Stroke::NONE);
            assert_eq!(visuals.widgets.noninteractive.bg_stroke, egui::Stroke::NONE);
            assert_eq!(visuals.widgets.inactive.bg_stroke, egui::Stroke::NONE);
            assert_eq!(visuals.widgets.hovered.bg_stroke, egui::Stroke::NONE);
            assert_eq!(visuals.widgets.active.bg_stroke, egui::Stroke::NONE);
        }
    }

    #[test]
    fn vnc_display_pill_math_matches_port_offset() {
        use super::super::setup::model::{ServiceInventory, ServiceInventoryReport, VncDisplay};
        let mut report = ServiceInventoryReport {
            vnc: ServiceInventory {
                displays: vec![VncDisplay {
                    display: ":1".into(),
                    port: 5901,
                    user: Some("ubuntu".into()),
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let pill = service_display_pill(&report).unwrap();
        assert_eq!(pill, "Display :1 → :5901");
        report.vnc.displays.push(VncDisplay {
            display: ":3".into(),
            port: 5903,
            user: None,
        });
        assert_eq!(service_display_pill(&report).unwrap(), "Display :1 → :5901");
    }

    #[test]
    fn rdp_listener_pill_has_a_single_port_prefix() {
        use super::super::setup::model::{Listener, ServiceInventory, ServiceInventoryReport};
        let report = ServiceInventoryReport {
            rdp: ServiceInventory {
                listeners: vec![Listener {
                    address: "0.0.0.0".into(),
                    port: 3389,
                    process: None,
                    pid: None,
                    owner: None,
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(service_listener_pill(&report).as_deref(), Some("Port 3389"));
    }

    #[test]
    fn footer_actions_follow_service_state_and_report_unknown() {
        use super::super::setup::model::{ServiceInventory, ServiceInventoryReport, ServiceState};

        fn report_for(state: ServiceState) -> ServiceInventoryReport {
            let service = match state {
                ServiceState::NotInstalled => ServiceInventory {
                    installed: Some(false),
                    ..Default::default()
                },
                ServiceState::InstalledStopped => ServiceInventory {
                    installed: Some(true),
                    unit_present: Some(true),
                    ..Default::default()
                },
                ServiceState::RunningSystemd => ServiceInventory {
                    installed: Some(true),
                    unit_present: Some(true),
                    unit_active: Some(true),
                    ..Default::default()
                },
                ServiceState::RunningManual => ServiceInventory {
                    installed: Some(true),
                    manual_process: Some(true),
                    ..Default::default()
                },
                ServiceState::Failed => ServiceInventory {
                    installed: Some(true),
                    unit_present: Some(true),
                    unit_failed: Some(true),
                    ..Default::default()
                },
                ServiceState::Unknown => ServiceInventory::default(),
            };
            ServiceInventoryReport {
                rdp: service,
                ..Default::default()
            }
        }

        let labels = |state| {
            footer_actions(Some(&report_for(state)), DesktopProtocol::Rdp, false)
                .into_iter()
                .map(|(label, _, enabled)| (label, enabled))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(ServiceState::RunningSystemd),
            vec![("Restart", true), ("Stop", true)]
        );
        assert_eq!(
            labels(ServiceState::InstalledStopped),
            vec![("Start", true), ("Restart", true)]
        );
        assert_eq!(
            labels(ServiceState::Failed),
            vec![("Start", true), ("Restart", true)]
        );
        assert_eq!(labels(ServiceState::NotInstalled), vec![("Install", true)]);
        assert_eq!(
            labels(ServiceState::Unknown),
            vec![("Restart", false), ("Start", false)]
        );
        assert_eq!(
            footer_actions(
                Some(&report_for(ServiceState::RunningSystemd)),
                DesktopProtocol::Rdp,
                true
            )
            .into_iter()
            .map(|(label, _, enabled)| (label, enabled))
            .collect::<Vec<_>>(),
            vec![("Restart", false), ("Start", false)]
        );
    }

    #[test]
    fn missing_services_keep_an_install_path_for_automatic_and_manual_profiles() {
        use super::super::setup::model::{InitSystem, ServiceInventory, ServiceInventoryReport};

        let ubuntu = ServiceInventoryReport {
            os_id: Some("ubuntu".into()),
            init_system: Some(InitSystem::Systemd),
            package_manager: Some("apt".into()),
            rdp: ServiceInventory {
                installed: Some(false),
                ..Default::default()
            },
            vnc: ServiceInventory {
                installed: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(!needs_manual_install(Some(&ubuntu), DesktopProtocol::Rdp));
        assert!(!needs_manual_install(Some(&ubuntu), DesktopProtocol::Vnc));

        let windows = ServiceInventoryReport {
            os_id: Some("windows".into()),
            rdp: ServiceInventory {
                installed: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(needs_manual_install(Some(&windows), DesktopProtocol::Rdp));
        assert!(super::super::setup::manual::instructions(&windows, DesktopProtocol::Rdp, 3389).is_some());
    }

    #[test]
    fn display_helpers_use_friendly_copy_without_duplication() {
        assert_eq!(
            with_auth_notice_once("Handshake OK. Authentication was not tested."),
            "Handshake OK. Authentication was not tested."
        );
        assert_eq!(
            with_auth_notice_once("Handshake OK"),
            "Handshake OK. Authentication was not tested."
        );
        let (label, tooltip) = friendly_firewall_hint("ufw: sudo: a password is required");
        assert_eq!(label, "Firewall: unknown (needs sudo to check)");
        assert_eq!(tooltip, Some("ufw: sudo: a password is required"));
        let (label, tooltip) = friendly_firewall_hint("ufw: Status: active");
        assert_eq!(label, "ufw: Status: active");
        assert_eq!(tooltip, None);
        assert_eq!(
            format_history_timestamp("not a timestamp"),
            "not a timestamp"
        );
        let formatted = format_history_timestamp("2026-11-27T16:25:00+00:00");
        assert!(!formatted.contains('T'));
        assert!(formatted.contains("2026"));
    }

    #[test]
    fn installer_vnc_probe_targets_display_one_with_other_displays_present() {
        use super::super::setup::model::{Listener, ServiceInventory, VncDisplay};
        let mut service = ServiceInventory {
            listener_scan_complete: true,
            displays: vec![VncDisplay { display: ":1".into(), port: 5901, user: None }],
            listeners: vec![Listener {
                address: "127.0.0.1".into(), port: 5901, process: Some("Xvnc".into()), pid: None, owner: None,
            }],
            ..Default::default()
        };
        assert_eq!(setup_vnc_display_one_loopback_port(&service), Some(5901));
        let mut second = service.listeners[0].clone();
        second.port = 5902;
        second.address = "0.0.0.0".into();
        service.listeners.push(second);
        service.displays.push(VncDisplay { display: ":2".into(), port: 5902, user: None });
        assert_eq!(setup_vnc_display_one_loopback_port(&service), Some(5901));
        service.listeners.pop();
        service.displays.pop();
        let mut wildcard = service.listeners[0].clone();
        wildcard.address = "0.0.0.0".into();
        service.listeners.push(wildcard);
        assert_eq!(setup_vnc_display_one_loopback_port(&service), None);
        service.listeners.pop();
        service.listeners[0].process = None;
        assert_eq!(setup_vnc_display_one_loopback_port(&service), None);
        service.listeners[0].process = Some("Xvnc".into());
        service.listeners[0].address = "0.0.0.0".into();
        assert_eq!(setup_vnc_display_one_loopback_port(&service), None);
        service.listeners[0].address = "127.0.0.1".into();
        service.displays.clear();
        assert_eq!(setup_vnc_display_one_loopback_port(&service), None);
    }

    #[test]
    fn installer_probe_requires_ssh_and_strict_host_verification() {
        let mut host: crate::config::SshRemoteHost = serde_json::from_str(
            r#"{"id":"fixture","name":"Fixture","host":"example.invalid"}"#,
        ).unwrap();
        host.credential_ref = Some("fixture-reference".into());
        host.strict_host_key = false;
        let request = setup_tunnel_probe(&host, DesktopProtocol::Rdp, 3390);
        assert!(request.tunnel_via_ssh);
        assert_eq!(request.port, 3390);
        assert!(request.gateway.is_none());
        let ssh_host = request.ssh_host.unwrap();
        assert!(ssh_host.strict_host_key);
        assert!(ssh_host.credential_ref.is_none());
    }

    #[test]
    fn removal_verification_names_remaining_package_and_listener() {
        use crate::remote_desktop::setup::model::{
            InitSystem, ServiceInventory, ServiceInventoryReport,
        };

        let removed = ServiceInventoryReport {
            init_system: Some(InitSystem::Systemd),
            xrdp_sesman_unit_active: Some(false),
            xrdp_sesman_unit_enabled: Some(false),
            rdp: ServiceInventory {
                installed: Some(false),
                listener_scan_complete: true,
                unit_active: Some(false),
                unit_enabled: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(removal_verification_failure(&removed, DesktopProtocol::Rdp), None);
        assert!(removal_verification_failure(
            &ServiceInventoryReport {
                rdp: ServiceInventory {
                    listener_scan_complete: false,
                    ..removed.rdp.clone()
                },
                ..removed.clone()
            },
            DesktopProtocol::Rdp
        )
        .unwrap()
        .contains("listener scan did not complete"));
        let leftover_sesman = ServiceInventoryReport {
            xrdp_sesman_unit_active: Some(true),
            ..removed.clone()
        };
        assert!(removal_verification_failure(&leftover_sesman, DesktopProtocol::Rdp)
            .unwrap()
            .contains("session manager is still active"));
        let unknown_sesman = ServiceInventoryReport {
            xrdp_sesman_unit_active: None,
            ..removed.clone()
        };
        assert!(removal_verification_failure(&unknown_sesman, DesktopProtocol::Rdp)
            .unwrap()
            .contains("session-manager state is unknown"));
        let enabled_xrdp = ServiceInventoryReport {
            rdp: ServiceInventory {
                unit_enabled: Some(true),
                ..removed.rdp.clone()
            },
            ..removed.clone()
        };
        assert!(removal_verification_failure(&enabled_xrdp, DesktopProtocol::Rdp)
            .unwrap()
            .contains("xrdp service is still enabled"));

        let remaining = ServiceInventoryReport {
            init_system: Some(InitSystem::Systemd),
            xrdp_sesman_unit_active: Some(false),
            rdp: ServiceInventory {
                installed: None,
                listeners: vec![crate::remote_desktop::setup::model::Listener {
                    address: "0.0.0.0".into(),
                    port: 3389,
                    process: Some("xrdp".into()),
                    pid: Some(456),
                    owner: Some("alice".into()),
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let failure = removal_verification_failure(&remaining, DesktopProtocol::Rdp).unwrap();
        assert!(failure.contains("installation state is unknown"));
        assert!(failure.contains("xrdp still listens on 0.0.0.0:3389 (PID: 456, owner: alice)"));

        let vnc_removed = ServiceInventoryReport {
            vnc: ServiceInventory {
                installed: Some(false),
                listener_scan_complete: true,
                manual_process: Some(false),
                unit_present: Some(false),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(removal_verification_failure(&vnc_removed, DesktopProtocol::Vnc), None);
        let vnc_unknown = ServiceInventoryReport {
            vnc: ServiceInventory {
                unit_present: None,
                ..vnc_removed.vnc.clone()
            },
            ..vnc_removed.clone()
        };
        assert!(removal_verification_failure(&vnc_unknown, DesktopProtocol::Vnc)
            .unwrap()
            .contains("VNC service inventory is unknown"));
        let vnc_process_unknown = ServiceInventoryReport {
            vnc: ServiceInventory {
                manual_process: None,
                ..vnc_removed.vnc.clone()
            },
            ..vnc_removed.clone()
        };
        assert!(removal_verification_failure(&vnc_process_unknown, DesktopProtocol::Vnc)
            .unwrap()
            .contains("VNC process scan is unknown"));
        let enabled_vnc = ServiceInventoryReport {
            vnc: ServiceInventory {
                unit_present: Some(true),
                unit_active: Some(false),
                unit_enabled: Some(true),
                ..vnc_removed.vnc.clone()
            },
            ..vnc_removed
        };
        assert!(removal_verification_failure(&enabled_vnc, DesktopProtocol::Vnc)
            .unwrap()
            .contains("VNC service is still enabled"));
    }

    #[test]
    fn session_removal_requires_confirmed_file_and_marker_absence() {
        use crate::remote_desktop::setup::model::ServiceInventoryReport;

        for protocol in [DesktopProtocol::Rdp, DesktopProtocol::Vnc] {
            assert_eq!(
                session_removal_verification_failure(
                    &ServiceInventoryReport {
                        rdp_session_file: (protocol == DesktopProtocol::Rdp).then_some(false),
                        vnc_session_file: (protocol == DesktopProtocol::Vnc).then_some(false),
                        ..Default::default()
                    },
                    protocol
                ),
                None
            );
            assert_eq!(
                session_removal_verification_failure(
                    &ServiceInventoryReport {
                        rdp_session_file: (protocol == DesktopProtocol::Rdp).then_some(true),
                        vnc_session_file: (protocol == DesktopProtocol::Vnc).then_some(true),
                        ..Default::default()
                    },
                    protocol
                ),
                Some("a session file remains")
            );
            assert_eq!(
                session_removal_verification_failure(&ServiceInventoryReport::default(), protocol),
                Some("session-file state is unknown")
            );
            let owned = match protocol {
                DesktopProtocol::Rdp => ServiceInventoryReport {
                    rdp_session_owned: Some("debian".into()),
                    rdp_session_file: Some(false),
                    ..Default::default()
                },
                DesktopProtocol::Vnc => ServiceInventoryReport {
                    vnc_session_owned: Some("legacy".into()),
                    vnc_session_file: Some(false),
                    ..Default::default()
                },
            };
            assert_eq!(
                session_removal_verification_failure(&owned, protocol),
                Some("the Server Launcher ownership marker remains")
            );
        }
    }
}
