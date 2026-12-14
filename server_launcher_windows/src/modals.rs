use crate::remote_desktop::profile::DEFAULT_VNC_PORT;
use crate::commands::CommandModalState;
use crate::config::{
    CustomAction, CustomLink, CustomScript, SavedCommand, ServerConfig, SshRemoteHost,
};
use crate::remote_desktop::ui_kit as kit;
use crate::scripts::ScriptModalState;
use crate::systemd::NewServiceDefinition;
use crate::theme::CompactTooltip as _;
use crate::theme::ThemePalette;
use egui::{Color32, Context, Key, RichText, Rounding, Stroke, Window};
use std::collections::HashMap;

include!("../../shared/modals/server_templates.rs");

include!("../../shared/modals/server_state.rs");

include!("../../shared/modals/chrome.rs");

include!("../../shared/modals/server_editor.rs");

include!("../../shared/modals/server_fields.rs");

include!("modals/command_palette.rs");

include!("../../shared/modals/host_state.rs");

include!("../../shared/modals/ssh_host.rs");

include!("../../shared/modals/close_confirmation.rs");

// ═════════════════════════════════════════════════════════════════════════════
// SCRIPT MODAL (Create / Edit Custom Script)
// ═════════════════════════════════════════════════════════════════════════════
include!("modals/script_editor.rs");

include!("../../shared/modals/saved_command.rs");
include!("../../shared/modals/new_service.rs");

include!("modals/remote_server_start.rs");

include!("../../shared/modals/sudo.rs");

include!("../../shared/modals/remote_reboot.rs");
include!("../../shared/modals/remote_shutdown.rs");

include!("../../shared/modals/tests.rs");
