use super::{BuddyApp, MUTED, tr};
use crate::{overlay_dashboard, phosphor::glyph};
use eframe::egui::{self, RichText, Ui};

impl BuddyApp {
    pub(super) fn overlay_size_button(&mut self, ui: &mut Ui) {
        let (icon, label) = if self.prefs.compact {
            ("arrows-out", tr(ui, "Expand overlay", "Развернуть оверлей"))
        } else {
            ("arrows-in", tr(ui, "Compact overlay", "Компактный оверлей"))
        };
        if ui.small_button(glyph(icon)).on_hover_text(label).clicked() {
            self.prefs.compact = !self.prefs.compact;
            self.overlay_controls = false;
            ui.ctx().request_discard("Overlay size changed");
            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        }
    }

    pub(super) fn compact_overlay(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
        let snapshot = self.snapshot.clone();
        let active = snapshot.as_ref().filter(|s| s.live_match_id.is_some());
        ui.horizontal(|ui| {
            for (label, value, tint, help) in [
                (
                    "GPM",
                    active.and_then(|s| s.metrics.gpm.or(s.farm.gpm)),
                    overlay_dashboard::GOLD,
                    tr(ui, "Gold per minute", "Золото в минуту"),
                ),
                (
                    "XPM",
                    active.and_then(|s| s.metrics.xpm),
                    overlay_dashboard::MINT,
                    tr(ui, "Experience per minute", "Опыт в минуту"),
                ),
            ] {
                let number = value.map_or_else(|| "—".into(), |v| format!("{v:.0}"));
                ui.label(
                    RichText::new(format!("{label} {number}"))
                        .monospace()
                        .size(11.5)
                        .color(tint),
                )
                .on_hover_text(help);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.interactive {
                    self.overlay_size_button(ui);
                } else {
                    ui.label(RichText::new("Alt+I").size(10.0).color(MUTED));
                }
            });
        });
        if let Some(snapshot) = active
            && let Some(raw) = snapshot.live.as_ref()
        {
            let hero = raw["hero"]["name"]
                .as_str()
                .unwrap_or("")
                .trim_start_matches("npc_dota_hero_");
            let plan = snapshot
                .overlay_plan
                .as_ref()
                .filter(|p| p.hero.trim_start_matches("npc_dota_hero_") == hero);
            if let Some(command) = overlay_dashboard::compact_purchases(
                ui,
                snapshot,
                plan,
                &mut self.icons,
                &self.chat_text,
                self.interactive,
            ) {
                self.send(command);
            }
            overlay_dashboard::show_compact_readiness(
                ui,
                snapshot,
                raw,
                &mut self.icons,
                &self.chat_text,
            );
        } else {
            ui.small(match snapshot.as_deref() {
                None => tr(ui, "Connecting…", "Подключение…"),
                Some(s) if !s.health.recording => {
                    tr(ui, "Recording paused", "Запись приостановлена")
                }
                _ => tr(ui, "Waiting for a match", "Ожидание матча"),
            });
        }
    }
}
