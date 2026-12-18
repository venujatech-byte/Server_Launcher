#[allow(dead_code)]
pub enum ModalAction {
    SaveServer(ServerConfig, Option<String>),
    DeleteServer(String),
    SaveSshHost(
        crate::config::SshRemoteHost,
        Option<String>,
        crate::remote_desktop::credentials::StagedCredentials,
    ),
    #[cfg(target_os = "linux")]
    SaveProtectedSshHost(crate::config::SshRemoteHost, Option<String>, [zeroize::Zeroizing<String>; 3]),
    DeleteSshHost(String),
    #[cfg(target_os = "linux")]
    RevealSavedPassword(String, Option<crate::remote_desktop::credentials::DesktopProtocol>),
    OpenSavedDesktop {
        target: crate::config::SshRemoteHost,
        protocol: crate::remote_desktop::credentials::DesktopProtocol,
        verified_listener: Option<(u16, bool)>,
    },
    NotifyError(String),
    ExecutePaletteAction(PaletteAction),
    None,
}

#[derive(Clone, Debug)]
pub enum PaletteAction {
    StartServer(String),
    StopServer(String),
    RestartServer(String),
    SelectTab(String),
    RunAction { key: String, command: String },
    OpenLink(String),
    StartGroup(String),
    StopGroup(String),
    StartAll,
    StopAll,
    SetTheme(String),
    ToggleAppAutostart,
    ToggleServerAutostart(String),
    OpenRemoteDesktop(String, crate::remote_desktop::credentials::DesktopProtocol),
}

#[derive(Default)]
pub struct CommandPaletteState {
    pub open: bool,
    pub query: String,
    pub selected_idx: usize,
}

pub(crate) const MODAL_BACKDROP_TINT: Color32 = Color32::from_black_alpha(185);

pub(crate) fn modal_backdrop(ctx: &Context, dialog_id: egui::Id) -> egui::Response {
    let screen = ctx.screen_rect();
    egui::Area::new(dialog_id.with("backdrop"))
        .fixed_pos(screen.min)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter().rect_filled(rect, Rounding::ZERO, MODAL_BACKDROP_TINT);
            response
        })
        .inner
}

pub fn render_modal_titlebar(ui: &mut egui::Ui, title: &str, is_open: &mut bool) {
    // In every popup dialog, ensure inputs have clean light grey text and clearly visible hint text
    ui.visuals_mut().override_text_color = Some(Color32::from_rgb(215, 220, 230));
    ui.visuals_mut().widgets.inactive.fg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgb(205, 210, 220));
    ui.visuals_mut().widgets.hovered.fg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgb(230, 235, 245));
    ui.visuals_mut().widgets.active.fg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgb(240, 242, 250));
    ui.visuals_mut().widgets.noninteractive.fg_stroke =
        Stroke::new(1.0_f32, Color32::from_rgb(205, 210, 220));
    ui.visuals_mut().widgets.noninteractive.weak_bg_fill = Color32::from_rgb(180, 185, 195);
    ui.visuals_mut().text_cursor.stroke = Stroke::new(1.0_f32, Color32::from_rgb(205, 210, 220));
    ui.visuals_mut().extreme_bg_color = Color32::from_rgb(22, 25, 35);

    let titlebar_height = 28.0;
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), titlebar_height),
        egui::Sense::drag(),
    );

    // Draggable window support using layer offset
    if resp.dragged() {
        let delta = resp.drag_delta();
        let layer_id = ui.layer_id();
        let offset_id = layer_id.id.with("modal_drag_offset");
        let current_offset = ui
            .data(|d| d.get_temp::<egui::Vec2>(offset_id))
            .unwrap_or_default();
        let new_offset = current_offset + delta;
        ui.data_mut(|d| d.insert_temp(offset_id, new_offset));
        ui.ctx().request_repaint();
    }

    let painter = ui.painter();

    // 1. Left side: glowing teal/green dot + "SERVER LAUNCHER"
    let dot_center = egui::pos2(rect.min.x + 14.0, rect.center().y);
    painter.circle_filled(dot_center, 3.5, Color32::from_rgb(0, 210, 160));
    painter.text(
        egui::pos2(rect.min.x + 24.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        "SERVER LAUNCHER",
        egui::FontId::monospace(10.0),
        Color32::from_rgb(113, 118, 134),
    );

    // 2. Center: Modal title
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        title,
        egui::FontId::proportional(13.0),
        Color32::from_rgb(220, 224, 235),
    );

    // 3. Right side: [] and X buttons
    let btn_w = 28.0;
    let btn_h = 22.0;
    let close_rect = egui::Rect::from_min_size(
        egui::pos2(rect.max.x - btn_w - 6.0, rect.center().y - btn_h / 2.0),
        egui::vec2(btn_w, btn_h),
    );
    let square_rect = egui::Rect::from_min_size(
        egui::pos2(
            close_rect.min.x - btn_w - 2.0,
            rect.center().y - btn_h / 2.0,
        ),
        egui::vec2(btn_w, btn_h),
    );

    let square_resp = ui.interact(
        square_rect,
        ui.id().with("modal_square_btn"),
        egui::Sense::click(),
    );
    if square_resp.hovered() {
        painter.rect_filled(
            square_rect,
            Rounding::same(4.0),
            Color32::from_rgba_unmultiplied(255, 255, 255, 18),
        );
    }
    let sq_center = square_rect.center();
    let sq_icon_rect = egui::Rect::from_center_size(sq_center, egui::vec2(8.5, 8.5));
    painter.rect_stroke(
        sq_icon_rect,
        Rounding::ZERO,
        Stroke::new(
            1.1_f32,
            if square_resp.hovered() {
                Color32::from_rgb(220, 224, 235)
            } else {
                Color32::from_rgb(140, 146, 162)
            },
        ),
    );

    let close_resp = ui.interact(
        close_rect,
        ui.id().with("modal_close_btn"),
        egui::Sense::click(),
    );
    if close_resp.hovered() {
        painter.rect_filled(
            close_rect,
            Rounding::same(4.0),
            Color32::from_rgb(220, 53, 69),
        );
    }
    let cl_center = close_rect.center();
    let d = 4.0;
    let cl_stroke = Stroke::new(
        1.2_f32,
        if close_resp.hovered() {
            Color32::WHITE
        } else {
            Color32::from_rgb(140, 146, 162)
        },
    );
    painter.line_segment(
        [
            egui::pos2(cl_center.x - d, cl_center.y - d),
            egui::pos2(cl_center.x + d, cl_center.y + d),
        ],
        cl_stroke,
    );
    painter.line_segment(
        [
            egui::pos2(cl_center.x + d, cl_center.y - d),
            egui::pos2(cl_center.x - d, cl_center.y + d),
        ],
        cl_stroke,
    );

    if close_resp.clicked() {
        *is_open = false;
    }
}
