//! Compact entity-specific cards. Only gameplay fields; never descriptions or internal constants.
use crate::{
    entities::{Catalog, Entity},
    i18n::{Language, lang, tr},
    icons::Icons,
    phosphor::glyph as icon,
};
use eframe::egui::{self, Color32, RichText};
use serde_json::Value;
#[path = "entity_tooltip/terms.rs"]
mod terms;
const MUTED: Color32 = Color32::from_rgb(145, 163, 182);
const GREEN: Color32 = Color32::from_rgb(111, 222, 172);
const GOLD: Color32 = Color32::from_rgb(239, 197, 105);
const BLUE: Color32 = Color32::from_rgb(102, 171, 255);
struct Stat {
    label: String,
    value: String,
    glyph: &'static str,
}
struct Flag {
    glyph: &'static str,
    title: &'static str,
    value: String,
    color: Color32,
}
struct Card {
    cost: Option<u64>,
    flags: Vec<Flag>,
    stats: Vec<Stat>,
    mana: String,
    cooldown: String,
}

pub fn show(ui: &mut egui::Ui, icons: &mut Icons, catalog: &Catalog, entity: &Entity) {
    ui.set_width(316.0);
    ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
    let definition = catalog.definition(entity);
    let title = definition
        .and_then(|d| d.get("dname").or_else(|| d.get("localized_name")))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| match entity.kind.as_str() {
            "heroes" => crate::entities::hero_title(&entity.name),
            _ => human(&entity.name),
        });
    ui.horizontal(|ui| {
        // An interactive child lets egui retain this tooltip while the pointer enters it.
        ui.add(egui::Label::new(icon("book-open")).sense(egui::Sense::click()))
            .on_hover_text(tr(ui, "Cached reference data", "Локальный справочник"));
        if let Some(texture) = icons.get(ui.ctx(), &entity.kind, &entity.name) {
            ui.add(egui::Image::new(&texture).fit_to_exact_size(egui::vec2(45.0, 32.0)));
        }
        ui.add(egui::Label::new(RichText::new(&title).strong().size(16.0)).truncate())
            .on_hover_text(&title);
    });
    let Some(d) = definition else {
        ui.weak(tr(ui, "No cached data", "В справочнике пока нет данных"));
        return;
    };
    let card = card(entity, d, lang(ui));
    ui.horizontal(|ui| {
        ui.set_height(24.0);
        if let Some(cost) = card.cost {
            ui.label(
                RichText::new(format!("{} {cost}", icon("coins")))
                    .color(GOLD)
                    .size(12.0),
            )
            .on_hover_text(tr(ui, "Purchase cost", "Цена покупки"));
        } else {
            ui.weak(match entity.kind.as_str() {
                "heroes" => tr(ui, "HERO", "ГЕРОЙ"),
                "abilities" => tr(ui, "ABILITY", "СПОСОБНОСТЬ"),
                _ => tr(ui, "ITEM", "ПРЕДМЕТ"),
            });
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut flags: Vec<_> = card
                .flags
                .iter()
                .filter(|f| f.value != "Unknown" && !f.value.is_empty())
                .collect();
            flags.sort_by_key(|flag| flag_order(flag.title));
            for flag in flags.into_iter().rev() {
                paint_flag(ui, flag);
            }
        });
    });
    if !card.stats.is_empty() {
        ui.separator();
        for row in card.stats.chunks(2) {
            ui.columns(2, |cols| {
                for (col, stat) in cols.iter_mut().zip(row) {
                    egui::Frame::new()
                        .fill(Color32::from_rgb(20, 30, 41))
                        .corner_radius(3)
                        .inner_margin(egui::vec2(6.0, 3.0))
                        .show(col, |ui| {
                            ui.set_width(140.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("{} {}", icon(stat.glyph), stat.label))
                                        .size(10.0)
                                        .color(MUTED),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&stat.label);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&stat.value)
                                        .size(if stat.value.chars().count() > 20 {
                                            10.0
                                        } else {
                                            12.0
                                        })
                                        .strong(),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&stat.value);
                        });
                }
            });
        }
    }
    if !card.mana.is_empty() || !card.cooldown.is_empty() {
        ui.separator();
        ui.horizontal(|ui| {
            if !card.mana.is_empty() {
                ui.label(
                    RichText::new(format!("{} {}", icon("drop"), card.mana))
                        .color(BLUE)
                        .size(12.0),
                )
                .on_hover_text(tr(
                    ui,
                    "Mana cost by level",
                    "Расход маны по уровням",
                ));
            }
            if !card.cooldown.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "{} {} {}",
                        icon("timer"),
                        card.cooldown,
                        tr(ui, "s", "с")
                    ))
                    .color(MUTED)
                    .size(12.0),
                )
                .on_hover_text(tr(
                    ui,
                    "Cooldown by level",
                    "Перезарядка по уровням",
                ));
            }
        });
    }
}
fn flag_order(title: &str) -> u8 {
    match title {
        "Primary attribute" | "Activation" => 0,
        "Attack type" | "Affects" => 1,
        "Damage type" => 2,
        "Pierces debuff immunity" => 3,
        "Dispellable" => 4,
        _ => 5,
    }
}
fn paint_flag(ui: &mut egui::Ui, flag: &Flag) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
    if flag.value == "Unknown" || flag.value.is_empty() {
        return response;
    }
    ui.painter()
        .rect_filled(rect, 3.0, flag.color.gamma_multiply(0.12));
    let galley = ui.painter().layout_no_wrap(
        icon(flag.glyph).into(),
        egui::FontId::proportional(16.0),
        flag.color,
    );
    // Center the visible ink, not the font's varying ascent/descent boxes.
    let center = if galley.mesh_bounds.is_positive() {
        galley.mesh_bounds.center()
    } else {
        galley.rect.center()
    };
    ui.painter()
        .galley(rect.center() - center.to_vec2(), galley, flag.color);
    response.on_hover_text(format!(
        "{}: {}",
        terms::translate(lang(ui), flag.title),
        terms::joined(lang(ui), &flag.value)
    ))
}

fn flag(glyph: &'static str, title: &'static str, value: String, color: Color32) -> Flag {
    Flag {
        glyph,
        title,
        value,
        color,
    }
}
fn boolean(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(v) => Some(*v),
        Value::String(s) => match s.to_lowercase().as_str() {
            "yes" | "true" => Some(true),
            "no" | "false" | "cannot be dispelled" => Some(false),
            _ => None,
        },
        _ => None,
    }
}
fn card(entity: &Entity, d: &Value, language: Language) -> Card {
    let mut c = Card {
        cost: d["cost"].as_u64(),
        flags: Vec::new(),
        stats: Vec::new(),
        mana: value(&d["mc"]),
        cooldown: value(&d["cd"]),
    };
    if entity.kind == "heroes" {
        let (attr, glyph, color) = match d["primary_attr"].as_str() {
            Some("str") => ("Strength", "heart", Color32::from_rgb(235, 109, 109)),
            Some("agi") => ("Agility", "wind", GREEN),
            Some("int") => ("Intelligence", "brain", BLUE),
            Some("all") => ("Universal", "scales", Color32::from_rgb(189, 140, 238)),
            _ => ("Unknown", "circle", MUTED),
        };
        c.flags
            .push(flag(glyph, "Primary attribute", attr.into(), color));
        let (attack, glyph, color) = match d["attack_type"].as_str() {
            Some("Melee") => ("Melee", "sword", GOLD),
            Some("Ranged") => ("Ranged", "crosshair", BLUE),
            _ => ("Unknown", "circle", MUTED),
        };
        c.flags
            .push(flag(glyph, "Attack type", attack.into(), color));
        for (key, label, glyph, gain) in [
            ("base_str", "Strength", "heart", "str_gain"),
            ("base_agi", "Agility", "wind", "agi_gain"),
            ("base_int", "Intelligence", "brain", "int_gain"),
        ] {
            let base = value(&d[key]);
            if !base.is_empty() {
                let gain = value(&d[gain]);
                c.stats.push(Stat {
                    label: terms::translate(language, label).into(),
                    value: if gain.is_empty() {
                        base
                    } else {
                        format!("{base} +{gain}/{}", language.pick("lvl", "ур."))
                    },
                    glyph,
                });
            }
        }
        for (key, label, glyph) in [
            ("base_armor", "Base armor", "shield"),
            ("move_speed", "Move speed", "person-simple-run"),
            ("attack_range", "Attack range", "crosshair"),
            ("projectile_speed", "Projectile speed", "arrow-up"),
            ("attack_rate", "Base attack time", "timer"),
            ("base_health", "Base health", "heart"),
            ("base_mana", "Base mana", "drop"),
        ] {
            let v = value(&d[key]);
            if !v.is_empty() {
                c.stats.push(Stat {
                    label: terms::translate(language, label).into(),
                    value: v,
                    glyph,
                });
            }
        }
    } else {
        let behavior = value(&d["behavior"]);
        let activation = (!behavior.is_empty())
            .then_some(behavior)
            .or_else(|| {
                d["abilities"].as_array().map(|a| {
                    if a.iter().any(|v| v["type"] == "active") {
                        "Active"
                    } else if a.iter().any(|v| v["type"] == "toggle") {
                        "Toggle"
                    } else {
                        "Passive"
                    }
                    .into()
                })
            })
            .unwrap_or_else(|| "Unknown".into());
        let mode = activation.to_lowercase();
        let mode_color = if mode.contains("passive") {
            GOLD
        } else if mode.contains("toggle") {
            BLUE
        } else if mode == "unknown" {
            MUTED
        } else {
            GREEN
        };
        c.flags
            .push(flag("lightning", "Activation", activation, mode_color));
        let damage = value(&d["dmg_type"]);
        let damage_color = match damage.as_str() {
            "Magical" => BLUE,
            "Physical" => GOLD,
            "Pure" => Color32::WHITE,
            _ => MUTED,
        };
        c.flags.push(flag(
            "fire",
            "Damage type",
            if damage.is_empty() {
                "Unknown".into()
            } else {
                damage
            },
            damage_color,
        ));
        for (field, glyph, title) in [
            ("bkbpierce", "shield", "Pierces debuff immunity"),
            ("dispellable", "magic-wand", "Dispellable"),
        ] {
            let b = boolean(&d[field]);
            let raw = value(&d[field]);
            c.flags.push(flag(
                glyph,
                title,
                match b {
                    Some(true) => "Yes".into(),
                    Some(false) => "No".into(),
                    None => {
                        if raw.is_empty() {
                            "Unknown".into()
                        } else {
                            raw.clone()
                        }
                    }
                },
                match b {
                    Some(true) => GREEN,
                    Some(false) => Color32::from_rgb(216, 115, 118),
                    None => {
                        if raw.is_empty() {
                            MUTED
                        } else {
                            GOLD
                        }
                    }
                },
            ));
        }
        let target = value(&d["target_team"]);
        c.flags.push(flag(
            "crosshair",
            "Affects",
            if target.is_empty() {
                "Unknown".into()
            } else {
                target
            },
            MUTED,
        ));
        if let Some(attribs) = d["attrib"].as_array() {
            for a in attribs {
                let key = a["key"].as_str().unwrap_or("");
                if !important(key) {
                    continue;
                }
                let mut v = value(&a["value"]);
                if v.is_empty() {
                    continue;
                }
                let display = a["display"].as_str().unwrap_or("");
                let label = if display.contains("{value}") {
                    let s = clean(&display.replace("{value}", ""))
                        .trim_matches(|c: char| {
                            c == '+' || c == '%' || c == ':' || c.is_whitespace()
                        })
                        .to_owned();
                    if s.is_empty() { human(key) } else { s }
                } else {
                    label(key)
                };
                if (display.contains('+') || key.starts_with("bonus_"))
                    && !v.starts_with(['+', '-'])
                {
                    v = format!("+{v}");
                }
                if (display.contains('%') || key == "spell_reduce") && !v.contains('%') {
                    v.push('%');
                }
                if is_time(key) && !v.ends_with('s') {
                    v.push_str(language.pick(" s", " с"));
                }
                c.stats.push(Stat {
                    label: terms::stat(language, entity, &label, key),
                    value: v,
                    glyph: stat_icon(key),
                });
                if c.stats.len() >= if entity.kind == "items" { 10 } else { 12 } {
                    break;
                }
            }
        }
    }
    c
}
fn value(v: &Value) -> String {
    match v {
        Value::String(s) => clean(s),
        Value::Number(n) => n.to_string(),
        Value::Array(a) => a
            .iter()
            .map(value)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" / "),
        _ => String::new(),
    }
}
fn clean(s: &str) -> String {
    let mut out = String::new();
    let mut tag = false;
    for ch in s.chars() {
        match ch {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn human(key: &str) -> String {
    let mut s = String::new();
    let mut previous = false;
    for c in key.chars() {
        if c == '_' || c == '-' {
            s.push(' ');
            previous = false;
        } else {
            if c.is_uppercase() && previous {
                s.push(' ');
            }
            s.push(c);
            previous = c.is_lowercase();
        }
    }
    let s = s
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut chars = s.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}
fn label(key: &str) -> String {
    match key.to_lowercase().replace('_', "").as_str() {
        "abilitychargerestoretime" => "Charge restore",
        "abilitycharges" => "Charges",
        "abilitycastrange" => "Cast range",
        "abilitycastpoint" => "Cast point",
        "spellreduce" => "Spell damage reduction",
        "bonusdamage" => "Attack damage",
        "bonusattackspeed" => "Attack speed",
        "bonusstrength" => "Strength",
        "bonusagility" => "Agility",
        "bonusintellect" => "Intelligence",
        "projectilespeed" => "Projectile speed",
        _ => return human(key),
    }
    .into()
}
fn important(key: &str) -> bool {
    let key = key.to_lowercase();
    if [
        "model",
        "animation",
        "max_level",
        "tooltip",
        "particle",
        "sound",
        "vision_step",
        "icon",
        "linked",
        "special_bonus",
    ]
    .iter()
    .any(|s| key.contains(s))
    {
        return false;
    }
    [
        "damage",
        "duration",
        "speed",
        "range",
        "radius",
        "armor",
        "resist",
        "regen",
        "heal",
        "lifesteal",
        "slow",
        "stun",
        "silence",
        "mana",
        "health",
        "strength",
        "agility",
        "intellect",
        "attack",
        "cooldown",
        "castpoint",
        "cast_point",
        "chargerestore",
        "charges",
        "chance",
        "crit",
        "reduc",
        "distance",
        "charge",
    ]
    .iter()
    .any(|s| key.contains(s))
}
fn is_time(key: &str) -> bool {
    let s = key.to_lowercase();
    s.contains("duration")
        || s.contains("delay")
        || s.contains("restoretime")
        || s.contains("castpoint")
        || s.contains("cooldown")
}
fn stat_icon(key: &str) -> &'static str {
    let s = key.to_lowercase();
    if is_time(key) {
        "timer"
    } else if s.contains("damage") {
        "sword"
    } else if s.contains("armor") || s.contains("resist") || s.contains("reduc") {
        "shield"
    } else if s.contains("mana") || s.contains("intellect") {
        "drop"
    } else if s.contains("heal") || s.contains("strength") {
        "heart"
    } else if s.contains("speed") || s.contains("agility") {
        "wind"
    } else if s.contains("range") || s.contains("radius") {
        "crosshair"
    } else {
        "sparkle"
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn compact_item_filters_internal_fields_and_prose() {
        let e = Entity {
            kind: "items".into(),
            name: "black_king_bar".into(),
        };
        let d = json!({"dname":"Black King Bar","cost":4050,"abilities":[{"type":"active","title":"Avatar","description":"DO NOT SHOW"}],"lore":"DO NOT SHOW","attrib":[{"key":"bonus_strength","display":"+ {value} Strength","value":"10"},{"key":"duration","value":"9 / 8 / 7"},{"key":"model_scale","value":"30"},{"key":"max_level","value":"3"}]});
        let c = card(&e, &d, Language::English);
        assert_eq!(c.stats.len(), 2);
        assert_eq!(c.stats[0].label, "Strength");
        assert_eq!(c.stats[0].value, "+10");
        assert_eq!(c.flags.len(), 5);
        assert_eq!(c.stats[1].value, "9 / 8 / 7 s");
    }
    #[test]
    fn names_are_readable() {
        assert_eq!(label("projectile_speed"), "Projectile speed");
        assert_eq!(label("abilitychargerestoretime"), "Charge restore");
        assert!(!important("max_level"));
        assert!(!important("model_scale"));
    }

    #[test]
    fn tooltip_localizes_mechanics_by_entity_without_changing_game_values() {
        let spell = Entity {
            kind: "abilities".into(),
            name: "witch_doctor_maledict".into(),
        };
        let data = json!({
            "behavior":["AOE", "Point Target"],
            "attrib":[{"key":"bonus_damage","value":"16 / 24 / 32 / 40"}]
        });
        let en = card(&spell, &data, Language::English);
        let ru = card(&spell, &data, Language::Russian);
        assert_eq!(en.stats[0].label, "Lost health burst damage");
        assert_eq!(ru.stats[0].label, "Урон от потерянного здоровья");
        assert_eq!(en.stats[0].value, ru.stats[0].value);
        assert_eq!(
            terms::joined(Language::Russian, &ru.flags[0].value),
            "По области / На точку"
        );
        assert_eq!(
            crate::readiness::State::Unlearned.text(Language::Russian),
            "Не изучено"
        );
    }
}

#[cfg(test)]
mod hero_flags_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn attributes_and_attack_types_have_distinct_icons() {
        let hero = Entity {
            kind: "heroes".into(),
            name: "test".into(),
        };
        let glyphs: Vec<_> = ["str", "agi", "int", "all"]
            .into_iter()
            .map(|attr| {
                card(
                    &hero,
                    &json!({"primary_attr":attr,"attack_type":"Melee"}),
                    Language::English,
                )
                .flags[0]
                    .glyph
            })
            .collect();
        let unique: std::collections::HashSet<_> = glyphs.iter().collect();
        assert_eq!(unique.len(), 4);
        let melee = card(&hero, &json!({"attack_type":"Melee"}), Language::English);
        let ranged = card(&hero, &json!({"attack_type":"Ranged"}), Language::English);
        assert_ne!(melee.flags[1].glyph, ranged.flags[1].glyph);
        assert_ne!(melee.flags[1].color, ranged.flags[1].color);
    }
}

#[cfg(test)]
mod header_alignment_tests {
    use super::*;
    #[test]
    fn different_glyphs_share_the_same_visual_center() {
        let ctx = egui::Context::default();
        let mut fonts = egui::FontDefinitions::default();
        crate::phosphor::install(&mut fonts);
        ctx.set_fonts(fonts);
        let mut centers = Vec::new();
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for glyph in [
                        "lightning",
                        "crosshair",
                        "sword",
                        "brain",
                        "shield",
                        "magic-wand",
                    ] {
                        let response =
                            paint_flag(ui, &flag(glyph, "Property", "Yes".into(), GREEN));
                        centers.push(response.rect.center());
                    }
                });
            });
        });
        assert!(centers.iter().all(|p| (p.y - centers[0].y).abs() < 0.01));
        let ink: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(t) => {
                    Some(t.pos + t.galley.mesh_bounds.center().to_vec2())
                }
                _ => None,
            })
            .collect();
        assert_eq!(ink.len(), centers.len());
        for (actual, expected) in ink.iter().zip(centers) {
            assert!(
                (*actual - expected).length() < 0.1,
                "Icon ink is not centered in its slot"
            );
        }
    }
}
