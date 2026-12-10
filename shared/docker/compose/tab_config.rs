//! Draws the redacted Compose configuration and its resource counts.

use super::{chip, page, Review, RichText, Ui};

pub(super) fn render(ui: &mut Ui, review: &Review) {
    ui.horizontal_wrapped(|ui| {
        for (name, count) in ["Services", "Images", "Volumes", "Networks"]
            .into_iter()
            .zip(review.summary)
        {
            if let Some(count) = count {
                chip(ui, &format!("{name} {count}"), page::theme(ui).text_muted);
            }
        }
    });
    ui.label(
        RichText::new(
            "Redacted config summary · variables are not interpolated",
        )
        .color(page::theme(ui).text_muted),
    );
    page::code(ui, &review.config);
}
