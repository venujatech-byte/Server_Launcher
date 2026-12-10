//! Draws Compose services and reports status failures.

use super::{page, review::service_rows, Review, Ui};

pub(super) fn render(ui: &mut Ui, review: &Review) {
    if let Some(error) = &review.status_error {
        ui.colored_label(page::theme(ui).warning, error);
    }
    if review.services.is_empty() {
        ui.label("The config has no available service definitions.");
    } else {
        service_rows(ui, &review.services);
    }
}
