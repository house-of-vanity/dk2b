use super::BuddyApp;
use crate::{
    model::{ArchivedParticipant, CombatHistory},
    team_state::TeamMember,
};
use eframe::egui::Ui;
use serde_json::Value;
impl BuddyApp {
    pub(super) fn scoreboard(
        &mut self,
        ui: &mut Ui,
        raw: &Value,
        members: &[TeamMember],
        combat: Option<&CombatHistory>,
        clock: Option<f64>,
    ) {
        let peers: Vec<_> = members
            .iter()
            .map(|m| dota_review::scoreboard::Peer {
                state: &m.frame.state,
                team: &m.frame.team,
                nickname: &m.nickname,
                clock: m.frame.clock,
                stale: m.stale,
            })
            .collect();
        let data = combat.map(|c| self.review_combat_data(c));
        dota_review::scoreboard::scoreboard(
            &mut self.icons,
            &self.chat_text,
            ui,
            raw,
            &peers,
            data.as_ref(),
            clock,
        );
    }
    pub(super) fn review_combat_data(&self, c: &CombatHistory) -> dota_review::scoreboard::Combat {
        dota_review::scoreboard::Combat {
            heroes: c.heroes.clone(),
            kills: c.kills.clone(),
            party_names: std::array::from_fn(|i| match &c.party_slots[i] {
                Some(ArchivedParticipant::Peer {
                    endpoint_id,
                    nickname,
                }) => Some(
                    self.snapshot
                        .as_ref()
                        .and_then(|s| {
                            s.party
                                .contacts
                                .iter()
                                .find(|c| c.endpoint_id == *endpoint_id)
                        })
                        .map(|c| c.nickname.as_str())
                        .filter(|n| !n.is_empty())
                        .unwrap_or(nickname)
                        .to_owned(),
                ),
                _ => None,
            }),
        }
    }
}
