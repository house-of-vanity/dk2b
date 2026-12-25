use crate::{
    i18n::{Language, lang, tr},
    icons::{Catalog, Icons},
};
use egui::{self, Align2, Color32, FontId, RichText, Stroke};
use serde_json::Value;
pub const GREEN: Color32 = Color32::from_rgb(111, 222, 172);
const BLUE: Color32 = Color32::from_rgb(102, 171, 255);
const GOLD: Color32 = Color32::from_rgb(239, 197, 105);
const MUTED: Color32 = Color32::from_rgb(149, 166, 184);
pub fn hero_name(hero: &str, catalog: &dyn Catalog, language: Language) -> String {
    let key = hero.trim_start_matches("npc_dota_hero_");
    catalog
        .definition("heroes", key)
        .and_then(|d| d["localized_name"].as_str().map(str::to_owned))
        .unwrap_or_else(|| {
            if key.is_empty() || key == "base" {
                language.text("Hero selection").into()
            } else {
                crate::hero_title(key)
            }
        })
}
pub fn tint(rgb: [u8; 3], opacity: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        rgb[0],
        rgb[1],
        rgb[2],
        (255.0 * opacity.clamp(0.0, 1.0)) as u8,
    )
}
pub fn num(v: &Value, path: &str) -> String {
    let t = match v.pointer(path) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    if t.is_empty() { "—".into() } else { t }
}
/// Larger desktop card for both current and archived game reviews; tactical HUD
/// widgets keep their existing compact geometry and readiness semantics.
pub fn review_packet(
    ui: &mut egui::Ui,
    v: &Value,
    icons: &mut dyn Icons,
    knowledge: &dyn Catalog,
    _archive: bool,
) {
    let hero = v["hero"]["name"]
        .as_str()
        .unwrap_or("")
        .trim_start_matches("npc_dota_hero_");
    ui.horizontal_top(|ui| {
        portrait(ui, icons, knowledge, hero, egui::vec2(60., 40.), 1., v);
        ui.vertical(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(hero_name(hero, knowledge, lang(ui)))
                        .size(17.)
                        .strong(),
                );
                ui.label(
                    RichText::new(format!("{} {}", tr(ui, "Lv"), num(v, "/hero/level")))
                        .color(GOLD),
                );
                respawn(ui, v);
                effects(ui, v);
                if v.pointer("/map/paused").and_then(Value::as_bool) == Some(true) {
                    ui.label(RichText::new(tr(ui, "PAUSED")).color(GOLD));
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
                        .color(GOLD),
                    )
                    .on_hover_text(tr(ui, "Buyback cost / remaining cooldown"));
                }
            });
            bars(ui, v, 1., 15.);
        });
    });
    ui.add_space(2.);
    let label_width = ui.available_width();
    let mut stats = combat_stats(v, lang(ui)).to_vec();
    stats.push((tr(ui, "XPM"), num(v, "/player/xpm"), Color32::WHITE));
    let cols = if label_width >= 420. { 5 } else { 3 };
    for row in stats.chunks(cols) {
        ui.horizontal(|ui| {
            let width =
                (label_width - (cols - 1) as f32 * ui.spacing().item_spacing.x) / cols as f32;
            for (label, value, color) in row {
                let (r, _) = ui.allocate_exact_size(egui::vec2(width, 32.), egui::Sense::hover());
                let p = ui.painter_at(r);
                p.rect_filled(r, 3., Color32::from_rgb(46, 37, 35));
                p.text(
                    r.left_top() + egui::vec2(4., 1.),
                    Align2::LEFT_TOP,
                    *label,
                    FontId::proportional(10.),
                    MUTED,
                );
                p.text(
                    r.left_bottom() + egui::vec2(4., -1.),
                    Align2::LEFT_BOTTOM,
                    value,
                    FontId::proportional(16.),
                    *color,
                );
            }
        });
    }
    ui.add_space(2.);
    archive_slots(ui, v, icons, knowledge, 0., true);
}

pub fn archive_slots(
    ui: &mut egui::Ui,
    v: &Value,
    icons: &mut dyn Icons,
    knowledge: &dyn Catalog,
    focus: f32,
    historical: bool,
) {
    let abilities = ability_slots(v);
    // Each row has a label and up to eight slots. Size them together so the last
    // slot and its tooltip hit area stay fully inside the review pane.
    let label_width = ["Abilities", "Items"]
        .into_iter()
        .map(|key| {
            ui.painter()
                .layout_no_wrap(lang(ui).text(key).into(), FontId::proportional(10.), MUTED)
                .size()
                .x
                + 6.
        })
        .fold(38., f32::max);
    let width = ui.available_width();
    let tile_width = ((width - label_width) / 8.0 - ui.spacing().item_spacing.x).clamp(
        17.0,
        if historical {
            39.
        } else {
            egui::lerp(32.0..=27.0, focus)
        },
    );
    let tile_height = tile_width;
    let mut tiles = TileContext {
        icons,
        knowledge,
        hero: &v["hero"],
        opacity: 1.0,
        size: egui::vec2(tile_width, tile_height),
        historical,
    };
    let label = |ui: &mut egui::Ui, text: &str, height: f32| {
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(label_width, height), egui::Sense::hover());
        ui.painter().text(
            rect.left_center(),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(10.0),
            MUTED,
        );
    };
    if !abilities.is_empty() {
        ui.horizontal(|ui| {
            label(ui, tr(ui, "Abilities"), tiles.size.y);
            ability_tiles(ui, &mut tiles, &abilities);
        });
    }
    if let Some(items) = v["items"].as_object() {
        ui.horizontal(|ui| {
            tiles.size.y = tile_width * 0.62;
            label(ui, tr(ui, "Items"), tiles.size.y);
            item_tiles(ui, &mut tiles, items);
        });
    }
}

pub fn kda(v: &Value) -> String {
    format!(
        "{}/{}/{}",
        num(v, "/player/kills"),
        num(v, "/player/deaths"),
        num(v, "/player/assists")
    )
}

pub fn combat_stats(v: &Value, language: Language) -> [(&'static str, String, Color32); 4] {
    [
        (language.text("K / D / A"), kda(v), Color32::WHITE),
        (language.text("GOLD"), num(v, "/player/gold"), GOLD),
        (
            language.text("LH / DN"),
            format!(
                "{} / {}",
                num(v, "/player/last_hits"),
                num(v, "/player/denies")
            ),
            Color32::WHITE,
        ),
        (language.text("GPM"), num(v, "/player/gpm"), GREEN),
    ]
}

pub fn portrait(
    ui: &mut egui::Ui,
    icons: &mut dyn Icons,
    knowledge: &dyn Catalog,
    hero: &str,
    size: egui::Vec2,
    opacity: f32,
    snapshot: &Value,
) {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    if let Some(texture) = icons.get(ui.ctx(), "heroes", hero) {
        crate::icons::paint_fitted(ui.painter(), rect, &texture, Color32::WHITE);
    } else {
        ui.painter()
            .rect_filled(rect, 5.0, tint([37, 53, 70], opacity));
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            "D2",
            FontId::proportional(18.0),
            MUTED,
        );
    }
    knowledge.attach_hero_tooltip(&response, rect, hero, snapshot);
}

pub fn bars(ui: &mut egui::Ui, v: &Value, opacity: f32, height: f32) {
    for (path, max_path, color, label) in [
        ("/hero/health", "/hero/max_health", GREEN, tr(ui, "HP")),
        ("/hero/mana", "/hero/max_mana", BLUE, tr(ui, "MP")),
    ] {
        let current = v.pointer(path).and_then(Value::as_f64).unwrap_or(0.0);
        let max = v.pointer(max_path).and_then(Value::as_f64).unwrap_or(0.0);
        let color = if path == "/hero/health" && max > 0.0 && current / max < 0.3 {
            Color32::from_rgb(248, 104, 112)
        } else {
            color
        };
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::hover(),
        );
        ui.painter()
            .rect_filled(rect, 4.0, tint([30, 44, 59], opacity));
        if max > 0.0 {
            let filled = egui::Rect::from_min_size(
                rect.min,
                egui::vec2(
                    rect.width() * (current / max).clamp(0.0, 1.0) as f32,
                    rect.height(),
                ),
            );
            ui.painter()
                .rect_filled(filled, 4.0, color.gamma_multiply(0.65));
        }
        ui.painter().text(
            rect.left_center() + egui::vec2(5.0, 0.0),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(10.0),
            Color32::WHITE,
        );
        ui.painter().text(
            rect.right_center() - egui::vec2(3., 0.),
            Align2::RIGHT_CENTER,
            format!("{} / {}", num(v, path), num(v, max_path)),
            FontId::monospace(if rect.width() < 105. { 9. } else { 11. }),
            Color32::WHITE,
        );
    }
}

pub fn respawn(ui: &mut egui::Ui, v: &Value) {
    if v.pointer("/hero/alive").and_then(Value::as_bool) == Some(false) {
        ui.label(
            RichText::new(format!(
                "{}  {}{}",
                tr(ui, "RESPAWN"),
                num(v, "/hero/respawn_seconds"),
                tr(ui, "s")
            ))
            .color(Color32::LIGHT_RED)
            .strong(),
        );
    }
}

pub fn effects(ui: &mut egui::Ui, v: &Value) {
    for (key, label) in [
        ("stunned", tr(ui, "STUN")),
        ("silenced", tr(ui, "SILENCE")),
        ("hexed", tr(ui, "HEX")),
        ("smoked", tr(ui, "SMOKE")),
        ("magicimmune", tr(ui, "IMMUNE")),
        ("break", tr(ui, "BREAK")),
    ] {
        if v.get("hero")
            .and_then(|h| h.get(key))
            .and_then(Value::as_bool)
            == Some(true)
        {
            ui.label(RichText::new(label).color(GOLD).size(10.0).strong());
        }
    }
}

pub fn ability_slots(v: &Value) -> Vec<(&String, &Value)> {
    let Some(abilities) = v["abilities"].as_object() else {
        return Vec::new();
    };
    let mut abilities: Vec<_> = abilities
        .iter()
        .filter(|(slot, a)| {
            slot.starts_with("ability") && crate::readiness::spell_timing::visible_ability(a)
        })
        .collect();
    abilities.sort_by_key(|(slot, _)| {
        slot.trim_start_matches("ability")
            .parse::<u32>()
            .unwrap_or(99)
    });
    abilities.truncate(8);
    abilities
}

fn ability_tiles(ui: &mut egui::Ui, tiles: &mut TileContext<'_>, abilities: &[(&String, &Value)]) {
    for (slot, a) in abilities.iter().copied() {
        let name = a["name"].as_str().unwrap_or("");
        let ult = a.get("ultimate").and_then(Value::as_bool) == Some(true);
        let title = if ult {
            tr(ui, "ULT").into()
        } else {
            format!(
                "A{}",
                slot.trim_start_matches("ability")
                    .parse::<u32>()
                    .unwrap_or(0)
                    + 1
            )
        };
        tile(ui, tiles, "abilities", name, &title, a);
    }
}

fn item_tiles(
    ui: &mut egui::Ui,
    tiles: &mut TileContext<'_>,
    items: &serde_json::Map<String, Value>,
) {
    let opacity = tiles.opacity;
    for index in 0..6 {
        let item = items.get(&format!("slot{index}"));
        if let Some(item) = item.filter(|item| {
            item.get("name")
                .and_then(Value::as_str)
                .is_some_and(|n| n != "empty" && !n.is_empty())
        }) {
            let name = item["name"]
                .as_str()
                .unwrap_or("")
                .trim_start_matches("item_");
            tile(ui, tiles, "items", name, &(index + 1).to_string(), item);
        } else {
            let (rect, _) = ui.allocate_exact_size(tiles.size, egui::Sense::hover());
            ui.painter()
                .rect_filled(rect, 4.0, tint([26, 37, 50], opacity * 0.6));
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "·",
                FontId::proportional(20.0),
                MUTED,
            );
        }
    }
    if let Some(neutral) = items.get("neutral0").filter(|item| {
        item.get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| n != "empty" && !n.is_empty())
    }) {
        tile(
            ui,
            tiles,
            "items",
            neutral["name"]
                .as_str()
                .unwrap_or("")
                .trim_start_matches("item_"),
            tr(ui, "N"),
            neutral,
        );
    }
}

struct TileContext<'a> {
    icons: &'a mut dyn Icons,
    knowledge: &'a dyn Catalog,
    hero: &'a Value,
    opacity: f32,
    size: egui::Vec2,
    historical: bool,
}
fn tile(
    ui: &mut egui::Ui,
    context: &mut TileContext<'_>,
    kind: &str,
    name: &str,
    label: &str,
    value: &Value,
) {
    let opacity = context.opacity;
    let definition = context.knowledge.definition(kind, name);
    let status = {
        let definition = definition.as_ref();
        if context.historical {
            crate::readiness::overview_state(kind, value, context.hero, definition)
        } else {
            crate::readiness::state(kind, value, context.hero, definition)
        }
    };
    let icons = &mut *context.icons;
    let ultimate =
        kind == "abilities" && value.get("ultimate").and_then(Value::as_bool) == Some(true);
    let (rect, response) = ui.allocate_exact_size(context.size, egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, 4.0, tint([35, 50, 66], opacity));
    let texture = if kind == "abilities" {
        icons.ability(ui.ctx(), name, &status)
    } else {
        icons
            .get(ui.ctx(), kind, name)
            .map(|texture| (texture, Color32::WHITE))
    };
    if let Some((texture, tint)) = &texture {
        crate::icons::paint_fitted(ui.painter(), rect.shrink(1.), texture, *tint);
    } else {
        let short = if name == "blink" {
            "BLINK".into()
        } else {
            name.split('_')
                .filter_map(|part| part.chars().next())
                .take(4)
                .collect::<String>()
                .to_uppercase()
        };
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            short,
            FontId::proportional(10.0),
            MUTED,
        );
    }
    use crate::readiness::State;
    let (mark, shade, color) = match &status {
        State::Ready | State::Passive => (String::new(), 0, Color32::WHITE),
        State::Cooldown(seconds) => (format!("{:.0}", seconds.ceil()), 160, Color32::WHITE),
        State::Unlearned => (String::new(), 0, MUTED),
        State::NoMana(_) if kind == "abilities" && texture.is_some() => (String::new(), 0, BLUE),
        State::NoMana(_) => (tr(ui, "MP").into(), 125, BLUE),
        State::NoCharges => ("0".into(), 160, GOLD),
        State::Unknown => ("?".into(), 90, MUTED),
        _ => ("×".into(), 160, Color32::LIGHT_RED),
    };
    if shade > 0 {
        ui.painter()
            .rect_filled(rect, 4.0, Color32::from_black_alpha(shade));
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            mark,
            FontId::proportional(18.0),
            color,
        );
    }
    ui.painter().rect_stroke(
        rect,
        4.0,
        Stroke::new(
            if ultimate { 1.5_f32 } else { 0.6_f32 },
            if status == State::Unlearned {
                Color32::from_gray(92)
            } else if matches!(status, State::NoMana(_)) && kind == "abilities" {
                BLUE
            } else if ultimate {
                GOLD
            } else {
                tint([95, 123, 143], opacity)
            },
        ),
        egui::StrokeKind::Inside,
    );
    let tag = if kind == "abilities" {
        format!(
            "{} · {}",
            label,
            value
                .get("level")
                .and_then(Value::as_u64)
                .map(|level| level.to_string())
                .unwrap_or_else(|| "?".into())
        )
    } else {
        label.into()
    };
    ui.painter().text(
        rect.left_top() + egui::vec2(3.0, 2.0),
        Align2::LEFT_TOP,
        tag,
        FontId::proportional(8.0),
        Color32::WHITE,
    );
    if let Some(charges) = value
        .get("charges")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
    {
        ui.painter().text(
            rect.right_bottom() - egui::vec2(3.0, 2.0),
            Align2::RIGHT_BOTTOM,
            charges.to_string(),
            FontId::proportional(11.0),
            GOLD,
        );
    }
    context.knowledge.attach_tooltip(
        &response,
        rect,
        kind,
        name,
        Some((
            if context.historical && context.hero["alive"] == false && status == State::Ready {
                format!("{}: 0 {}", tr(ui, "Cooldown"), tr(ui, "s"))
            } else {
                status.text(lang(ui))
            },
            color,
        )),
    );
}
