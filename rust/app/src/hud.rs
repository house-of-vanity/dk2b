//! Compact game-first presentation shared by desktop and external overlay.
use crate::{
    chat_text::ChatText,
    i18n::{diagnostic, lang, tr},
    icons::Icons,
    model::{Health, now_ms},
    overlay_tooltip::Hover as _,
};
use eframe::egui::{self, Align2, Color32, FontId, RichText};
use serde_json::Value;

pub const GREEN: Color32 = Color32::from_rgb(111, 222, 172);
const GOLD: Color32 = Color32::from_rgb(239, 197, 105);
const MUTED: Color32 = Color32::from_rgb(149, 166, 184);
pub use dota_review::hud::tint;
pub(crate) use dota_review::hud::{ability_slots, kda, portrait, review_packet};
use dota_review::hud::{archive_slots, bars, combat_stats, effects, num, respawn};
pub fn game_clock(v: &Value) -> String {
    let Some(time) = v.pointer("/map/clock_time").and_then(Value::as_i64) else {
        return "—:—".into();
    };
    format!(
        "{}{:02}:{:02}",
        if time < 0 { "−" } else { "" },
        time.unsigned_abs() / 60,
        time.unsigned_abs() % 60
    )
}

/// Compact summary shared by the live desktop and the selected archive packet.
pub fn packet(
    ui: &mut egui::Ui,
    v: &Value,
    health: Option<&Health>,
    icons: &mut Icons,
    knowledge: &ChatText,
    focus: f32,
) {
    let width = ui.available_width();
    ui.scope(|ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing = egui::vec2(3., 1.);
        ui.spacing_mut().interact_size.y = 13.;
        let inline_slots = width >= 490.;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width((width * 0.25).clamp(115., 210.));
                hero_vitals(ui, v, icons, knowledge, focus);
            });
            ui.vertical(|ui| {
                if inline_slots {
                    ui.set_width((width * 0.32).clamp(156., 310.));
                }
                player_stats(ui, v, focus);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} : {}",
                            num(v, "/map/radiant_score"),
                            num(v, "/map/dire_score")
                        ))
                        .size(10.0),
                    )
                    .hud_hover(tr(ui, "Radiant : Dire"));
                    footer(ui, v, health);
                    respawn(ui, v);
                    effects(ui, v);
                });
            });
            if inline_slots {
                ui.vertical(|ui| archive_slots(ui, v, icons, knowledge, focus, false));
            }
        });
        if !inline_slots {
            archive_slots(ui, v, icons, knowledge, focus, false);
        }
    });
}

fn hero_vitals(ui: &mut egui::Ui, v: &Value, icons: &mut Icons, knowledge: &ChatText, focus: f32) {
    let hero = v["hero"]["name"]
        .as_str()
        .unwrap_or("")
        .trim_start_matches("npc_dota_hero_");
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            portrait(
                ui,
                icons,
                knowledge,
                hero,
                egui::vec2(34., 23.) * egui::lerp(1.0..=0.86, focus),
                1.,
                v,
            );
            ui.label(
                RichText::new(format!("{} {}", tr(ui, "Lv"), num(v, "/hero/level")))
                    .color(GOLD)
                    .size(10.0),
            );
        });
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            let name = crate::history_row::hero_name(hero, knowledge, lang(ui));
            let title =
                ui.add(egui::Label::new(RichText::new(name).strong().size(13.0)).truncate());
            knowledge.attach_tooltip(&title, title.rect, "heroes", hero, None);
            bars(ui, v, 1.0, egui::lerp(12.0..=11.0, focus));
        });
    });
}

fn player_stats(ui: &mut egui::Ui, v: &Value, focus: f32) {
    let cell_width = (ui.available_width() - 3.0 * ui.spacing().item_spacing.x) / 4.0;
    ui.horizontal(|ui| {
        for (label, value, color) in combat_stats(v, lang(ui)) {
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(cell_width, egui::lerp(26.0..=24.0, focus)),
                egui::Sense::hover(),
            );
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 4.0, tint([28, 42, 57], 0.8));
            let origin = rect.min + egui::vec2(2.0, 1.0);
            painter.text(
                origin,
                Align2::LEFT_TOP,
                label,
                FontId::proportional(9.0),
                MUTED,
            );
            painter.text(
                egui::pos2(origin.x, rect.bottom()),
                Align2::LEFT_BOTTOM,
                value,
                FontId::proportional(egui::lerp(12.0..=11.0, focus)),
                color,
            );
        }
    });
}

fn footer(ui: &mut egui::Ui, v: &Value, health: Option<&Health>) {
    let age = health
        .and_then(|h| h.last_received)
        .map(|t| (now_ms() - t).max(0) / 1000);
    let (label, color) = if health.is_none() {
        (tr(ui, "ARCHIVE").into(), MUTED)
    } else if age.is_some_and(|a| a >= 20) {
        (format!("GSI {}{}", age.unwrap_or(0), tr(ui, "s")), GOLD)
    } else if health.is_some_and(|h| h.recording) {
        (tr(ui, "● REC").into(), GREEN)
    } else {
        (tr(ui, "● PAUSE").into(), GOLD)
    };
    ui.label(RichText::new(label).color(color).size(10.0))
        .hud_hover(
            health
                .map(|h| diagnostic(lang(ui), &h.message))
                .unwrap_or_default(),
        );
    if v.pointer("/map/paused").and_then(Value::as_bool) == Some(true) {
        ui.label(RichText::new(tr(ui, "PAUSED")).color(GOLD).size(10.0));
    }
    if let Some(bb) = v
        .pointer("/hero/buyback_cost")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
    {
        let cd = v
            .pointer("/hero/buyback_cooldown")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        ui.label(
            RichText::new(if cd > 0 {
                format!("{} {cd}{}", tr(ui, "BB"), tr(ui, "s"))
            } else {
                format!("{} {bb}{}", tr(ui, "BB"), tr(ui, "g"))
            })
            .color(MUTED)
            .size(10.0),
        )
        .hud_hover(tr(ui, "Buyback cost / remaining cooldown"));
    }
    ui.label(
        RichText::new(format!("{} {}", tr(ui, "XPM"), num(v, "/player/xpm")))
            .color(MUTED)
            .size(10.0),
    );
}
