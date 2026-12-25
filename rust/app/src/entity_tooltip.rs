//! Compact entity cards; neutral item effects additionally show their cached gameplay description.
use crate::{
    entities::{Catalog, Entity},
    i18n::{Language, lang, tr},
    icons::Icons,
    phosphor::glyph as icon,
};
use eframe::egui::{self, Color32, RichText};
use serde_json::Value;
#[path = "entity_tooltip/hero_stats.rs"]
mod hero_stats;
#[path = "entity_tooltip/terms.rs"]
mod terms;
pub(crate) use hero_stats::HeroStats;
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
    show_inner(ui, icons, catalog, entity, false, None);
}
pub fn show_effect(ui: &mut egui::Ui, icons: &mut Icons, catalog: &Catalog, entity: &Entity) {
    show_inner(ui, icons, catalog, entity, true, None);
}
pub(crate) fn show_hero_snapshot(
    ui: &mut egui::Ui,
    icons: &mut Icons,
    catalog: &Catalog,
    entity: &Entity,
    stats: &HeroStats,
) {
    show_inner(ui, icons, catalog, entity, false, Some(stats));
}
fn show_inner(
    ui: &mut egui::Ui,
    icons: &mut Icons,
    catalog: &Catalog,
    entity: &Entity,
    effect: bool,
    snapshot: Option<&HeroStats>,
) {
    ui.set_width(ui.available_width().clamp(160.0, 280.0));
    ui.spacing_mut().item_spacing = egui::vec2(3.0, 1.0);
    ui.spacing_mut().interact_size.y = 12.;
    let definition = catalog.definition(entity);
    let title = definition
        .and_then(|d| d.get("dname").or_else(|| d.get("localized_name")))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| match entity.kind.as_str() {
            "heroes" => crate::entities::hero_title(&entity.name),
            _ => human(&entity.name),
        });
    if entity.kind == "heroes"
        && let Some(d) = definition
    {
        hero_card(ui, icons, entity, &title, d, snapshot.is_some());
        if let Some(stats) = snapshot {
            current_hero_card(ui, stats);
        }
        return;
    }
    ui.horizontal(|ui| {
        if let Some(texture) = icons.get(ui.ctx(), &entity.kind, &entity.name) {
            let size = crate::icons::fitted_rect(
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(28., 24.)),
                texture.size_vec2(),
            )
            .size();
            ui.image((texture.id(), size));
        }
        ui.vertical(|ui| {
            ui.add(
                egui::Label::new(RichText::new(&title).strong().size(if effect {
                    12.
                } else {
                    10.
                }))
                .wrap(),
            );
            if effect {
                ui.label(
                    RichText::new(tr(
                        ui,
                        if entity.name.starts_with("enhancement_") {
                            "Item enhancement"
                        } else {
                            "Item effect"
                        },
                    ))
                    .size(9.)
                    .color(MUTED),
                );
            }
        });
    });
    let Some(d) = definition else {
        ui.label(RichText::new(tr(ui, "No cached data")).color(MUTED));
        if entity.kind == "heroes"
            && let Some(stats) = snapshot
        {
            current_hero_card(ui, stats);
        }
        return;
    };
    let card = card(entity, d, lang(ui));
    let mut values = Vec::new();
    if let Some(cost) = card.cost {
        values.push(format!("{} {cost}", icon("coins")));
    }
    if !card.mana.is_empty() && !zero_stat(&card.mana) {
        values.push(format!("{} {}", icon("drop"), card.mana));
    }
    if !card.cooldown.is_empty() && !zero_stat(&card.cooldown) {
        values.push(format!("{} {}", icon("timer"), card.cooldown));
    }
    if !values.is_empty() {
        ui.add(egui::Label::new(RichText::new(values.join(" · ")).size(10.0)).wrap());
    }
    let mut flags: Vec<_> = card
        .flags
        .iter()
        .filter(|f| {
            f.value != "Unknown" && !f.value.is_empty() && !(effect && f.title == "Activation")
        })
        .collect();
    flags.sort_by_key(|flag| flag_order(flag.title));
    if !flags.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for flag in flags {
                paint_flag(ui, flag);
            }
        });
    }
    if effect {
        for (title, kind, description) in effects(d, lang(ui)) {
            ui.add_space(3.);
            ui.horizontal_wrapped(|ui| {
                if !title.is_empty() {
                    ui.label(RichText::new(title).strong().size(11.));
                }
                if !kind.is_empty() {
                    ui.label(
                        RichText::new(terms::translate(lang(ui), &kind))
                            .size(9.)
                            .color(GOLD),
                    );
                }
            });
            if !description.is_empty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(description)
                            .size(10.)
                            .color(Color32::from_rgb(205, 216, 226)),
                    )
                    .wrap(),
                );
            }
        }
        if !card.stats.is_empty() {
            ui.add_space(3.);
            ui.separator();
        }
    }
    for stat in card.stats.iter().filter(|stat| !zero_stat(&stat.value)) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon(stat.glyph)).color(MUTED));
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{}: {}", stat.label, stat.value)).size(10.0),
                )
                .wrap(),
            );
        });
    }
}

fn effects(d: &Value, language: Language) -> Vec<(String, String, String)> {
    fn description(text: &str, d: &Value, language: Language) -> String {
        let mut text = clean(
            &text
                .replace("<br>", " ")
                .replace("<br/>", " ")
                .replace("</p>", " "),
        );
        if let Some(attrib) = d["attrib"].as_array() {
            for stat in attrib {
                if let Some(key) = stat["key"].as_str() {
                    let v = value(&stat["value"]);
                    if !v.is_empty() {
                        text = text.replace(&format!("%{key}%"), &v);
                    }
                }
            }
        }
        if let Some(values) = d["values"].as_object() {
            for (key, v) in values {
                let v = value(if v.is_object() { &v["value"] } else { v });
                if !v.is_empty() {
                    text = text.replace(&format!("%{key}%"), &v);
                }
            }
        }
        // Missing reference values are unknown, not numbers to infer.
        let mut rest = text.as_str();
        while let Some(start) = rest.find('%') {
            rest = &rest[start + 1..];
            if let Some(end) = rest.find('%') {
                let key = &rest[..end];
                if key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                    && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    return String::new();
                }
            }
        }
        text = text.replace("%%", "%");
        let translated = language.text(&text);
        let mut text: String = translated.chars().take(360).collect();
        if translated.chars().count() > 360 {
            text.push('…');
        }
        text
    }
    let mut result = Vec::new();
    if let Some(abilities) = d["abilities"].as_array() {
        for ability in abilities.iter().take(3) {
            let title = ability["title"].as_str().map(clean).unwrap_or_default();
            let kind = ability["type"].as_str().unwrap_or("").to_owned();
            let text = description(ability["description"].as_str().unwrap_or(""), d, language);
            if !title.is_empty() || !text.is_empty() {
                result.push((title, kind, text));
            }
        }
    }
    if result.is_empty() {
        if let Some(desc) = d["desc"].as_str() {
            let text = description(desc, d, language);
            if !text.is_empty() {
                result.push((String::new(), value(&d["behavior"]), text));
            }
        }
    }
    result
}

fn hero_card(
    ui: &mut egui::Ui,
    icons: &mut Icons,
    entity: &Entity,
    title: &str,
    d: &Value,
    with_snapshot: bool,
) {
    let l = lang(ui);
    let width = if ui.ctx().viewport_id() == egui::ViewportId::ROOT {
        (ui.ctx().content_rect().width() - 20.).clamp(170., 304.)
    } else {
        ui.available_width()
    };
    ui.set_width(width);
    ui.spacing_mut().item_spacing = egui::vec2(5., 3.);
    ui.horizontal(|ui| {
        if let Some(texture) = icons.get(ui.ctx(), "heroes", &entity.name) {
            ui.add(
                egui::Image::new(&texture)
                    .fit_to_exact_size(egui::vec2(54., 34.))
                    .corner_radius(3),
            );
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.;
            ui.label(RichText::new(title).strong().size(15.));
            let primary = match d["primary_attr"].as_str() {
                Some("str") => "Strength",
                Some("agi") => "Agility",
                Some("int") => "Intelligence",
                Some("all") => "Universal",
                _ => "",
            };
            let tags: Vec<_> = [primary, d["attack_type"].as_str().unwrap_or("")]
                .into_iter()
                .filter(|s| !s.is_empty())
                .map(|s| terms::translate(l, s))
                .collect();
            ui.label(RichText::new(tags.join("  ·  ")).small().color(MUTED));
        });
    });
    ui.separator();
    if with_snapshot {
        ui.label(
            RichText::new(l.text("Base stats"))
                .size(11.)
                .strong()
                .color(GOLD),
        );
    }
    ui.columns(3, |columns| {
        for (column, (key, gain, label, glyph, tint)) in columns.iter_mut().zip([
            (
                "base_str",
                "str_gain",
                "Strength",
                "heart",
                Color32::from_rgb(237, 144, 137),
            ),
            ("base_agi", "agi_gain", "Agility", "wind", GREEN),
            ("base_int", "int_gain", "Intelligence", "brain", BLUE),
        ]) {
            column.spacing_mut().item_spacing.y = 0.;
            column.add(
                egui::Label::new(
                    RichText::new(terms::translate(l, label))
                        .size(10.)
                        .color(MUTED),
                )
                .truncate(),
            );
            let base = value(&d[key]);
            column.label(
                RichText::new(format!(
                    "{} {}",
                    icon(glyph),
                    if base.is_empty() { "—" } else { &base }
                ))
                .size(15.)
                .strong()
                .color(tint),
            );
            let growth = value(&d[gain]);
            if !growth.is_empty() {
                column.small(format!("+{growth}/{}", l.text("lvl")));
            }
        }
    });
    ui.separator();
    let groups = [
        (
            "Vital stats",
            &[
                ("Base health", "base_health"),
                ("Base mana", "base_mana"),
                ("Base armor", "base_armor"),
                ("Move speed", "move_speed"),
            ][..],
        ),
        (
            "Attack",
            &[
                ("Attack range", "attack_range"),
                ("Base attack time", "attack_rate"),
                ("Projectile speed", "projectile_speed"),
            ][..],
        ),
    ];
    let group = |ui: &mut egui::Ui, heading: &str, fields: &[(&str, &str)]| {
        ui.label(
            RichText::new(l.text(heading))
                .size(11.)
                .strong()
                .color(GREEN),
        );
        for &(label, key) in fields {
            let stat = value(&d[key]);
            if stat.is_empty() {
                continue;
            }
            ui.horizontal(|ui| {
                let translated = terms::translate(l, label);
                let label_width = (ui.available_width() - 32.).max(30.);
                ui.add_sized(
                    [label_width, 15.],
                    egui::Label::new(RichText::new(translated).size(10.).color(MUTED))
                        .halign(egui::Align::Min)
                        .truncate(),
                )
                .on_hover_text(translated);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(stat).size(11.));
                });
            });
        }
    };
    if width >= 250. {
        ui.columns(2, |columns| {
            for (col, (title, fields)) in columns.iter_mut().zip(groups) {
                group(col, title, fields);
            }
        });
    } else {
        for (title, fields) in groups {
            group(ui, title, fields);
        }
    }
}
fn current_hero_card(ui: &mut egui::Ui, stats: &HeroStats) {
    let l = lang(ui);
    let shown = |n: Option<hero_stats::Span>, decimals| {
        n.map(|v| v.label(decimals)).unwrap_or_else(|| "—".into())
    };
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(l.text("Current stats"))
                .size(11.)
                .strong()
                .color(GREEN),
        );
        if let Some(clock) = stats.clock {
            ui.small(crate::history_row::clock_label(clock));
        }
        if let Some(level) = stats.level {
            ui.small(format!("{} {level}", l.text("Lv")));
        }
    });
    ui.columns(3, |columns| {
        for (i, (label, glyph, tint)) in [
            ("Strength", "heart", Color32::from_rgb(237, 144, 137)),
            ("Agility", "wind", GREEN),
            ("Intelligence", "brain", BLUE),
        ]
        .into_iter()
        .enumerate()
        {
            let col = &mut columns[i];
            col.spacing_mut().item_spacing.y = 0.;
            col.add(
                egui::Label::new(
                    RichText::new(terms::translate(l, label))
                        .size(10.)
                        .color(MUTED),
                )
                .truncate(),
            );
            col.label(
                RichText::new(format!("{} {}", icon(glyph), shown(stats.attrs[i], 0)))
                    .size(13.)
                    .strong()
                    .color(tint),
            );
        }
    });
    let row = |ui: &mut egui::Ui, label: &str, value: &str| {
        let translated = terms::translate(l, label);
        let width = (ui.available_width()
            - ui.painter()
                .layout_no_wrap(
                    value.to_owned(),
                    egui::FontId::proportional(11.),
                    ui.visuals().text_color(),
                )
                .size()
                .x
            - 5.)
            .max(20.);
        ui.horizontal(|ui| {
            ui.add_sized(
                [width, 14.],
                egui::Label::new(RichText::new(translated).size(10.).color(MUTED)).truncate(),
            )
            .on_hover_text(translated);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(value).size(11.));
            });
        });
    };
    let vital = |ui: &mut egui::Ui| {
        row(ui, "HP", &stats.health);
        row(ui, "MP", &stats.mana);
        row(ui, "Armor", &shown(stats.armor, 1));
        if stats.move_speed.is_some() {
            row(ui, "Move speed", &shown(stats.move_speed, 0));
        }
    };
    let attack = |ui: &mut egui::Ui| {
        row(ui, "Attack range", &shown(stats.range, 0));
        row(ui, "Base attack time", &shown(stats.bat, 2));
        row(ui, "Attack interval", &shown(stats.interval, 2));
    };
    if ui.available_width() >= 250. {
        ui.columns(2, |cols| {
            vital(&mut cols[0]);
            attack(&mut cols[1]);
        });
    } else {
        vital(ui);
        attack(ui);
    }
    ui.add(egui::Label::new(RichText::new(format!("≈ {}", l.text("Estimated from level and known bonuses; temporary effects or patch differences may change these values."))).small().color(MUTED)).wrap());
}

fn zero_stat(value: &str) -> bool {
    let parts: Vec<_> = value
        .split('/')
        .map(|s| s.trim().trim_end_matches('%'))
        .collect();
    !parts.is_empty() && parts.iter().all(|part| part.parse::<f64>() == Ok(0.))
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
    let (rect, response) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
    if flag.value == "Unknown" || flag.value.is_empty() {
        return response;
    }
    ui.painter()
        .rect_filled(rect, 3.0, flag.color.gamma_multiply(0.12));
    let galley = ui.painter().layout_no_wrap(
        icon(flag.glyph).into(),
        egui::FontId::proportional(12.0),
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
        cost: d["cost"].as_u64().filter(|cost| *cost > 0),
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
                        format!("{base} +{gain}/{}", language.text("lvl"))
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
                if !v.starts_with(['+', '-', '−']) {
                    if display.trim_start().starts_with('-') {
                        v = format!("−{v}");
                    } else if display.contains('+') || key.starts_with("bonus_") {
                        v = format!("+{v}");
                    }
                }
                if (display.contains('%')
                    || key == "spell_reduce"
                    || key.ends_with("_pct")
                    || key.ends_with("_percent"))
                    && !v.contains('%')
                {
                    v.push('%');
                }
                if is_time(key) && !v.ends_with('s') {
                    v.push_str(language.text(" s"));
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
        "potency",
        "primary_stat",
        "all_stats",
        "all_attributes",
        "evasion",
        "vision",
        "intelligence",
        "spell_amp",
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
    } else if s.contains("potency") || s.contains("spell_amp") {
        "magic-wand"
    } else if s.contains("primary_stat") || s.contains("all_stat") {
        "scales"
    } else if s.contains("evasion") {
        "wind"
    } else if s.contains("vision") {
        "eye"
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
    fn neutral_effect_has_explanation_percentages_and_no_fake_price() {
        let entity = Entity {
            kind: "items".into(),
            name: "spellslinger".into(),
        };
        let d = json!({"cost":0,"abilities":[{"type":"passive","title":"Salvo","description":"20% of the mana used to cast abilities is recovered over 8 seconds."}],"attrib":[{"key":"mana_pct","value":"20"},{"key":"duration","value":"8"},{"key":"restore_tickrate","value":"2"}]});
        for language in [Language::English, Language::Russian, Language::Japanese] {
            let c = card(&entity, &d, language);
            assert_eq!(c.cost, None);
            assert_eq!(c.stats.len(), 2);
            assert_eq!(c.stats[0].value, "20%");
            assert!(!c.stats[0].label.contains("pct"));
            let effects = effects(&d, language);
            assert_eq!(effects.len(), 1);
            assert_eq!(effects[0].0, "Salvo");
            assert!(!effects[0].2.is_empty());
            assert!(effects[0].2.contains("20"));
        }
        let d = json!({"attrib":[{"key":"mana_pct","value":"30"}],"abilities":[{"title":"Test","description":"Restores %mana_pct%%% mana."}]});
        assert_eq!(effects(&d, Language::English)[0].2, "Restores 30% mana.");
        let unknown =
            json!({"abilities":[{"title":"Test","description":"Restores %missing% mana."}]});
        assert!(effects(&unknown, Language::English)[0].2.is_empty());
    }

    #[test]
    fn enhancement_drawbacks_and_primary_bonuses_are_not_hidden() {
        let entity = Entity {
            kind: "items".into(),
            name: "enhancement_test".into(),
        };
        let c = card(
            &entity,
            &json!({"cost":0,"attrib":[
                {"key":"bonus_potency","display":"+ {value}% Item Potency","value":"20"},
                {"key":"primary_stat","display":"+ {value} Primary Attribute","value":"12"},
                {"key":"max_mana","display":"- {value}% Max Mana","value":"20"}
            ]}),
            Language::English,
        );
        assert_eq!(c.stats.len(), 3);
        assert_eq!(c.stats[0].value, "+20%");
        assert_eq!(c.stats[1].value, "+12");
        assert_eq!(c.stats[2].value, "−20%");
    }
    #[test]
    fn effect_card_fits_narrow_width_and_shows_the_mechanic_without_zero_cost() {
        let catalog = Catalog::from_datasets(std::collections::HashMap::from([(
            "items".into(),
            json!({"spellslinger":{
                "dname":"Spellslinger","cost":0,
                "abilities":[{"type":"passive","title":"Salvo","description":"20% of the mana used to cast abilities is recovered over 8 seconds."}],
                "attrib":[{"key":"mana_pct","value":"20"},{"key":"duration","value":"8"}]
            }}),
        )]));
        let entity = Entity {
            kind: "items".into(),
            name: "spellslinger".into(),
        };
        for language in [Language::English, Language::Russian, Language::Japanese] {
            for width in [180., 300.] {
                let ctx = egui::Context::default();
                crate::i18n::install(&ctx, language);
                let mut icons = Icons::new(crate::config::Config {
                    port: 0,
                    ..Default::default()
                });
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 420.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            show_effect(ui, &mut icons, &catalog, &entity);
                            assert!(ui.min_rect().right() <= width + 0.5);
                        });
                    },
                );
                let text: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|s| {
                        if let egui::Shape::Text(t) = &s.shape {
                            Some(t.galley.job.text.as_str())
                        } else {
                            None
                        }
                    })
                    .collect();
                assert!(text.contains(&"Salvo"));
                assert!(text.iter().any(|t| t.contains("20%")));
                assert!(!text.iter().any(|t| t.contains(icon("coins"))
                    || t.contains("Mana pct")
                    || t.contains("restore_tickrate")));
            }
        }
    }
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
    fn rendered_card_keeps_all_gameplay_stats_and_mechanic_flags() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(
            directory.path().join("items.json"),
            json!({"dragon_lance":{
                "dname":"Fixture Item", "cost":2000,
                "abilities":[{"type":"active"}], "dmg_type":"Magical",
                "bkbpierce":true, "dispellable":true, "target_team":"Friendly",
                "attrib":[
                    {"key":"bonus_strength","value":"10"},
                    {"key":"bonus_agility","value":"8"},
                    {"key":"bonus_intellect","value":"6"}
                ]
            }})
            .to_string(),
        )
        .unwrap();
        let catalog = Catalog::load(directory.path());
        let ctx = egui::Context::default();
        crate::ui::install_font(&ctx);
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320.0, 480.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show(
                        ui,
                        &mut icons,
                        &catalog,
                        &Entity {
                            kind: "items".into(),
                            name: "dragon_lance".into(),
                        },
                    );
                });
            },
        );
        let text: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.as_str()),
                _ => None,
            })
            .collect();
        for expected in [
            "Fixture Item",
            "Strength: +10",
            "Agility: +8",
            "Intelligence: +6",
        ] {
            assert!(text.contains(&expected), "Missing card content: {expected}");
        }
        for flag in ["lightning", "crosshair", "fire", "shield", "magic-wand"] {
            assert!(text.contains(&icon(flag)), "Missing mechanic flag {flag}");
        }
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
