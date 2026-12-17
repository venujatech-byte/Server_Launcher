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
