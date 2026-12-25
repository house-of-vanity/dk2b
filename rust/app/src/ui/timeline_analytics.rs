//! Observed acquisition and death details for the replay rail. These markers
//! are tied to recorded samples, never inferred purchase/cast timestamps.
use super::{GREEN, MUTED, clock_label};
use crate::{
    chat_text::ChatText,
    i18n::{Language, lang, tr},
    icons::Icons,
    model::{LocalCombatEvent, LocalCombatKind},
    store::{
        activity_analytics::ItemMoment,
        death_analytics::{DeathMoment, DeathSpell, DeathSpellStatus},
    },
};
use eframe::egui::{
    self, Align2, Color32, FontId, Rect, Sense, Stroke, Ui, pos2, vec2,
};

pub(super) struct Analytics<'a> {
    pub(super) items: &'a [ItemMoment],
    pub(super) deaths: &'a [DeathMoment],
    pub(super) icons: &'a mut Icons,
    pub(super) chat: &'a ChatText,
    pub(super) local_hero: Option<&'a str>,
}

pub(super) const ITEM_HEIGHT: f32 = 23.;
const ITEM_WIDTH: f32 = 24.;
const PORTRAIT_RADIUS: f32 = 9.;
const GOLD: Color32 = Color32::from_rgb(244, 200, 108);
const BLUE: Color32 = Color32::from_rgb(100, 174, 255);
const RED: Color32 = Color32::from_rgb(255, 139, 143);

fn in_range(clock: f64, first: f64, last: f64) -> bool {
    clock.is_finite()
        && clock >= first
        && (clock <= last || (last.fract() == 0. && clock.floor() == last))
}

pub(super) fn any_items(items: &[ItemMoment], first: f64, last: f64) -> bool {
    items.iter().any(|item| in_range(item.clock, first, last))
}

fn item_title(chat: &ChatText, kind: &str, name: &str) -> String {
    chat.with_definition(kind, name, |def| {
        def.and_then(|def| {
            ["dname", "localized_name"]
                .into_iter()
                .filter_map(|key| def.get(key).and_then(|v| v.as_str()))
                .find(|s| !s.trim().is_empty())
        })
        .map(str::to_owned)
        .unwrap_or_else(|| crate::entities::hero_title(name))
    })
}

/// Shared row for acquisition overflow and colliding item timeline events.
/// Keep the item recognizable even when the asset is still loading.
pub(super) fn item_menu_row(
    ui: &mut Ui,
    item: &ItemMoment,
    icons: &mut Icons,
    chat: &ChatText,
) -> egui::Response {
    let name = item.item.trim_start_matches("item_");
    let title = item_title(chat, "items", name);
    let time = clock_label(item.clock);
    let label = format!("{time}  {title}");
    let response = if let Some(texture) = icons.get(ui.ctx(), "items", name) {
        let size = crate::icons::fitted_rect(
            Rect::from_min_size(egui::Pos2::ZERO, vec2(34., 23.)),
            texture.size_vec2(),
        )
        .size();
        ui.add(egui::Button::image_and_text(
            egui::Image::new(&texture).fit_to_exact_size(size),
            label,
        ))
    } else {
        ui.button(format!("{}  {label}", initials(name)))
    };
    response.on_hover_text(format!(
        "{time}  {title}\n{}",
        tr(ui, "First observed in inventory")
    ))
}

fn initials(name: &str) -> String {
    name.split('_')
        .filter_map(|part| part.chars().next())
        .take(3)
        .collect::<String>()
        .to_uppercase()
}

/// Draw a circular, center-cropped item portrait, rather than a rectangular
/// icon or a guess about the item based on its name.
fn portrait(
    ui: &Ui,
    center: egui::Pos2,
    radius: f32,
    image: Option<&egui::TextureHandle>,
    fallback: &str,
) {
    ui.painter()
        .circle_filled(center, radius, Color32::from_rgb(39, 46, 57));
    if let Some(image) = image {
        let size = image.size_vec2();
        let short = size.x.min(size.y);
        let mut mesh = egui::Mesh::with_texture(image.id());
        mesh.vertices.push(egui::epaint::Vertex {
            pos: center,
            uv: pos2(0.5, 0.5),
            color: Color32::WHITE,
        });
        // Texture coordinates are cropped along their long axis, avoiding
        // distortion of rectangular Dota inventory art.
        for i in 0..=32 {
            let a = i as f32 * std::f32::consts::TAU / 32.;
            let [sin, cos] = [a.sin(), a.cos()];
            mesh.vertices.push(egui::epaint::Vertex {
                pos: center + vec2(cos, sin) * radius,
                uv: pos2(
                    0.5 + 0.5 * cos * short / size.x.max(1.),
                    0.5 + 0.5 * sin * short / size.y.max(1.),
                ),
                color: Color32::WHITE,
            });
            if i < 32 {
                mesh.add_triangle(0, i + 1, i + 2);
            }
        }
        ui.painter().add(egui::Shape::mesh(mesh));
    } else {
        ui.painter().text(
            center,
            Align2::CENTER_CENTER,
            initials(fallback),
            FontId::proportional(8.),
            MUTED,
        );
    }
    ui.painter()
        .circle_stroke(center, radius, Stroke::new(1.0_f32, GOLD));
}

fn item_row(ui: &mut Ui, analytics: &mut Analytics<'_>, item: &ItemMoment) {
    let name = item.item.trim_start_matches("item_");
    let texture = analytics.icons.get(ui.ctx(), "items", name);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(19., 19.), Sense::hover());
        portrait(ui, r.center(), 8., texture.as_ref(), name);
        ui.vertical(|ui| {
            ui.label(item_title(analytics.chat, "items", name));
            ui.small(format!(
                "{}  {}",
                clock_label(item.clock),
                tr(ui, "First observed in inventory")
            ));
        });
    });
}

/// Markers that collide in screen space share one clickable anchor. All
/// individual timestamps remain available in the menu and retain their ticks.
fn grouped_centers(centers: &[f32], width: f32) -> Vec<std::ops::Range<usize>> {
    let mut groups = vec![];
    let mut from = 0;
    while from < centers.len() {
        let anchor = centers[from];
        let mut to = from + 1;
        while to < centers.len() && centers[to] - anchor < width {
            to += 1;
        }
        groups.push(from..to);
        from = to;
    }
    groups
}

pub(super) fn items(
    ui: &mut Ui,
    lane: Rect,
    [first, last]: [f64; 2],
    x: impl Fn(f64) -> f32,
    analytics: &mut Analytics<'_>,
) -> Option<f64> {
    let mut visible: Vec<_> = analytics
        .items
        .iter()
        .filter(|item| in_range(item.clock, first, last))
        .collect();
    visible.sort_by(|a, b| a.clock.total_cmp(&b.clock));
    let width = ITEM_WIDTH.min(lane.width()).max(0.);
    if width <= 0. || visible.is_empty() {
        return None;
    }
    let half = width / 2.;
    let centers: Vec<_> = visible
        .iter()
        .map(|item| x(item.clock).clamp(lane.left() + half, lane.right() - half))
        .collect();
    let mut seek = None;
    for group in grouped_centers(&centers, width) {
        let anchor = centers[group.start];
        let items = &visible[group.clone()];
        for item in items {
            let tick = x(item.clock);
            ui.painter().vline(
                tick,
                (lane.bottom() - 4.)..=lane.bottom(),
                Stroke::new(1.0_f32, GOLD),
            );
        }
        let area = Rect::from_center_size(
            pos2(anchor, lane.center().y - 1.5),
            vec2(width, ITEM_HEIGHT - 3.),
        );
        let response = ui.interact(
            area,
            ui.id().with(("history_acquisition", group.start)),
            Sense::click(),
        );
        let item = items[0];
        let name = item.item.trim_start_matches("item_");
        let title = if items.len() == 1 {
            format!(
                "{}  {}",
                item_title(analytics.chat, "items", name),
                clock_label(item.clock)
            )
        } else {
            format!("{} ({})", tr(ui, "Item acquisitions"), items.len())
        };
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &title)
        });
        let radius = PORTRAIT_RADIUS.min(half);
        if response.hovered() || response.has_focus() {
            ui.painter().circle_filled(
                area.center(),
                radius + 2.,
                ui.visuals().widgets.hovered.bg_fill,
            );
        }
        let texture = analytics.icons.get(ui.ctx(), "items", name);
        portrait(ui, area.center(), radius, texture.as_ref(), name);
        if items.len() > 1 {
            let badge = area.right_bottom() - vec2(3., 3.);
            ui.painter()
                .circle_filled(badge, 6., Color32::from_rgb(27, 31, 40));
            ui.painter().text(
                badge,
                Align2::CENTER_CENTER,
                items.len().to_string(),
                FontId::proportional(9.),
                GOLD,
            );
            egui::Popup::menu(&response).show(|ui| {
                egui::ScrollArea::vertical()
                    .max_height(230.)
                    .show(ui, |ui| {
                        for item in items {
                            if item_menu_row(ui, item, analytics.icons, analytics.chat).clicked() {
                                seek = Some(item.clock.clamp(first, last));
                                ui.close();
                            }
                        }
                    });
            });
        } else if response.clicked() {
            seek = Some(item.clock.clamp(first, last));
        }
        response.on_hover_ui(|ui| {
            ui.set_max_width(260.);
            if items.len() > 1 {
                ui.strong(&title);
            }
            for item in items.iter().take(5) {
                item_row(ui, analytics, item);
            }
            if items.len() > 1 {
                ui.weak(tr(ui, "Choose a moment"));
            }
        });
    }
    seek
}

/// Deaths are sampled on the recorder clock while combat events can carry a
/// fractional event timestamp. Match a nearby observation, not a distant life
/// or a future spell state. Ambiguous equal-distance matches are not shown.
fn matching_death<'a>(
    event: &LocalCombatEvent,
    deaths: &'a [DeathMoment],
) -> Option<&'a DeathMoment> {
    if !matches!(event.kind, LocalCombatKind::Death) || !event.clock.is_finite() {
        return None;
    }
    let mut best: Option<(&DeathMoment, f64)> = None;
    let mut tie = false;
    for d in deaths {
        let distance = (event.clock - d.clock).abs();
        if !distance.is_finite() || distance > 3. {
            continue;
        }
        match best {
            None => {
                best = Some((d, distance));
                tie = false;
            }
            Some((_, min)) if distance < min => {
                best = Some((d, distance));
                tie = false;
            }
            Some((_, min)) if distance == min => tie = true,
            _ => {}
        }
    }
    if tie { None } else { best.map(|(d, _)| d) }
}

fn ready_span(min: Option<f64>, max: Option<f64>, language: Language) -> Option<String> {
    let lower = min.filter(|t| t.is_finite() && *t >= 0.)?;
    let lo = lower.floor();
    let unit = language.text("s");
    if let Some(upper) = max.filter(|t| t.is_finite() && *t >= lower) {
        let hi = upper.ceil();
        if hi == lo {
            Some(format!("{lo:.0} {unit}"))
        } else {
            Some(format!("{lo:.0}\u{2013}{hi:.0} {unit}"))
        }
    } else if lo > 0. {
        // Round down the lower bound to avoid claiming readiness before it
        // was observed. No guessed upper bound for left-censored intervals.
        Some(format!("\u{2265}{lo:.0} {unit}"))
    } else {
        None
    }
}

fn spell_state(spell: &DeathSpell, language: Language) -> Option<(String, Color32)> {
    use DeathSpellStatus::*;
    let key = match spell.status {
        Ready => "Ready",
        Cooldown => "Cooldown",
        NoMana => "Not enough mana",
        Disabled => "Unavailable",
        Passive => "Passive",
        Unlearned => "Not learned",
        Unknown => return None,
    };
    let mut text = language.text(key).to_owned();
    let color = match spell.status {
        Ready => GREEN,
        Cooldown => GOLD,
        NoMana => BLUE,
        Disabled => RED,
        _ => MUTED,
    };
    if matches!(spell.status, Cooldown) {
        if spell
            .cooldown_remaining
            .is_some_and(|s| s.is_finite() && s > 0.)
        {
            // Exact seconds are rendered over the same radial icon as the HUD.
            text.clear();
        } else {
            text = language.text("Cooldown unknown").into();
        }
    }
    if matches!(spell.status, Ready)
        && let Some(span) = ready_span(spell.ready_elapsed_min, spell.ready_elapsed_max, language)
    {
        text.push_str(" \u{00b7} ");
        text.push_str(&language.format("Cooldown ended {0} ago (observed)", &[span]));
    }
    Some((text, color))
}

fn spell_icon(ui: &mut Ui, analytics: &mut Analytics<'_>, spell: &DeathSpell) {
    use crate::readiness::State;
    use DeathSpellStatus::*;
    let status = match spell.status {
        Cooldown => spell
            .cooldown_remaining
            .filter(|s| s.is_finite() && *s > 0.)
            .map(State::Cooldown)
            .unwrap_or(State::Unknown),
        NoMana => State::NoMana(None),
        Unlearned => State::Unlearned,
        Passive => State::Passive,
        Disabled => State::Disabled,
        Unknown => State::Unknown,
        Ready => State::Ready,
    };
    let (r, _) = ui.allocate_exact_size(vec2(29., 29.), Sense::hover());
    let observed = serde_json::json!({"max_cooldown": spell.cooldown_total, "level": spell.level});
    let duration =
        crate::overlay_dashboard::cooldown_duration(&observed, analytics.chat, &spell.name);
    crate::overlay_dashboard::spell_art(ui, &spell.name, &status, duration, r, analytics.icons);
}
pub(super) fn death_details(ui: &mut Ui, event: &LocalCombatEvent, analytics: &mut Analytics<'_>) {
    let Some(death) = matching_death(event, analytics.deaths) else {
        return;
    };
    let language = lang(ui);
    let spells: Vec<_> = death
        .spells
        .iter()
        .filter_map(|spell| {
            let (text, color) = spell_state(spell, language)?;
            Some((spell, text, color))
        })
        .collect();
    let position = death
        .x
        .filter(|x| x.is_finite())
        .zip(death.y.filter(|y| y.is_finite()));
    if death.gold.is_none() && position.is_none() && spells.is_empty() {
        return;
    }
    ui.separator();
    if death.estimated && death.clock.is_finite() {
        ui.small(language.format("First observed dead at {0}", &[clock_label(death.clock)]));
    }
    // The state comes from the last alive packet, which need not have the
    // same timestamp as the death event itself.
    if let Some(at) = death.observed_clock.filter(|clock| clock.is_finite()) {
        ui.small(language.format("Last observed alive at {0}", &[clock_label(at)]));
    }
    if let Some(gold) = death.gold {
        ui.small(format!("{}: {gold}", tr(ui, "Gold")));
    }
    if let Some((x, y)) = position {
        ui.small(format!("{}: ({x:.0}, {y:.0})", tr(ui, "Position")));
    }
    if !spells.is_empty() {
        ui.strong(tr(ui, "Spell status at death"));
        for (spell, state, color) in spells {
            ui.horizontal(|ui| {
                spell_icon(ui, analytics, spell);
                ui.vertical(|ui| {
                    let mut title = item_title(analytics.chat, "abilities", &spell.name);
                    if let Some(level) = spell.level {
                        title.push_str(&format!(" \u{00b7} {} {level}", tr(ui, "Level")));
                    }
                    ui.label(egui::RichText::new(title).small());
                    if !state.is_empty() {
                        ui.label(egui::RichText::new(state).small().color(color));
                    }
                });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouping_uses_anchor_and_keeps_every_timestamp() {
        assert_eq!(
            grouped_centers(&[10., 10., 19., 35., 60.], 24.),
            vec![0..3, 3..4, 4..5]
        );
        assert_eq!(grouped_centers(&[10., 34.], 24.), vec![0..1, 1..2]);
        assert!(grouped_centers(&[], 24.).is_empty());
    }

    #[test]
    fn readiness_bounds_are_conservative_and_unknown_is_not_guessed() {
        let l = Language::default();
        assert_eq!(
            ready_span(Some(2.9), Some(5.1), l),
            Some(format!("2\u{2013}6 {}", l.text("s")))
        );
        assert_eq!(
            ready_span(Some(4.9), None, l),
            Some(format!("\u{2265}4 {}", l.text("s")))
        );
        assert_eq!(ready_span(Some(0.), None, l), None);
        assert_eq!(ready_span(None, Some(10.), l), None);
        assert_eq!(ready_span(Some(f64::NAN), None, l), None);
    }

    #[test]
    fn visible_items_include_fractional_final_clock_not_nonfinite() {
        assert!(in_range(10.8, 1., 10.));
        assert!(!in_range(11., 1., 10.));
        assert!(!in_range(f64::NAN, 1., 10.));
    }

    #[test]
    fn skull_evidence_matches_only_near_unique_death_events() {
        let mut event = LocalCombatEvent {
            clock: 100.,
            kind: LocalCombatKind::Death,
            other_slot: None,
        };
        let moments = [
            DeathMoment {
                clock: 99.,
                ..Default::default()
            },
            DeathMoment {
                clock: 101.,
                ..Default::default()
            },
        ];
        assert!(matching_death(&event, &moments).is_none());
        event.clock = 101.2;
        assert_eq!(
            matching_death(&event, &moments).map(|d| d.clock),
            Some(101.)
        );
        event.clock = 105.;
        assert!(matching_death(&event, &moments).is_none());
        event.clock = 101.;
        event.kind = LocalCombatKind::Kill;
        assert!(matching_death(&event, &moments).is_none());
    }

    #[test]
    fn only_known_spell_states_are_displayed() {
        let l = Language::default();
        assert!(spell_state(&DeathSpell::default(), l).is_none());
        let mut spell = DeathSpell {
            status: DeathSpellStatus::Ready,
            ready_elapsed_min: Some(12.),
            ready_elapsed_max: None,
            ..Default::default()
        };
        let (ready, color) = spell_state(&spell, l).unwrap();
        assert!(ready.contains(l.text("Ready")));
        assert!(ready.contains("\u{2265}12"));
        assert_eq!(color, GREEN);
        spell.status = DeathSpellStatus::Cooldown;
        spell.cooldown_remaining = Some(3.2);
        assert!(spell_state(&spell, l).unwrap().0.is_empty());
        spell.cooldown_remaining = None;
        assert_eq!(
            spell_state(&spell, l).unwrap().0,
            l.text("Cooldown unknown")
        );
        spell.status = DeathSpellStatus::NoMana;
        assert_eq!(spell_state(&spell, l).unwrap().0, l.text("Not enough mana"));
    }

    #[test]
    fn death_spell_cooldown_uses_shared_radial_sector_and_seconds() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let chat = ChatText::new(dir.path().to_owned());
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let mut analytics = Analytics {
            items: &[],
            deaths: &[],
            icons: &mut icons,
            chat: &chat,
            local_hero: None,
        };
        let spell = DeathSpell {
            name: "sniper_shrapnel".into(),
            status: DeathSpellStatus::Cooldown,
            cooldown_remaining: Some(3.2),
            cooldown_total: Some(10.),
            ..Default::default()
        };
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| spell_icon(ui, &mut analytics, &spell));
        });
        assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Mesh(mesh) if mesh.vertices.len() > 3 && mesh.vertices[0].color == Color32::from_black_alpha(170))));
        assert!(
            output.shapes.iter().any(
                |s| matches!(&s.shape, egui::Shape::Text(text) if text.galley.job.text == "4")
            )
        );
    }
    #[test]
    fn clicking_a_single_item_portrait_seeks_its_observation() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let chat = ChatText::new(dir.path().to_owned());
        // No game asset server is necessary for the fallback portrait.
        let mut config = crate::config::Config::default();
        config.port = 0;
        let mut icons = Icons::new(config);
        let moments = [ItemMoment {
            clock: 45.,
            item: "item_blink".into(),
        }];
        let mut analytics = Analytics {
            items: &moments,
            deaths: &[],
            icons: &mut icons,
            chat: &chat,
            local_hero: None,
        };
        let mut point = egui::Pos2::ZERO;
        let mut chosen = None;
        let mut frame = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(320., 120.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let (lane, _) =
                            ui.allocate_exact_size(vec2(260., ITEM_HEIGHT), Sense::hover());
                        let x = |t| lane.left() + lane.width() * (t / 100.) as f32;
                        point = pos2(x(45.), lane.center().y - 1.5);
                        if let Some(clock) = items(ui, lane, [0., 100.], x, &mut analytics) {
                            chosen = Some(clock);
                        }
                    });
                },
            );
            point
        };
        let pointer = frame(vec![]);
        frame(vec![egui::Event::PointerMoved(pointer)]);
        for pressed in [true, false] {
            frame(vec![egui::Event::PointerButton {
                pos: pointer,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        assert_eq!(chosen, Some(45.));
    }
}
