// egui sees only mask characters, so its text history never contains the passphrase.
use std::ops::Range;
use zeroize::{Zeroize, Zeroizing};

#[derive(Default)]
pub(super) struct SecretField {
    secret: Zeroizing<String>,
    mask: String,
    digits_only: bool,
}

impl SecretField {
    pub(super) fn secret(&self) -> &str {
        &self.secret
    }

    pub(super) fn clear(&mut self) {
        self.secret.zeroize();
        self.mask.clear();
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, id: &str, hint: &str) -> egui::Response {
        self.digits_only = false;
        self.show_limited(ui, id, hint, 256)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn show_pin(&mut self, ui: &mut egui::Ui, id: &str, hint: &str) -> egui::Response {
        self.digits_only = true;
        self.show_limited(ui, id, hint, 4)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn valid_pin(&self) -> bool {
        self.secret.len() == 4 && self.secret.bytes().all(|b| b.is_ascii_digit())
    }

    fn show_limited(&mut self, ui: &mut egui::Ui, id: &str, hint: &str, limit: usize) -> egui::Response {
        let mut out = egui::TextEdit::singleline(self)
            .id_salt(id)
            .password(true)
            .char_limit(limit)
            .hint_text(egui::RichText::new(hint).color(ui.visuals().weak_text_color()))
            .margin(egui::Margin::symmetric(10.0, 8.0))
            .desired_width(ui.available_width())
            .show(ui);
        out.state.clear_undoer();
        out.state.store(ui.ctx(), out.response.id);
        out.response
    }

    fn byte_at(&self, index: usize) -> usize {
        self.secret.char_indices().nth(index).map_or(self.secret.len(), |(at, _)| at)
    }

    fn edit(&mut self, chars: Range<usize>, insert: &str, count: usize) {
        let start = self.byte_at(chars.start);
        let end = self.byte_at(chars.end);
        let mut value = Zeroizing::new(String::with_capacity(self.secret.len() - (end - start) + insert.len()));
        value.push_str(&self.secret[..start]);
        value.push_str(insert);
        value.push_str(&self.secret[end..]);
        self.secret = value; // Drops and wipes the old allocation even after a deletion.
        self.mask.replace_range(chars, &"*".repeat(count));
    }
}

impl egui::TextBuffer for SecretField {
    fn is_mutable(&self) -> bool { true }
    fn as_str(&self) -> &str { &self.mask }

    fn insert_text(&mut self, text: &str, at: usize) -> usize {
        if text.chars().any(char::is_control) || (self.digits_only && !text.bytes().all(|b| b.is_ascii_digit())) {
            return 0;
        }
        let at = at.min(self.mask.len());
        let count = text.chars().count();
        self.edit(at..at, text, count);
        count
    }

    fn delete_char_range(&mut self, chars: Range<usize>) {
        let start = chars.start.min(self.mask.len());
        let end = chars.end.min(self.mask.len()).max(start);
        if start != end {
            self.edit(start..end, "", 0);
        }
    }

    // Undo history intentionally contains only masks; never restore them as a password.
    fn replace_with(&mut self, _: &str) {}
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn pin_accepts_leading_zero_and_ascii_digits_only() {
    use egui::TextBuffer;
    let mut input = SecretField { digits_only: true, ..Default::default() };
    assert_eq!(input.insert_text("a123", 0), 0);
    assert_eq!(input.insert_text("0123", 0), 4);
    assert!(input.valid_pin());
    assert_eq!(input.as_str(), "****");
    input.clear();
    assert!(!input.valid_pin());
}

#[cfg(test)]
#[test]
fn masked_text_buffer_keeps_unicode_edits_separate_from_display() {
    use egui::TextBuffer;
    let mut input = SecretField::default();
    input.insert_text("h🍵é", 0);
    assert_eq!(input.as_str(), "***");
    input.delete_char_range(1..2);
    input.replace_with("***");
    assert_eq!(input.secret(), "hé");
    input.clear();
    assert!(input.as_str().is_empty());
    assert!(input.secret().is_empty());
}
