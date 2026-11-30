use super::BuddyApp;
use eframe::egui::Ui;

impl BuddyApp {
    pub(super) fn compact_overlay(&mut self, ui: &mut Ui) {
        if let Some(command) = crate::overlay_dashboard::show_widget(
            ui,
            self.snapshot.as_deref(),
            &mut self.icons,
            &self.chat_text,
            self.interactive,
            true,
            &mut self.prefs.shop_expanded,
        ) {
            self.send(command);
        }
    }
}
