use super::BuddyApp;
use crate::i18n::lang;
use crate::model::{ArchivedParticipant, FinalPlayerStats, MatchDetail};
use eframe::egui::{self, Ui};

pub(super) fn final_stats_tooltip(ui: &mut Ui, stats: &FinalPlayerStats) {
    stats_tooltip(ui, stats, true);
}
pub(super) use dota_review::scoreboard::stats_tooltip;

impl BuddyApp {
    pub(super) fn review_combat(
        &mut self,
        ui: &mut Ui,
        detail: &MatchDetail,
        cursor: Option<f64>,
    ) -> Option<f64> {
        let language = lang(ui);
        let contacts = self.snapshot.as_ref().map(|s| &s.party);
        let combat = self.review_combat_data(&detail.combat);
        let members = std::array::from_fn(|slot| {
            let (name, avatar) = match detail.combat.party_slots[slot].as_ref()? {
                ArchivedParticipant::Peer {
                    endpoint_id,
                    nickname,
                } => {
                    let contact = contacts
                        .and_then(|p| p.contacts.iter().find(|c| c.endpoint_id == *endpoint_id));
                    let name = contact
                        .map(|c| c.nickname.as_str())
                        .filter(|n| !n.is_empty())
                        .unwrap_or(nickname);
                    (name, contact.and_then(|c| c.avatar_hash.clone()))
                }
                ArchivedParticipant::Local => (
                    contacts
                        .map(|p| p.nickname.as_str())
                        .filter(|n| !n.is_empty())
                        .unwrap_or(language.text("You")),
                    contacts.and_then(|p| p.avatar_hash.clone()),
                ),
            };
            Some(dota_review::combat_strip::DraftMember {
                name: name.to_owned(),
                avatar,
            })
        });
        dota_review::combat_strip::show(
            ui,
            egui::Id::new(detail.summary.id),
            &combat,
            cursor.or(detail.clock),
            &members,
            Some(&detail.combat.final_stats),
            &mut self.icons,
            &self.chat_text,
        )
    }
}
