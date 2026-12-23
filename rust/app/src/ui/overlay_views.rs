//! One phase resolver and renderer for every external overlay view. Views consume
//! the same live snapshot; changing presentation never starts/stops telemetry.
use super::*;
use crate::icons::Icons;
use crate::overlay_dashboard::MINT;
use egui::{Align2, FontId, Rect, Sense};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum View {
    Party,
    Draft,
    Match,
    Pause,
}

fn resolve(raw: Option<&serde_json::Value>, paused_view: bool) -> View {
    let Some(raw) = raw else { return View::Party };
    match raw["map"]["game_state"].as_str() {
        Some(
            "DOTA_GAMERULES_STATE_HERO_SELECTION"
            | "DOTA_GAMERULES_STATE_STRATEGY_TIME"
            | "DOTA_GAMERULES_STATE_TEAM_SHOWCASE",
        ) => View::Draft,
        Some("DOTA_GAMERULES_STATE_PRE_GAME" | "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS") => {
            if paused_view {
                View::Pause
            } else {
                View::Match
            }
        }
        Some(_) => View::Party,
        None if raw["hero"]["name"]
            .as_str()
            .is_some_and(|name| !name.is_empty()) =>
        {
            if paused_view {
                View::Pause
            } else {
                View::Match
            }
        }
        _ => View::Party,
    }
}

#[derive(Clone)]
struct Picker {
    slot: u8,
    match_id: i64,
    query: String,
    anchor: Rect,
    focus: bool,
}
fn picker_id() -> egui::Id {
    egui::Id::new("overlay_hero_picker")
}

impl BuddyApp {
    pub(super) fn render_overlay_view(
        &mut self,
        ui: &mut egui::Ui,
        mut archive: Option<&mut archive_overlay::ArchiveOverlay>,
    ) -> Option<egui::Pos2> {
        let playback = archive.is_some();
        let mut note_corner = None;
        let snapshot = match archive.as_ref() {
            Some(a) => Some(a.view.clone()),
            None => self.snapshot.clone(),
        };
        let pause = match archive.as_mut() {
            Some(a) => &mut a.pause,
            None => &mut self.pause_review,
        };
        let fade = pause.transition(ui);
        let window = self.prefs.layouts.active_window().clone();
        let scene = super::overlay_view_rules::select(&window, snapshot.as_deref(), fade >= 0.5)
            .map(str::to_owned);
        let view = resolve(snapshot.as_ref().and_then(|s| s.live.as_ref()), fade >= 0.5);
        ui.multiply_opacity(if matches!(view, View::Match | View::Pause) {
            (2. * fade - 1.).abs()
        } else {
            1.
        });
        let interactive = playback || self.interactive;
        if scene.as_deref() == Some("match")
            && !playback
            && self.overlay_chat
            && !self.prefs.compact
        {
            self.chat_panel(ui, self.live_chat_match, None, None);
        } else {
            let namespace = format!("{}/{}", self.prefs.layouts.active, window.id);
            let mut state = std::mem::take(&mut self.prefs.block_state);
            let mut paused = match archive.as_mut() {
                Some(a) => std::mem::take(&mut a.pause),
                None => std::mem::take(&mut self.pause_review),
            };
            // Archive interactions have their own state and never update the live profile.
            let mut archive_state = archive.as_ref().map(|a| a.block_state.clone());
            let target_state = archive_state.as_mut().unwrap_or(&mut state);
            if namespace == "default/main" {
                target_state
                    .entry(format!("{namespace}/recommendations"))
                    .or_insert_with(|| {
                        archive
                            .as_ref()
                            .map_or(self.prefs.shop_expanded, |a| a.shop_expanded)
                    });
            }
            let expanded = super::overlay_composer::recommendations_visible(
                &window,
                "match",
                target_state,
                &namespace,
            );
            let compact = self.prefs.compact;
            let data = super::overlay_contract::Evaluation::new(&window, snapshot.as_deref());
            let mut cx = super::overlay_composer::RenderContext {
                app: self,
                snapshot: snapshot.clone(),
                pause: &mut paused,
                state: target_state,
                namespace,
                interactive,
                playback,
                preview: false,
                editing: false,
                compact,
                expanded,
                fraction: if expanded { 1. } else { 0. },
                note_corner: None,
                rects: vec![],
                layers: vec![],
                root_layer: None,
                intrinsic: Default::default(),
                origins: Default::default(),
                layout_rects: Default::default(),
                data,
            };
            if let Some(scene) = scene.as_deref() {
                super::overlay_composer::render(ui, &window, scene, &mut cx);
            }
            let expanded = super::overlay_composer::recommendations_visible(
                &window,
                "match",
                cx.state,
                &cx.namespace,
            );
            note_corner = cx.note_corner;
            self.prefs.block_state = state;
            match archive.as_mut() {
                Some(a) => {
                    a.pause = paused;
                    a.shop_expanded = expanded;
                    a.block_state = archive_state.unwrap();
                }
                None => {
                    self.pause_review = paused;
                    if self.prefs.shop_expanded != expanded {
                        self.prefs.shop_expanded = expanded;
                    }
                }
            }
            if playback {
                return None;
            }
            let request_id = egui::Id::new("draft_picker_request");
            if let Some(anchor) = ui.ctx().data(|d| d.get_temp::<Rect>(request_id)) {
                ui.ctx().data_mut(|d| d.remove::<Rect>(request_id));
                let roster = snapshot.as_ref().and_then(|s| s.live.as_ref());
                let slot = (0..10u8)
                    .find(|slot| {
                        roster.is_none_or(|r| r["dk2b_draft"][slot.to_string()]["hero"].is_null())
                    })
                    .unwrap_or(0);
                self.open_picker(ui, slot, anchor);
            }
        }
        if !playback {
            self.hero_picker(ui);
        }
        note_corner
    }

    fn open_picker(&self, ui: &egui::Ui, slot: u8, anchor: Rect) {
        if let Some(match_id) = self.snapshot.as_ref().and_then(|s| s.live_match_id) {
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    picker_id(),
                    Picker {
                        slot,
                        match_id,
                        query: String::new(),
                        anchor,
                        focus: true,
                    },
                )
            });
        }
    }

    pub(super) fn party_view(&mut self, ui: &mut egui::Ui, snapshot: Option<&UiSnapshot>) {
        let Some(snapshot) = snapshot else {
            ui.label(i18n::tr(ui, "Connecting…"));
            return;
        };
        party::overlay_roster(ui, &mut self.icons, snapshot);
    }

    pub(super) fn draft_view(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: Option<&UiSnapshot>,
        editable: bool,
    ) {
        ui.spacing_mut().item_spacing = egui::vec2(2., 3.);
        let raw = snapshot.and_then(|s| s.live.as_ref());
        if let Some((slot, rect)) = self.draft_strip(ui, raw, None, editable) {
            self.open_picker(ui, slot, rect);
        }
        if let Some(raw) = raw {
            self.show_unslotted_picks(ui, raw);
        }
    }

    fn draft_strip(
        &mut self,
        ui: &mut egui::Ui,
        raw: Option<&serde_json::Value>,
        selected: Option<u8>,
        editable: bool,
    ) -> Option<(u8, Rect)> {
        let width = ui.available_width();
        let gap = 8.;
        let team_width = (width - gap) / 2.;
        let cell = ((team_width - 4.) / 5.).max(1.);
        let height = cell.clamp(12., 28.);
        let (bounds, _) = ui.allocate_exact_size(egui::vec2(width, height + 15.), Sense::hover());
        let mut clicked = None;
        for (team, title, color) in [
            (0, "Radiant", MINT),
            (1, "Dire", Color32::from_rgb(225, 152, 140)),
        ] {
            let x = bounds.left() + f32::from(team) * (team_width + gap);
            ui.painter().text(
                egui::pos2(x, bounds.top()),
                Align2::LEFT_TOP,
                title,
                FontId::proportional(10.),
                color,
            );
            for index in 0..5 {
                let slot = team * 5 + index;
                let rect = Rect::from_min_size(
                    egui::pos2(x + f32::from(index) * (cell + 1.), bounds.top() + 15.),
                    egui::vec2(cell, height),
                );
                let response = ui.interact(
                    rect,
                    ui.id().with(("draft_slot", slot)),
                    if editable {
                        Sense::click()
                    } else {
                        Sense::hover()
                    },
                );
                let hero = raw.and_then(|r| r["dk2b_draft"][slot.to_string()]["hero"].as_str());
                hero_tile(
                    ui,
                    &mut self.icons,
                    rect,
                    hero,
                    slot,
                    selected == Some(slot) || response.hovered(),
                );
                if hero.is_some() {
                    let badge = Rect::from_min_size(
                        rect.left_bottom() - egui::vec2(0., 10.),
                        egui::vec2(9., 10.),
                    );
                    ui.painter()
                        .rect_filled(badge, 1., Color32::from_black_alpha(215));
                    ui.painter().text(
                        badge.center(),
                        Align2::CENTER_CENTER,
                        (index + 1).to_string(),
                        FontId::monospace(8.),
                        Color32::WHITE,
                    );
                }
                if response.clicked() {
                    clicked = Some((slot, rect));
                }
                if let Some(id) = hero {
                    response.hud_hover(crate::history_row::hero_name(
                        id,
                        &self.chat_text,
                        lang(ui),
                    ));
                } else if editable {
                    response.hud_hover(i18n::tr(ui, "Click a slot to choose a hero"));
                }
            }
        }
        clicked
    }

    fn show_unslotted_picks(&self, ui: &mut egui::Ui, raw: &serde_json::Value) {
        for (radiant, label) in [(true, "Radiant"), (false, "Dire")] {
            let names: Vec<_> = crate::observed_enemies::draft_candidates(raw, radiant)
                .into_iter()
                .filter(|hero| !(0..10).any(|n| raw["dk2b_draft"][n.to_string()]["hero"] == *hero))
                .map(|hero| crate::history_row::hero_name(hero, &self.chat_text, lang(ui)))
                .collect();
            if !names.is_empty() {
                ui.small(format!("{label} · {}", names.join(", ")));
            }
        }
    }

    fn hero_picker(&mut self, ui: &mut egui::Ui) {
        let Some(mut picker) = ui.ctx().data(|d| d.get_temp::<Picker>(picker_id())) else {
            return;
        };
        let Some(live_id) = self.snapshot.as_ref().and_then(|s| s.live_match_id) else {
            // A loading packet can briefly suspend the live view during the showcase.
            return;
        };
        if live_id != picker.match_id {
            ui.ctx().data_mut(|d| d.remove::<Picker>(picker_id()));
            return;
        }
        let mut close = false;
        let mut chosen: Option<Option<String>> = None;
        let ctx = ui.ctx().clone();
        let parent_viewport = ctx.viewport_id();
        crate::overlay_tooltip::interactive(&ctx, picker.anchor, picker_id(), |card| {
            card.spacing_mut().item_spacing = egui::vec2(2., 2.);
            let snapshot = self.snapshot.clone();
            let raw = snapshot.as_ref().and_then(|s| s.live.as_ref());
            let pick = raw.map(|r| &r["dk2b_draft"][picker.slot.to_string()]);
            let confirmed = pick.is_some_and(|v| v["ordered"] == true);
            let name = pick
                .and_then(|v| v["hero"].as_str())
                .map(|id| crate::history_row::hero_name(id, &self.chat_text, lang(card)));
            card.horizontal(|card| {
                card.strong(i18n::tr(card, "Draft"));
                card.with_layout(egui::Layout::right_to_left(egui::Align::Center), |card| {
                    if card
                        .add(egui::Button::new(crate::phosphor::glyph("x")).frame(false))
                        .on_hover_text(i18n::tr(card, "Close"))
                        .clicked()
                    {
                        close = true;
                    }
                    if card
                        .add_enabled(
                            name.is_some() && !confirmed,
                            egui::Button::new(i18n::tr(card, "Clear slot")).frame(false),
                        )
                        .clicked()
                    {
                        chosen = Some(None);
                    }
                });
            });
            if let Some((slot, _)) = self.draft_strip(card, raw, Some(picker.slot), true) {
                picker.slot = slot;
                picker.query.clear();
                picker.focus = true;
            }
            let pick = raw.map(|r| &r["dk2b_draft"][picker.slot.to_string()]);
            let confirmed = pick.is_some_and(|v| v["ordered"] == true);
            let hero = pick
                .and_then(|v| v["hero"].as_str())
                .map(|id| crate::history_row::hero_name(id, &self.chat_text, lang(card)));
            let position = format!(
                "{} {}",
                if picker.slot < 5 { "Radiant" } else { "Dire" },
                picker.slot % 5 + 1
            );
            card.add(
                egui::Label::new(format!(
                    "{} · {}",
                    position,
                    hero.as_deref().unwrap_or(i18n::tr(card, "Choose a hero"))
                ))
                .truncate(),
            );
            if card.input(|i| i.key_pressed(egui::Key::Escape)) {
                close = true;
            }
            if confirmed {
                card.small(i18n::tr(card, "Confirmed by Dota"));
                return;
            }
            let search = card.make_persistent_id("draft_hero_search");
            crate::overlay_tooltip::focus_field(card, parent_viewport, search, &mut picker.focus);
            let field = card.add(
                egui::TextEdit::singleline(&mut picker.query)
                    .id(search)
                    .hint_text(i18n::tr(card, "Search heroes"))
                    .desired_width(f32::INFINITY),
            );
            let query = picker.query.trim().to_lowercase();
            let aliases: Vec<String> = self
                .chat_text
                .shared_catalog()
                .read()
                .map(|catalog| {
                    catalog
                        .mentions(&query)
                        .into_iter()
                        .filter(|m| m.entity.kind == "heroes")
                        .map(|m| m.entity.name)
                        .collect()
                })
                .unwrap_or_default();
            let mut heroes: Vec<_> = crate::draft::heroes()
                .map(|id| {
                    (
                        id,
                        crate::history_row::hero_name(id, &self.chat_text, i18n::lang(card)),
                    )
                })
                .filter(|(id, name)| {
                    query.is_empty()
                        || aliases.iter().any(|alias| alias == id)
                        || id.contains(&query.replace(' ', "_"))
                        || name.to_lowercase().contains(&query)
                })
                .collect();
            let candidates = raw
                .map(|r| crate::observed_enemies::draft_candidates(r, picker.slot < 5))
                .unwrap_or_default();
            heroes.sort_by_key(|(id, name)| {
                (
                    !name.to_lowercase().starts_with(&query),
                    !candidates.contains(id),
                    name.to_lowercase(),
                )
            });
            let enter = (field.has_focus() || field.lost_focus())
                && card.input(|i| i.key_pressed(egui::Key::Enter));
            if enter && let Some((hero, _)) = heroes.first() {
                chosen = Some(Some((*hero).into()));
            }
            if card.input(|i| i.key_pressed(egui::Key::Escape)) {
                close = true;
            }
            egui::ScrollArea::vertical()
                .max_height(185.)
                .show(card, |card| {
                    let columns = ((card.available_width() + 2.) / 32.).floor().max(1.) as usize;
                    for row in heroes.chunks(columns) {
                        card.horizontal(|card| {
                            for (hero, title) in row {
                                let (rect, response) =
                                    card.allocate_exact_size(egui::vec2(30., 23.), Sense::click());
                                hero_tile(
                                    card,
                                    &mut self.icons,
                                    rect,
                                    Some(hero),
                                    0,
                                    response.hovered(),
                                );
                                if response.on_hover_text(title).clicked() {
                                    chosen = Some(Some((*hero).into()));
                                }
                            }
                        });
                    }
                    if heroes.is_empty() {
                        card.weak(i18n::tr(card, "No heroes found"));
                    }
                });
        });
        if let Some(hero) = chosen {
            let clearing = hero.is_none();
            self.send(ClientCommand::SetDraftHero {
                match_id: picker.match_id,
                slot: picker.slot,
                hero,
            });
            picker.query.clear();
            let next = (1..10)
                .map(|offset| (picker.slot + offset) % 10)
                .find(|slot| {
                    self.snapshot
                        .as_ref()
                        .and_then(|s| s.live.as_ref())
                        .is_none_or(|raw| raw["dk2b_draft"][slot.to_string()]["hero"].is_null())
                });
            if !clearing {
                if let Some(next) = next {
                    picker.slot = next;
                } else {
                    close = true;
                }
            }
            picker.focus = true;
        }
        ctx.data_mut(|d| {
            if close {
                d.remove::<Picker>(picker_id());
            } else {
                d.insert_temp(picker_id(), picker);
            }
        });
    }
}

pub(super) fn hero_tile(
    ui: &egui::Ui,
    icons: &mut Icons,
    rect: Rect,
    hero: Option<&str>,
    slot: u8,
    hovered: bool,
) {
    ui.painter()
        .rect_filled(rect, 1., Color32::from_rgb(25, 32, 42));
    if let Some(texture) = hero.and_then(|id| icons.get(ui.ctx(), "heroes", id)) {
        let size = texture.size_vec2();
        let aspect = rect.aspect_ratio() / (size.x / size.y);
        let uv = if aspect < 1. {
            Rect::from_min_max(
                egui::pos2((1. - aspect) / 2., 0.),
                egui::pos2((1. + aspect) / 2., 1.),
            )
        } else {
            Rect::from_min_max(
                egui::pos2(0., (1. - 1. / aspect) / 2.),
                egui::pos2(1., (1. + 1. / aspect) / 2.),
            )
        };
        ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
    } else {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            hero.map(|s| s.chars().take(3).collect::<String>())
                .unwrap_or_else(|| (slot % 5 + 1).to_string()),
            FontId::proportional(8.),
            Color32::LIGHT_GRAY,
        );
    }
    ui.painter().rect_stroke(
        rect,
        1.,
        egui::Stroke::new(
            if hovered { 1.5_f32 } else { 0.6_f32 },
            if hovered {
                MINT
            } else if slot < 5 {
                Color32::from_rgb(80, 120, 90)
            } else {
                Color32::from_rgb(140, 80, 70)
            },
        ),
        egui::StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn all_views_share_one_phase_resolver_and_dismissed_pause_returns_to_match() {
        assert_eq!(resolve(None, false), View::Party);
        for phase in ["HERO_SELECTION", "STRATEGY_TIME", "TEAM_SHOWCASE"] {
            assert_eq!(
                resolve(
                    Some(&json!({"map":{"game_state":format!("DOTA_GAMERULES_STATE_{phase}")}})),
                    true
                ),
                View::Draft
            );
        }
        let raw =
            json!({"map":{"game_state":"DOTA_GAMERULES_STATE_GAME_IN_PROGRESS","paused":true}});
        assert_eq!(resolve(Some(&raw), true), View::Pause);
        assert_eq!(resolve(Some(&raw), false), View::Match);
    }
    #[test]
    fn party_and_draft_fit_both_widths_and_picker_search_assigns_the_selected_slot() {
        let (mut app, commands, _directory) = super::super::review_layout_tests::archived_app();
        let ctx = egui::Context::default();
        crate::ui::install_font(&ctx);
        app.interactive = true;
        for width in [184., 320.] {
            for phase in [None, Some("DOTA_GAMERULES_STATE_HERO_SELECTION")] {
                let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
                snapshot.live_match_id = Some(1);
                snapshot.live = phase.map(
                    |phase| json!({"map":{"game_state":phase},"player":{"team_name":"radiant"}}),
                );
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 500.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            app.render_overlay_view(ui, None);
                            assert!(ui.min_rect().right() <= width + 1.);
                        });
                    },
                );
            }
        }
        ctx.data_mut(|d| {
            d.insert_temp(
                picker_id(),
                Picker {
                    slot: 6,
                    match_id: 1,
                    query: String::new(),
                    anchor: Rect::from_min_size(egui::pos2(10., 10.), egui::vec2(20., 20.)),
                    focus: true,
                },
            )
        });
        let mut run = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.hero_picker(ui));
                },
            );
        };
        run(vec![]);
        run(vec![]);
        run(vec![egui::Event::Text("lion".into())]);
        assert_eq!(
            ctx.data(|d| d.get_temp::<Picker>(picker_id()))
                .unwrap()
                .query,
            "lion"
        );
        run(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }]);
        assert!(commands.try_iter().any(|c|matches!(c,ClientCommand::SetDraftHero{match_id:1,slot:6,hero:Some(hero)} if hero=="lion")));
    }
}
