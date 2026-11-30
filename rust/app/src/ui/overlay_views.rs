//! One phase resolver and renderer for every external overlay view. Views consume
//! the same live snapshot; changing presentation never starts/stops telemetry.
use super::*;
use crate::icons::Icons;
use crate::overlay_dashboard::MINT;
use egui::{Align2, FontId, Rect, RichText, Sense};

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
    ) {
        let playback = archive.is_some();
        let snapshot = match archive.as_ref() {
            Some(a) => Some(a.view.clone()),
            None => self.snapshot.clone(),
        };
        let pause = match archive.as_mut() {
            Some(a) => &mut a.pause,
            None => &mut self.pause_review,
        };
        let fade = pause.transition(ui);
        let view = resolve(snapshot.as_ref().and_then(|s| s.live.as_ref()), fade >= 0.5);
        ui.set_opacity(if matches!(view, View::Match | View::Pause) {
            (2. * fade - 1.).abs()
        } else {
            1.
        });
        let interactive = playback || self.interactive;
        match view {
            View::Party => self.party_view(ui, snapshot.as_deref()),
            View::Draft => self.draft_view(ui, snapshot.as_deref(), interactive && !playback),
            View::Pause => pause.draw(ui, interactive, &mut self.icons),
            View::Match if !playback && self.overlay_chat && !self.prefs.compact => {
                self.chat_panel(ui, self.live_chat_match, None, None);
            }
            View::Match => {
                let expanded = match archive {
                    Some(a) => &mut a.shop_expanded,
                    None => &mut self.prefs.shop_expanded,
                };
                let command = crate::overlay_dashboard::show_widget(
                    ui,
                    snapshot.as_deref(),
                    &mut self.icons,
                    &self.chat_text,
                    interactive,
                    self.prefs.compact,
                    expanded,
                );
                if playback {
                    return;
                }
                if let Some(command) = command {
                    self.send(command);
                }
                let request_id = egui::Id::new("draft_picker_request");
                if let Some(anchor) = ui.ctx().data(|d| d.get_temp::<Rect>(request_id)) {
                    ui.ctx().data_mut(|d| d.remove::<Rect>(request_id));
                    self.open_picker(ui, 0, anchor);
                }
            }
        }
        if !playback {
            self.hero_picker(ui);
        }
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

    fn party_view(&mut self, ui: &mut egui::Ui, snapshot: Option<&UiSnapshot>) {
        let Some(snapshot) = snapshot else {
            ui.label(i18n::tr(ui, "Connecting…"));
            return;
        };
        let network = &snapshot.party;
        let l = lang(ui);
        let online: Vec<_> = network.contacts.iter().filter(|p| p.online).collect();
        ui.spacing_mut().item_spacing = egui::vec2(3., 3.);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    crate::phosphor::glyph("users"),
                    l.text("Network")
                ))
                .color(MINT)
                .strong(),
            );
            ui.add_sized(
                [48., 18.],
                egui::Label::new(format!("{}/{}", online.len(), network.contacts.len())).truncate(),
            );
        });
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 28.),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let limit = ((ui.available_width() - 26.) / 29.).floor().max(0.) as usize;
                for peer in online.iter().take(limit) {
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(26., 26.), Sense::hover());
                    party::network_portrait(ui, &mut self.icons, rect, peer);
                    response.hud_hover_ui(|ui| party::network_tooltip(ui, &mut self.icons, peer));
                }
                if online.len() > limit {
                    ui.small(format!("+{}", online.len() - limit));
                }
            },
        );
        let status = if !network.incoming.is_empty() {
            format!("{}: {}", l.text("Contact requests"), network.incoming.len())
        } else {
            l.text("Waiting for a match").into()
        };
        ui.add_sized(
            [ui.available_width(), 18.],
            egui::Label::new(RichText::new(status).small().color(MUTED)).truncate(),
        );
        ui.add_space((85. - ui.min_rect().height()).max(0.));
    }

    fn draft_view(&mut self, ui: &mut egui::Ui, snapshot: Option<&UiSnapshot>, editable: bool) {
        ui.spacing_mut().item_spacing = egui::vec2(2., 3.);
        ui.label(RichText::new(i18n::tr(ui, "Draft")).color(MINT).strong());
        let raw = snapshot.and_then(|s| s.live.as_ref());
        let side = ((ui.available_width() - 13.) / 10.).max(10.);
        let slots = raw.map(|raw| raw["dk2b_draft"].clone()).unwrap_or_default();
        let (row, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), side + 5.), Sense::hover());
        for slot in 0..10u8 {
            let rect = Rect::from_min_size(
                row.min
                    + egui::vec2(
                        slot as f32 * (side + 1.) + if slot >= 5 { 3. } else { 0. },
                        0.,
                    ),
                egui::vec2(side, side),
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
            let hero = slots[slot.to_string()]["hero"].as_str();
            hero_tile(ui, &mut self.icons, rect, hero, slot, response.hovered());
            if response.clicked() {
                self.open_picker(ui, slot, rect);
            }
        }
        ui.horizontal(|ui| {
            ui.small("Radiant");
            ui.add_space((ui.available_width() / 2. - 35.).max(0.));
            ui.small("Dire");
        });
        if editable {
            ui.small(i18n::tr(ui, "Click a slot to choose a hero"));
        }
        ui.add_space(24.);
    }

    fn hero_picker(&mut self, ui: &mut egui::Ui) {
        let Some(mut picker) = ui.ctx().data(|d| d.get_temp::<Picker>(picker_id())) else {
            return;
        };
        if self.snapshot.as_ref().and_then(|s| s.live_match_id) != Some(picker.match_id) {
            ui.ctx().data_mut(|d| d.remove::<Picker>(picker_id()));
            return;
        }
        let mut close = false;
        let mut chosen: Option<Option<String>> = None;
        let ctx = ui.ctx().clone();
        crate::overlay_tooltip::interactive(&ctx, picker.anchor, picker_id(), |card| {
            card.spacing_mut().item_spacing = egui::vec2(2., 2.);
            card.horizontal(|card| {
                card.label(
                    RichText::new(format!(
                        "{} · {}",
                        if picker.slot < 5 { "Radiant" } else { "Dire" },
                        picker.slot % 5 + 1
                    ))
                    .strong(),
                );
                if card.small_button("×").clicked() {
                    close = true;
                }
                if card.small_button("⌫").clicked() {
                    chosen = Some(None);
                }
            });
            // Keep the ten match positions visible while browsing/filtering heroes.
            card.horizontal(|card| {
                let roster = self
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.live.as_ref())
                    .map(|r| &r["dk2b_draft"]);
                for slot in 0..10u8 {
                    let (rect, response) =
                        card.allocate_exact_size(egui::vec2(26., 23.), Sense::click());
                    let hero = roster.and_then(|r| r[slot.to_string()]["hero"].as_str());
                    hero_tile(
                        card,
                        &mut self.icons,
                        rect,
                        hero,
                        slot,
                        response.hovered() || slot == picker.slot,
                    );
                    if response.clicked() {
                        picker.slot = slot;
                    }
                }
            });
            let search = card.add(
                egui::TextEdit::singleline(&mut picker.query)
                    .hint_text(i18n::tr(card, "Search heroes"))
                    .desired_width(f32::INFINITY),
            );
            if picker.focus {
                search.request_focus();
                picker.focus = false;
            }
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
            heroes.sort_by_key(|(_, name)| {
                (
                    !name.to_lowercase().starts_with(&query),
                    name.to_lowercase(),
                )
            });
            let enter = card.input(|i| i.key_pressed(egui::Key::Enter));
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
            if let Some(next) = next {
                picker.slot = next;
            } else {
                close = true;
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

fn hero_tile(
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
                    query: "lion".into(),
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
