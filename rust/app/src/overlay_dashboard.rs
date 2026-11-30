pub(crate) mod desktop_shop;
mod group;
mod layout;
mod widget;
pub(crate) use widget::show as show_widget;

use crate::{
    chat_text::ChatText,
    i18n::{Language, diagnostic, lang, tr},
    icons::Icons,
    model::{BuildIntent, ClientCommand, PurchaseOption, UiSnapshot},
    overlay_metrics::FarmPace,
    phosphor::glyph,
    readiness,
};
use eframe::egui::{self, Align2, Color32, FontId, Rect, RichText, Sense, Ui};
use serde_json::Value;

pub(crate) const MINT: Color32 = Color32::from_rgb(116, 229, 190);
pub(crate) const GOLD: Color32 = Color32::from_rgb(246, 197, 111);
const BLUE: Color32 = Color32::from_rgb(133, 194, 255);
const MUTED: Color32 = Color32::from_rgb(173, 188, 203);

#[cfg(test)]
pub fn show(
    ui: &mut Ui,
    snapshot: Option<&UiSnapshot>,
    icons: &mut Icons,
    knowledge: &ChatText,
    interactive: bool,
) -> Option<ClientCommand> {
    let s = snapshot?;
    let raw = s.live.as_ref()?;
    team_overview(ui, s, raw, icons, knowledge, None);
    let grid = desktop_shop::Grid::new(ui);
    desktop_shop::show(ui, &grid, s, raw, icons, knowledge, interactive)
}

pub fn show_replay(
    ui: &mut Ui,
    snapshot: &UiSnapshot,
    icons: &mut Icons,
    knowledge: &ChatText,
    clock: Option<f64>,
) {
    ui.spacing_mut().item_spacing = egui::vec2(6., 4.);
    let Some(raw) = snapshot.live.as_ref() else {
        ui.weak(tr(ui, "Waiting for a match"));
        return;
    };
    team_overview(ui, snapshot, raw, icons, knowledge, clock);
    let hero = raw["hero"]["name"]
        .as_str()
        .unwrap_or("")
        .trim_start_matches("npc_dota_hero_");
    if let Some(plan) = snapshot
        .overlay_plan
        .as_ref()
        .filter(|p| p.hero.trim_start_matches("npc_dota_hero_") == hero)
    {
        ui.separator();
        for pick in &plan.purchases {
            purchase(ui, pick, raw, icons, knowledge, true);
        }
        if let Some(error) = &plan.error {
            let error = diagnostic(lang(ui), error);
            ui.add(
                egui::Label::new(RichText::new(&error).size(12.).color(Color32::LIGHT_RED))
                    .truncate(),
            )
            .on_hover_text(error);
        }
    }
}

pub(crate) fn team_overview(
    ui: &mut Ui,
    snapshot: &UiSnapshot,
    raw: &Value,
    icons: &mut Icons,
    knowledge: &ChatText,
    clock: Option<f64>,
) {
    farm(ui, &snapshot.farm);
    group::show(ui, snapshot, raw, icons, knowledge, clock);
}

fn section(ui: &mut Ui, label: &str) {
    ui.label(RichText::new(label).size(14.0).strong());
}

pub fn teammates(
    ui: &mut Ui,
    members: &[crate::team_state::TeamMember],
    clock: Option<f64>,
    icons: &mut Icons,
    knowledge: &ChatText,
) {
    if members.is_empty() {
        return;
    }
    ui.separator();
    section(ui, tr(ui, "Teammates"));
    for member in members {
        ui.push_id(&member.endpoint_id, |ui| {
            group::show_recorded_peer(ui, member, clock, icons, knowledge);
        });
    }
}

fn goal_text(
    intent: &BuildIntent,
    index: usize,
    language: Language,
    knowledge: &ChatText,
) -> (&'static str, String, String) {
    if let Some(purpose) = intent.purpose {
        return (
            purpose.icon(),
            purpose.label(language).into(),
            purpose.description(language).into(),
        );
    }
    // A saved plan from an older recorder has items but no verified goal.
    let pick = intent.purchases.first();
    let label = pick.map_or_else(
        || format!("{} {}", language.text("Build"), index + 1),
        |pick| display_name(knowledge, "items", &pick.item, &pick.item),
    );
    let detail = pick
        .map(|p| p.reason_for(language))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| language.text("Saved item picks for this match."));
    ("book-open", label, detail.into())
}

fn farm(ui: &mut Ui, pace: &FarmPace) {
    section(ui, tr(ui, "Farm pace"));
    let window = format!("{}:{:02}", pace.window_secs / 60, pace.window_secs % 60);
    ui.columns(2, |columns| {
        let left = &mut columns[0];
        left.horizontal(|ui| {
            let value = pace.gpm.map_or_else(|| "—".into(), |v| format!("{v:.0}"));
            ui.label(RichText::new(value).size(21.0).color(MINT).strong());
            ui.label(RichText::new(tr(ui, "GPM")).size(11.0).color(MUTED));
        });
        if let Some(change) = pace.gpm_change {
            left.label(
                RichText::new(format!("{change:+.0} {} {window}", tr(left, "over")))
                    .size(11.0)
                    .color(MUTED),
            )
            .on_hover_text(tr(
                left,
                "Change in the GPM reported by Dota over this interval",
            ));
        }
        let right = &mut columns[1];
        right.horizontal(|ui| {
            let value = pace
                .cs_per_min
                .map_or_else(|| "—".into(), |v| format!("{v:.1}"));
            ui.label(RichText::new(value).size(21.0).strong());
            ui.label(RichText::new(tr(ui, "LH/min")).size(11.0).color(MUTED));
        });
        let interval = if pace.cs_per_min.is_some() {
            format!("{} {window}", tr(right, "Last"))
        } else {
            tr(right, "Collecting samples…").into()
        };
        right.label(RichText::new(interval).size(11.0).color(MUTED));
    });
}

pub(crate) fn purchase(
    ui: &mut Ui,
    pick: &PurchaseOption,
    raw: &Value,
    icons: &mut Icons,
    knowledge: &ChatText,
    interactive: bool,
) {
    let name = display_name(knowledge, "items", &pick.item, &pick.item);
    let progress = knowledge.purchase_progress(raw, &pick.item);
    ui.push_id(("purchase", &pick.item), |ui| {
        let (row, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 23.0), Sense::hover());
        let art = Rect::from_min_size(row.min, egui::vec2(32.0, 23.0));
        image(
            ui,
            art,
            icons
                .get(ui.ctx(), "items", &pick.item)
                .map(|t| (t, Color32::WHITE)),
            "coins",
        );
        let cost = progress.assembly.as_ref().map_or(pick.cost, |a| a.total);
        let price = ui.painter().layout_no_wrap(
            format!("{} {cost}", glyph("coins")),
            FontId::proportional(12.0),
            GOLD,
        );
        let price_pos = egui::pos2(
            row.right() - price.size().x,
            row.center().y - price.size().y * 0.5,
        );
        ui.painter().galley(price_pos, price, GOLD);
        let title = Rect::from_min_max(
            egui::pos2(art.right() + 6.0, row.top()),
            egui::pos2(price_pos.x - 5.0, row.bottom()),
        );
        let text = fit_label(ui, title, &name, Color32::WHITE);
        if interactive {
            knowledge.attach_tooltip(&response, art.union(text), "items", &pick.item, None);
        }
        let reason = pick.reason_for(lang(ui));
        if !reason.trim().is_empty() {
            ui.horizontal_top(|ui| {
                ui.add_space(32.0);
                ui.add(egui::Label::new(RichText::new(reason).size(12.0).color(MUTED)).wrap());
            });
        }
    });
}

/// Shade uses the reported effective duration first, then the known base duration by level.
fn cooldown_duration(ability: &Value, knowledge: &ChatText, name: &str) -> Option<f64> {
    let valid = |n: f64| n.is_finite() && n > 0.;
    ability["max_cooldown"]
        .as_f64()
        .filter(|n| valid(*n))
        .or_else(|| {
            knowledge.with_definition("abilities", name, |definition| {
                let cd = &definition?["cd"];
                let duration = match cd.as_array().map(Vec::as_slice) {
                    Some([single]) => single,
                    Some(levels) => {
                        levels.get(ability["level"].as_u64()?.checked_sub(1)? as usize)?
                    }
                    None => cd,
                };
                duration
                    .as_f64()
                    .or_else(|| duration.as_str()?.parse().ok())
                    .filter(|n| valid(*n))
            })
        })
}

fn spell_art(
    ui: &Ui,
    name: &str,
    state: &readiness::State,
    total: Option<f64>,
    art: Rect,
    icons: &mut Icons,
) -> Color32 {
    // Keep innate passives visibly subdued, separately from never-learned spells.
    let texture = if matches!(state, readiness::State::Passive) {
        icons
            .ability(ui.ctx(), name, &readiness::State::Unlearned)
            .map(|(gray, _)| (gray, Color32::from_gray(214)))
    } else {
        icons.ability(ui.ctx(), name, state)
    };
    image(ui, art, texture, "lightning");
    let painter = ui.painter_at(art);
    let color = match state {
        readiness::State::Unlearned | readiness::State::Unknown => MUTED,
        readiness::State::Passive => Color32::from_gray(117),
        readiness::State::NoMana(_) => BLUE,
        readiness::State::Ready => MINT,
        readiness::State::Cooldown(_) => GOLD,
        _ => Color32::LIGHT_RED,
    };
    painter.rect_stroke(
        art,
        2,
        egui::Stroke::new(1.0_f32, color),
        egui::StrokeKind::Inside,
    );
    if let readiness::State::Cooldown(time) = *state {
        let shade = Color32::from_black_alpha(170);
        if let Some(total) = total.filter(|s| *s >= time) {
            // Triangle fan: a sector larger than half a turn is not convex.
            let fraction = (time / total).clamp(0., 1.) as f32;
            let sweep = fraction * std::f32::consts::TAU;
            let count = (fraction * 20.).ceil().max(1.) as usize;
            let point = |index: usize| {
                let angle = sweep * index as f32 / count as f32 - std::f32::consts::FRAC_PI_2;
                art.center() + egui::vec2(angle.cos(), angle.sin()) * (art.height() * 0.5)
            };
            let mut mesh = egui::Mesh::default();
            mesh.colored_vertex(art.center(), shade);
            for i in 0..=count {
                mesh.colored_vertex(point(i), shade);
            }
            for i in 1..=count as u32 {
                mesh.add_triangle(0, i, i + 1);
            }
            painter.add(mesh);
        } else {
            // Without a total duration we know the seconds but not a sweep angle.
            painter.circle_filled(art.center(), (art.width() * 0.5 - 1.).max(0.), shade);
        }
        let digits = format!("{:.0}", time.ceil());
        let font =
            FontId::monospace(((art.width() - 2.) / (digits.len() as f32 * 0.65)).clamp(1., 11.));
        painter.text(
            art.center() + egui::vec2(0., 1.),
            Align2::CENTER_CENTER,
            &digits,
            font.clone(),
            Color32::BLACK,
        );
        painter.text(
            art.center(),
            Align2::CENTER_CENTER,
            digits,
            font,
            Color32::WHITE,
        );
    }
    color
}

fn display_name(knowledge: &ChatText, kind: &str, name: &str, fallback: &str) -> String {
    knowledge.with_definition(kind, name, |definition| {
        definition
            .and_then(|v| v["dname"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                fallback
                    .split('_')
                    .filter(|w| !w.is_empty())
                    .map(|w| {
                        let mut chars = w.chars();
                        chars.next().unwrap().to_uppercase().collect::<String>() + chars.as_str()
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            })
    })
}

fn fit_label(ui: &Ui, rect: Rect, text: &str, color: Color32) -> Rect {
    if !rect.is_positive() {
        return Rect::NOTHING;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        FontId::proportional(13.0),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let area = Align2::LEFT_CENTER.align_size_within_rect(galley.size(), rect);
    // Truncate width; allow the font's ink to extend beyond its logical line box.
    let mut clip = ui.clip_rect();
    clip.min.x = clip.min.x.max(rect.left());
    clip.max.x = clip.max.x.min(rect.right());
    ui.painter()
        .with_clip_rect(clip)
        .galley(area.min, galley, color);
    area.intersect(rect)
}

fn image(ui: &Ui, rect: Rect, texture: Option<(egui::TextureHandle, Color32)>, fallback: &str) {
    let painter = ui.painter();
    if let Some((texture, tint)) = texture {
        painter.image(
            texture.id(),
            rect,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            tint,
        );
    } else {
        painter.rect_filled(rect, 3.0, Color32::from_white_alpha(16));
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            glyph(fallback),
            FontId::proportional(13.0),
            MUTED,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BuildPurpose, OverlayPlan};
    use serde_json::json;

    #[test]
    fn narrow_overlay_shows_affordability_and_rerolls_current_match() {
        let ctx = egui::Context::default();
        crate::ui::install_font(&ctx);
        ctx.style_mut(|s| {
            s.interaction.tooltip_delay = 0.0;
            s.interaction.show_tooltips_only_when_still = false;
            s.animation_time = 0.0;
        });
        let catalog = tempfile::tempdir().unwrap();
        std::fs::write(catalog.path().join("items.json"), json!({
            "blink":{"dname":"Blink Dagger","cost":2250},
            "black_king_bar":{"dname":"Black King Bar","cost":4050,"components":["ogre_axe","mithril_hammer"]},
            "ogre_axe":{"dname":"Ogre Axe","cost":1000},
            "mithril_hammer":{"dname":"Mithril Hammer","cost":1600},
            "recipe_black_king_bar":{"dname":"Black King Bar Recipe","cost":1450}
        }).to_string()).unwrap();
        let knowledge = ChatText::new(catalog.path().to_owned());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !knowledge.with_definition("items", "blink", |d| d.is_some()) {
            assert!(
                std::time::Instant::now() < deadline,
                "Local test catalog did not load"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let plan = OverlayPlan {
            hero: "enigma".into(),
            selected_intent: "pickoff".into(),
            intents: [
                ("pickoff", BuildPurpose::Pickoff),
                ("save", BuildPurpose::SaveAllies),
                ("initiate", BuildPurpose::Initiate),
                ("farm", BuildPurpose::Farm),
            ]
            .into_iter()
            .map(|(id, purpose)| BuildIntent {
                id: id.into(),
                label: "Farm Power".into(),
                label_ru: "Фарм силы".into(),
                purpose: Some(purpose),
                ..Default::default()
            })
            .collect(),
            combo: vec!["enigma_midnight_pulse".into(), "enigma_black_hole".into()],
            purchases: ["blink", "black_king_bar", "refresher"]
                .into_iter()
                .map(|item| PurchaseOption {
                    item: item.into(),
                    cost: 2250,
                    reason: "Get into position before the enemy can react.".into(),
                    reason_ru: "Займите позицию для начала боя.".into(),
                    reasons: Default::default(),
                })
                .collect(),
            ..Default::default()
        };
        let mut snapshot = UiSnapshot {
            protocol_version: 5,
            overlay_ai_enabled: true,
            live_match_id: Some(71),
            overlay_plan: Some(plan),
            live: Some(json!({
                "hero":{"name":"npc_dota_hero_enigma","mana":330,"alive":true},
                "player":{"quickbuy":["item_blink"]},
                "items":{"stash0":{"name":"item_ogre_axe"}},
                "abilities":{
                    "ability0":{"name":"enigma_midnight_pulse","level":1,"mana_cost":65,"can_cast":true},
                    "ability1":{"name":"enigma_black_hole","level":1,"mana_cost":300,"can_cast":true}
                }
            })),
            farm: FarmPace {
                gpm: Some(400.0),
                cs_per_min: Some(4.5),
                window_secs: 180,
                gpm_change: Some(14.0),
            },
            ..Default::default()
        };
        let mut time = 0.0;
        let refresh = std::cell::Cell::new(egui::Pos2::ZERO);
        let mut frame = |events, snapshot: &UiSnapshot, interactive| {
            time += 0.25;
            let mut action = None;
            let output = ctx.run(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640.0, 620.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let right = ui.max_rect().right();
                        action = show(ui, Some(snapshot), &mut icons, &knowledge, interactive);
                        let id = ui.id().with(("purchase_refresh", snapshot.live_match_id));
                        refresh.set(ctx.read_response(id).unwrap().rect.center());
                        assert!(ui.min_rect().right() <= right + 1.0);
                    });
                },
            );
            let text: Vec<_> = output
                .shapes
                .into_iter()
                .filter_map(|s| {
                    if let egui::epaint::Shape::Text(t) = s.shape {
                        if BuildPurpose::ALL.iter().any(|p| {
                            t.galley.job.text.starts_with(glyph(p.icon()))
                                && (t.galley.job.text.ends_with(p.label(Language::Russian))
                                    || t.galley.job.text.ends_with(p.label(Language::English)))
                        }) {
                            assert!(!t.galley.elided, "Clipped goal: {}", t.galley.job.text);
                            assert!(t.pos.x + t.galley.size().x <= s.clip_rect.right() + 1.0);
                        }
                        Some((t.galley.job.text.clone(), t.pos + t.galley.size() * 0.5))
                    } else {
                        None
                    }
                })
                .collect();
            (action, text)
        };
        let (_, first) = frame(vec![], &snapshot, true);
        for text in ["Farm pace", "Black King Bar", "0", "Blink Dagger"] {
            assert!(first.iter().any(|(s, _)| s == text), "Missing {text}");
        }
        assert!(
            !first
                .iter()
                .any(|(s, _)| s == "Next purchase" || s == "Quickbuy")
        );
        assert!(
            !first
                .iter()
                .any(|(s, _)| s == "Midnight Pulse" || s == "Black Hole")
        );
        let pointer = refresh.get();
        let button = |pressed| egui::Event::PointerButton {
            pos: pointer,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(
            vec![egui::Event::PointerMoved(pointer), button(true)],
            &snapshot,
            true,
        );
        let (action, _) = frame(vec![button(false)], &snapshot, true);
        assert!(matches!(
            action,
            Some(ClientCommand::RefreshOverlayPlan { match_id: 71 })
        ));
        frame(vec![button(true)], &snapshot, false);
        assert!(frame(vec![button(false)], &snapshot, false).0.is_none());
        snapshot.overlay_plan.as_mut().unwrap().generating = true;
        let (_, generating) = frame(vec![], &snapshot, true);
        assert!(generating.iter().any(|(s, _)| s == "Black King Bar"));
        assert!(!generating.iter().any(|(s, _)| s.contains("Other picks")));
        snapshot.overlay_ai_enabled = false;
        snapshot.overlay_plan.as_mut().unwrap().generating = false;
        crate::i18n::install(&ctx, Language::Russian);
        let (_, russian) = frame(vec![], &snapshot, true);
        assert!(!russian.iter().any(|(s, _)| s.contains("Другие варианты")));
        for text in [
            "Темп фарма",
            "0",
            "Black King Bar",
            "Займите позицию для начала боя.",
        ] {
            assert!(russian.iter().any(|(s, _)| s == text), "Missing {text}");
        }
        let purposes = [
            BuildPurpose::Pickoff,
            BuildPurpose::SaveAllies,
            BuildPurpose::Initiate,
            BuildPurpose::Farm,
        ];
        let buttons = purposes.map(|purpose| {
            let title = format!(
                "{} {}",
                glyph(purpose.icon()),
                purpose.label(Language::Russian)
            );
            russian
                .iter()
                .find(|(s, _)| s == &title)
                .expect("labeled icon button")
                .1
        });
        assert_eq!(buttons[0].y, buttons[1].y);
        assert_eq!(buttons[2].y, buttons[3].y);
        assert_eq!(buttons[0].y, buttons[2].y);
        assert!(!russian.iter().any(|(s, _)| s.contains("Фарм силы")));
        let target = buttons[1];
        frame(vec![egui::Event::PointerMoved(target)], &snapshot, true);
        let (_, hovered) = frame(vec![], &snapshot, true);
        assert!(hovered.iter().any(|(text, _)| {
            text.contains(BuildPurpose::SaveAllies.description(Language::Russian))
        }));
        let (_, passive) = frame(vec![egui::Event::PointerGone], &snapshot, false);
        assert!(
            !passive
                .iter()
                .any(|(text, _)| text == BuildPurpose::Pickoff.description(Language::Russian))
        );
        let click = |pressed| egui::Event::PointerButton {
            pos: target,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(vec![egui::Event::PointerMoved(target)], &snapshot, true);
        frame(vec![click(true)], &snapshot, true);
        assert!(matches!(frame(vec![click(false)], &snapshot,true).0,
            Some(ClientCommand::SelectBuildIntent {match_id:71,intent_id}) if intent_id=="save"));

        let old = &mut snapshot.overlay_plan.as_mut().unwrap().intents[0];
        old.purpose = None;
        old.purchases = vec![PurchaseOption {
            item: "blink".into(),
            reason: "Jump first.".into(),
            reason_ru: "Первым начните драку.".into(),
            reasons: Default::default(),
            cost: 2250,
        }];
        let (_, legacy) = frame(vec![egui::Event::PointerGone], &snapshot, false);
        assert!(
            legacy
                .iter()
                .any(|(s, _)| s == &format!("{} Blink Dagger", glyph("book-open")))
        );
        assert!(!legacy.iter().any(|(s, _)| s == "Первым начните драку."));
        assert!(!legacy.iter().any(|(s, _)| s.contains("Фарм силы")));
    }
}
