use super::{BuddyApp, kill_feed, overlay_views};
use crate::i18n::lang;
use crate::model::{ArchivedParticipant, CombatHistory, FinalPlayerStats, MatchDetail};
use eframe::egui::{self, Align, Layout, Rect, Sense, Ui, vec2};

const HEIGHT: f32 = 24.;

pub(super) fn final_stats_tooltip(ui: &mut Ui, stats: &FinalPlayerStats) {
    stats_tooltip(ui, stats, true);
}
/// Identical visual stats for the draft strip and the cursor scoreboard.
/// A missing number is not zero; observed minima retain a subtle annotation.
pub(super) use dota_review::scoreboard::stats_tooltip;

impl BuddyApp {
    pub(super) fn review_combat(
        &mut self,
        ui: &mut Ui,
        detail: &MatchDetail,
        cursor: Option<f64>,
    ) -> Option<f64> {
        let width = ui.available_width();
        if detail.combat.kills.is_empty() {
            self.review_draft(ui, &detail.combat, width.min(425.));
            return None;
        }
        if width < 650. {
            let seek = kill_feed::show(ui, detail, cursor, &mut self.icons, &self.chat_text);
            self.review_draft(ui, &detail.combat, width.min(425.));
            return seek;
        }
        let draft_width = (width * 0.46).min(425.);
        let feed_width = width - draft_width - ui.spacing().item_spacing.x;
        ui.horizontal(|ui| {
            let seek = ui
                .allocate_ui_with_layout(
                    vec2(feed_width, HEIGHT),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_width(feed_width);
                        ui.set_clip_rect(
                            ui.clip_rect()
                                .intersect(ui.max_rect().expand2(vec2(0., 4.))),
                        );
                        kill_feed::show(ui, detail, cursor, &mut self.icons, &self.chat_text)
                    },
                )
                .inner;
            self.review_draft(ui, &detail.combat, draft_width);
            seek
        })
        .inner
    }

    fn review_draft(&mut self, ui: &mut Ui, combat: &CombatHistory, width: f32) {
        let (strip, _) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
        let gap = 2.;
        let side_width = (width - 10.) / 2.;
        let label_width = 37.;
        let cell = ((side_width - label_width - 4. * gap - 4.) / 5.).max(1.);
        let language = lang(ui);
        for (side, team) in ["Radiant", "Dire"].into_iter().enumerate() {
            let left = strip.left() + side as f32 * (side_width + 10.);
            ui.painter().text(
                egui::pos2(left, strip.center().y),
                egui::Align2::LEFT_CENTER,
                team,
                egui::FontId::proportional(10.),
                ui.visuals().weak_text_color(),
            );
            let mut group: Option<Rect> = None;
            for index in 0..5 {
                let slot = side * 5 + index;
                let rect = Rect::from_min_size(
                    egui::pos2(
                        left + label_width + 2. + index as f32 * (cell + gap),
                        strip.top() + 2.,
                    ),
                    vec2(cell, HEIGHT - 4.),
                );
                let response =
                    ui.interact(rect, ui.id().with(("archive_pick", slot)), Sense::hover());
                let hero = combat.heroes[slot].as_deref();
                overlay_views::hero_tile(
                    ui,
                    &mut self.icons,
                    rect,
                    hero,
                    slot as u8,
                    response.hovered(),
                );
                let member = combat.party_slots[slot].as_ref();
                if member.is_some() {
                    group = Some(group.map_or(rect, |g| g.union(rect)));
                    if index == 4 || combat.party_slots[slot + 1].is_none() {
                        if let Some(bounds) = group.take() {
                            ui.painter().rect_stroke(
                                bounds.expand(1.),
                                3.,
                                egui::Stroke::new(1.25_f32, super::GREEN),
                                egui::StrokeKind::Outside,
                            );
                        }
                    }
                }
                response.on_hover_ui(|ui| {
                    let contacts = self.snapshot.as_ref().map(|s| &s.party);
                    let identity = match member {
                        Some(ArchivedParticipant::Peer {
                            endpoint_id,
                            nickname,
                        }) => {
                            let contact = contacts.and_then(|p| {
                                p.contacts.iter().find(|c| c.endpoint_id == *endpoint_id)
                            });
                            let name = contact
                                .map(|c| c.nickname.as_str())
                                .filter(|s| !s.is_empty())
                                .unwrap_or(nickname);
                            Some((name, contact.and_then(|c| c.avatar_hash.as_deref())))
                        }
                        Some(ArchivedParticipant::Local) => Some((
                            contacts
                                .map(|p| p.nickname.as_str())
                                .filter(|s| !s.is_empty())
                                .unwrap_or(language.text("You")),
                            contacts.and_then(|p| p.avatar_hash.as_deref()),
                        )),
                        None => None,
                    };
                    if let Some((name, avatar)) = identity.filter(|(name, _)| !name.is_empty()) {
                        ui.horizontal(|ui| {
                            if let Some(texture) =
                                avatar.and_then(|hash| self.icons.get(ui.ctx(), "avatars", hash))
                            {
                                ui.add(
                                    egui::Image::new(&texture)
                                        .fit_to_exact_size(vec2(19., 19.))
                                        .corner_radius(3),
                                );
                            }
                            ui.strong(name);
                        });
                    }
                    if let Some(hero) = hero {
                        ui.label(crate::history_row::hero_name(
                            hero,
                            &self.chat_text,
                            language,
                        ));
                    } else {
                        ui.weak(format!("{team} {}", index + 1));
                    }
                    final_stats_tooltip(ui, &combat.final_stats[slot]);
                });
            }
        }
    }
}
