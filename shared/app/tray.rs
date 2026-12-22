//! Keep the main application and its workers alive while the window is hidden.
use eframe::egui::{Context, ViewportCommand};
use std::sync::mpsc::Receiver;
#[cfg(not(test))]
use std::sync::mpsc;
use tray_icon::TrayIcon;
#[cfg(not(test))]
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    Icon, MouseButton, TrayIconBuilder, TrayIconEvent,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Show,
    Exit,
}

#[derive(Default)]
pub(super) struct State {
    attempted: bool,
    native_wayland: bool,
    icon: Option<TrayIcon>,
    events: Option<Receiver<Action>>,
    pub(super) hidden: bool,
}

impl State {
    pub(super) fn initialize(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if self.attempted {
            return;
        }
        self.attempted = true;
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        self.native_wayland = frame.window_handle().is_ok_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Wayland(_)));
        #[cfg(test)]
        { let _ = ctx; return; }
        #[cfg(not(test))]
        {
            match create() {
                Ok(icon) => {
                    let (send, receive) = mpsc::channel();
                    let clicks = send.clone();
                    let wake = ctx.clone();
                    TrayIconEvent::set_event_handler(Some(move |event| {
                        if matches!(event, TrayIconEvent::Click { button: MouseButton::Left, .. } | TrayIconEvent::DoubleClick { .. }) {
                            let _ = clicks.send(Action::Show);
                            wake.request_repaint_of(eframe::egui::ViewportId::ROOT);
                        }
                    }));
                    let wake = ctx.clone();
                    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
                        let action = match event.id().as_ref() {
                            "launcher-show" => Action::Show,
                            "launcher-exit" => Action::Exit,
                            _ => return,
                        };
                        let _ = send.send(action);
                        wake.request_repaint_of(eframe::egui::ViewportId::ROOT);
                    }));
                    self.icon = Some(icon);
                    self.events = Some(receive);
                }
                Err(error) => crate::launcher_logs::record(
                    crate::launcher_logs::Level::Warn, crate::launcher_logs::Source::Launcher,
                    None, format!("System tray unavailable: {error}"),
                ),
            }
        }
    }

    pub(super) fn next(&self) -> Option<Action> {
        self.events.as_ref()?.try_recv().ok()
    }

    pub(super) fn hide(&mut self, ctx: &Context) {
        self.hidden = true;
        if self.icon.is_some() && !self.native_wayland {
            // Hide only the main window without minimizing its other viewports.
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        } else {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }

    pub(super) fn show(&mut self, ctx: &Context) {
        self.hidden = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    pub(super) fn available(&self) -> bool {
        self.icon.is_some()
    }
}

#[cfg(not(test))]
fn create() -> Result<TrayIcon, Box<dyn std::error::Error>> {
    let image = crate::icons::tray_icon().ok_or("Missing launcher icon")?;
    let icon = Icon::from_rgba(image.rgba, image.width, image.height)?;
    let show = MenuItem::with_id("launcher-show", "Show Server Launcher", true, None);
    let exit = MenuItem::with_id("launcher-exit", "Exit Server Launcher", true, None);
    let menu = Menu::with_items(&[&show, &PredefinedMenuItem::separator(), &exit])?;
    Ok(TrayIconBuilder::new().with_icon(icon).with_menu(Box::new(menu))
        .with_tooltip("Server Launcher").build()?)
}
