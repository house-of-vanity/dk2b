//! Compact game-first presentation shared by desktop and external overlay.
use crate::{
    chat_text::ChatText,
    i18n::{Language, diagnostic, lang, tr},
    icons::Icons,
    model::{Health, now_ms, text_at},
};
use eframe::egui::{self, Align2, Color32, FontId, RichText, Stroke};
use serde_json::Value;

pub const GREEN: Color32 = Color32::from_rgb(111, 222, 172);
const BLUE: Color32 = Color32::from_rgb(102, 171, 255);
const GOLD: Color32 = Color32::from_rgb(239, 197, 105);
const MUTED: Color32 = Color32::from_rgb(149, 166, 184);
pub fn tint(rgb: [u8; 3], opacity: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        rgb[0],
        rgb[1],
        rgb[2],
        (255.0 * opacity.clamp(0.0, 1.0)) as u8,
    )
}
fn num(v: &Value, path: &str) -> String {
    let t = text_at(v, path);
    if t.is_empty() { "—".into() } else { t }
}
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

pub fn render(
    ui: &mut egui::Ui,
    state: Option<&Value>,
    health: Option<&Health>,
    icons: &mut Icons,
    opacity: f32,
    collapsed: bool,
    knowledge: &ChatText,
) {
    let Some(v) = state else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new(tr(ui, "Waiting for a match", "Ожидание матча")).size(17.0));
        });
        let received = health.map_or(0, |h| h.received);
        ui.label(
            RichText::new(if received == 0 {
                tr(ui, "No GSI packets", "Нет пакетов GSI")
            } else {
                tr(ui, "No match identified", "Матч не определён")
            })
            .color(MUTED)
            .size(12.0),
        )
        .on_hover_text(
            health
                .map(|h| diagnostic(lang(ui), &h.message))
                .unwrap_or_else(|| tr(ui, "Connecting to agent", "Подключение к агенту").into()),
        );
        return;
    };
    ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);
    let hero = text_at(v, "/hero/name");
    let hero = hero.strip_prefix("npc_dota_hero_").unwrap_or(&hero);
    ui.horizontal(|ui| {
        portrait(ui, icons, knowledge, hero, egui::vec2(64.0, 36.0), opacity);
        ui.vertical(|ui| {
            let title = ui.label(
                RichText::new(crate::history_row::hero_name(hero, knowledge, lang(ui)))
                    .strong()
                    .size(17.0),
            );
            knowledge.attach_tooltip(&title, title.rect, "heroes", hero, None);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{} {}", tr(ui, "LV", "УР"), num(v, "/hero/level")))
                        .color(GOLD)
                        .size(11.0),
                );
                let score = format!(
                    "{} : {}",
                    num(v, "/map/radiant_score"),
                    num(v, "/map/dire_score")
                );
                ui.label(RichText::new(score).size(12.0)).on_hover_text(tr(
                    ui,
                    "Radiant : Dire",
                    "Силы Света : Силы Тьмы",
                ));
                ui.label(
                    RichText::new(game_clock(v))
                        .monospace()
                        .color(MUTED)
                        .size(12.0),
                );
            });
        });
    });
    bars(ui, v, opacity, 16.0);
    if collapsed {
        return;
    }
    respawn(ui, v);
    ui.horizontal_wrapped(|ui| effects(ui, v));
    let width = (ui.available_width() - 18.0) / 4.0;
    ui.horizontal(|ui| {
        for (label, value, color) in combat_stats(v, lang(ui)) {
            metric(ui, width, label, value, color, opacity);
        }
    });
    let mut tiles = TileContext {
        icons,
        knowledge,
        hero: &v["hero"],
        opacity,
        size: egui::vec2(42.0, 38.0),
    };
    let abilities = ability_slots(v);
    if !abilities.is_empty() {
        ui.horizontal_wrapped(|ui| ability_tiles(ui, &mut tiles, &abilities));
    }
    if let Some(items) = v["items"].as_object() {
        ui.horizontal_wrapped(|ui| item_tiles(ui, &mut tiles, items));
    }
    ui.horizontal(|ui| footer(ui, v, health));
}

/// Packet details in the match review. The containing page reserves the space
/// we actually use, so resizing the window also resizes the chat below.
pub fn archive(ui: &mut egui::Ui, v: &Value, icons: &mut Icons, knowledge: &ChatText) {
    let width = ui.available_width();
    ui.scope(|ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 2.0);
        if width >= 680.0 {
            let summary_width = (width * 0.45).min(480.0);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(summary_width);
                    archive_summary(ui, v, icons, knowledge);
                });
                ui.add_space(8.0);
                ui.vertical(|ui| archive_slots(ui, v, icons, knowledge));
            });
        } else {
            archive_summary(ui, v, icons, knowledge);
            archive_slots(ui, v, icons, knowledge);
        }
        ui.horizontal_wrapped(|ui| {
            footer(ui, v, None);
            respawn(ui, v);
            effects(ui, v);
        });
    });
}

fn archive_summary(ui: &mut egui::Ui, v: &Value, icons: &mut Icons, knowledge: &ChatText) {
    let hero = v["hero"]["name"]
        .as_str()
        .unwrap_or("")
        .trim_start_matches("npc_dota_hero_");
    let width = ui.available_width();
    ui.horizontal(|ui| {
        portrait(ui, icons, knowledge, hero, egui::vec2(50.0, 29.0), 1.0);
        ui.vertical(|ui| {
            ui.set_width((width * 0.34).min(180.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            let name = crate::history_row::hero_name(hero, knowledge, lang(ui));
            let title =
                ui.add(egui::Label::new(RichText::new(name).strong().size(14.0)).truncate());
            knowledge.attach_tooltip(&title, title.rect, "heroes", hero, None);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{} {}", tr(ui, "Lv", "Ур."), num(v, "/hero/level")))
                        .color(GOLD)
                        .size(10.0),
                );
                ui.label(
                    RichText::new(format!(
                        "{} : {}",
                        num(v, "/map/radiant_score"),
                        num(v, "/map/dire_score")
                    ))
                    .size(10.0),
                )
                .on_hover_text(tr(ui, "Radiant : Dire", "Силы Света : Силы Тьмы"));
            });
        });
        ui.vertical(|ui| bars(ui, v, 1.0, 14.0));
    });
    let cell_width = (width - 3.0 * ui.spacing().item_spacing.x) / 4.0;
    ui.horizontal(|ui| {
        for (label, value, color) in combat_stats(v, lang(ui)) {
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(cell_width, 29.0), egui::Sense::hover());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 4.0, tint([28, 42, 57], 0.8));
            let origin = rect.min + egui::vec2(5.0, 1.0);
            painter.text(
                origin,
                Align2::LEFT_TOP,
                label,
                FontId::proportional(9.0),
                MUTED,
            );
            painter.text(
                origin + egui::vec2(0.0, 10.0),
                Align2::LEFT_TOP,
                value,
                FontId::proportional(14.0),
                color,
            );
        }
    });
}

fn archive_slots(ui: &mut egui::Ui, v: &Value, icons: &mut Icons, knowledge: &ChatText) {
    let abilities = ability_slots(v);
    // Each row has a label and up to eight slots. Size them together so the last
    // slot and its tooltip hit area stay fully inside the review pane.
    let label_width = if lang(ui) == Language::Russian {
        63.0
    } else {
        38.0
    };
    let width = ui.available_width();
    let tile_width = ((width - label_width) / 8.0 - ui.spacing().item_spacing.x).clamp(20.0, 39.0);
    let tile_height = tile_width * 0.78;
    let mut tiles = TileContext {
        icons,
        knowledge,
        hero: &v["hero"],
        opacity: 1.0,
        size: egui::vec2(tile_width, tile_height),
    };
    let label = |ui: &mut egui::Ui, text: &str| {
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(label_width, tile_height), egui::Sense::hover());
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
            label(ui, tr(ui, "Abilities", "Способности"));
            ability_tiles(ui, &mut tiles, &abilities);
        });
    }
    if let Some(items) = v["items"].as_object() {
        ui.horizontal(|ui| {
            label(ui, tr(ui, "Items", "Предметы"));
            item_tiles(ui, &mut tiles, items);
        });
    }
}

fn combat_stats(v: &Value, language: Language) -> [(&'static str, String, Color32); 4] {
    [
        (
            language.pick("K / D / A", "У / С / П"),
            format!(
                "{}/{}/{}",
                num(v, "/player/kills"),
                num(v, "/player/deaths"),
                num(v, "/player/assists")
            ),
            Color32::WHITE,
        ),
        (
            language.pick("GOLD", "ЗОЛОТО"),
            num(v, "/player/gold"),
            GOLD,
        ),
        (
            language.pick("LH / DN", "КРИПЫ / ДЕНАИ"),
            format!(
                "{} / {}",
                num(v, "/player/last_hits"),
                num(v, "/player/denies")
            ),
            Color32::WHITE,
        ),
        (
            language.pick("GPM", "ЗОЛ/МИН"),
            num(v, "/player/gpm"),
            GREEN,
        ),
    ]
}

pub(crate) fn portrait(
    ui: &mut egui::Ui,
    icons: &mut Icons,
    knowledge: &ChatText,
    hero: &str,
    size: egui::Vec2,
    opacity: f32,
) {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    if let Some(texture) = icons.get(ui.ctx(), "heroes", hero) {
        ui.painter().image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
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
    knowledge.attach_tooltip(&response, rect, "heroes", hero, None);
}

fn bars(ui: &mut egui::Ui, v: &Value, opacity: f32, height: f32) {
    for (path, max_path, color, label) in [
        (
            "/hero/health",
            "/hero/max_health",
            GREEN,
            tr(ui, "HP", "ОЗ"),
        ),
        ("/hero/mana", "/hero/max_mana", BLUE, tr(ui, "MP", "ОМ")),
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
            rect.center(),
            Align2::CENTER_CENTER,
            format!("{} / {}", num(v, path), num(v, max_path)),
            FontId::monospace(11.0),
            Color32::WHITE,
        );
    }
}

fn respawn(ui: &mut egui::Ui, v: &Value) {
    if v.pointer("/hero/alive").and_then(Value::as_bool) == Some(false) {
        ui.label(
            RichText::new(format!(
                "{}  {}{}",
                tr(ui, "RESPAWN", "ВОЗРОЖДЕНИЕ"),
                num(v, "/hero/respawn_seconds"),
                tr(ui, "s", "с")
            ))
            .color(Color32::LIGHT_RED)
            .strong(),
        );
    }
}

fn effects(ui: &mut egui::Ui, v: &Value) {
    for (key, label) in [
        ("stunned", tr(ui, "STUN", "ОГЛУШЕНИЕ")),
        ("silenced", tr(ui, "SILENCE", "БЕЗМОЛВИЕ")),
        ("hexed", tr(ui, "HEX", "ПРЕВРАЩЕНИЕ")),
        ("smoked", tr(ui, "SMOKE", "СМОК")),
        ("magicimmune", tr(ui, "IMMUNE", "ИММУНИТЕТ")),
        ("break", tr(ui, "BREAK", "ИСТОЩЕНИЕ")),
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

pub(crate) fn ability_slots(v: &Value) -> Vec<(&String, &Value)> {
    let Some(abilities) = v["abilities"].as_object() else {
        return Vec::new();
    };
    let mut abilities: Vec<_> = abilities
        .iter()
        .filter(|(slot, a)| {
            slot.starts_with("ability")
                && a.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| !n.starts_with("special_bonus_") && !n.is_empty())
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
            tr(ui, "ULT", "УЛЬТ").into()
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
            tr(ui, "N", "Н"),
            neutral,
        );
    }
}

fn footer(ui: &mut egui::Ui, v: &Value, health: Option<&Health>) {
    let age = health
        .and_then(|h| h.last_received)
        .map(|t| (now_ms() - t).max(0) / 1000);
    let (label, color) = if health.is_none() {
        (tr(ui, "ARCHIVE", "АРХИВ").into(), MUTED)
    } else if age.is_some_and(|a| a >= 20) {
        (
            format!("GSI {}{}", age.unwrap_or(0), tr(ui, "s", "с")),
            GOLD,
        )
    } else if health.is_some_and(|h| h.recording) {
        (tr(ui, "● REC", "● ЗАПИСЬ").into(), GREEN)
    } else {
        (tr(ui, "● PAUSE", "● ПАУЗА").into(), GOLD)
    };
    ui.label(RichText::new(label).color(color).size(10.0))
        .on_hover_text(
            health
                .map(|h| diagnostic(lang(ui), &h.message))
                .unwrap_or_default(),
        );
    if v.pointer("/map/paused").and_then(Value::as_bool) == Some(true) {
        ui.label(
            RichText::new(tr(ui, "PAUSED", "ПАУЗА"))
                .color(GOLD)
                .size(10.0),
        );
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
                format!("{} {cd}{}", tr(ui, "BB", "Выкуп"), tr(ui, "s", "с"))
            } else {
                format!("{} {bb}{}", tr(ui, "BB", "Выкуп"), tr(ui, "g", "з"))
            })
            .color(MUTED)
            .size(10.0),
        )
        .on_hover_text(tr(
            ui,
            "Buyback cost / remaining cooldown",
            "Стоимость выкупа или оставшаяся перезарядка",
        ));
    }
    ui.label(
        RichText::new(format!(
            "{} {}",
            tr(ui, "XPM", "Опыт/мин"),
            num(v, "/player/xpm")
        ))
        .color(MUTED)
        .size(10.0),
    );
}

fn metric(ui: &mut egui::Ui, width: f32, label: &str, value: String, color: Color32, opacity: f32) {
    egui::Frame::new()
        .fill(tint([28, 42, 57], opacity * 0.65))
        .corner_radius(5)
        .inner_margin(5.0)
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width((width - 10.0).max(35.0));
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(label).color(MUTED).size(9.0));
                ui.label(RichText::new(value).strong().size(16.0).color(color));
            });
        });
}
struct TileContext<'a> {
    icons: &'a mut Icons,
    knowledge: &'a crate::chat_text::ChatText,
    hero: &'a Value,
    opacity: f32,
    size: egui::Vec2,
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
    let status = context.knowledge.with_definition(kind, name, |definition| {
        crate::readiness::state(kind, value, context.hero, definition)
    });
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
        ui.painter().image(
            texture.id(),
            rect.shrink(1.0),
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            *tint,
        );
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
        State::NoMana(_) => (tr(ui, "MP", "ОМ").into(), 125, BLUE),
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
        Some((status.text(lang(ui)), color)),
    );
}
