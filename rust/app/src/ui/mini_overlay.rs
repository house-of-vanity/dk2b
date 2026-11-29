use super::{BuddyApp, tr};
use crate::phosphor::glyph;
use eframe::egui::{self, Ui};

impl BuddyApp {
    pub(super) fn overlay_size_button(&mut self, ui: &mut Ui) {
        let (icon, label) = if self.prefs.compact {
            ("arrows-out", tr(ui, "Expand overlay"))
        } else {
            ("arrows-in", tr(ui, "Compact overlay"))
        };
        if ui.small_button(glyph(icon)).on_hover_text(label).clicked() {
            self.prefs.compact = !self.prefs.compact;
            self.overlay_controls = false;
            ui.ctx().request_discard("Overlay size changed");
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    pub(super) fn compact_overlay(&mut self, ui: &mut Ui) {
        self.overlay_content(ui);
    }
}
