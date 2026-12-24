use super::{BuddyApp, desktop};
use crate::{
    i18n::{lang, tr},
    model::CombatHistory,
    team_state::TeamMember,
};
use eframe::egui::{self, Color32, RichText, Ui, vec2};
use serde_json::Value;
#[derive(Clone, Default)]
struct Slot {
    hero: Option<String>,
    kda: [Option<u64>; 3],
    observed: [u64; 2],
    economy: [Option<u64>; 4],
    local: bool,
    peer: Option<String>,
}
fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}
fn hero(v: &Value) -> Option<String> {
    crate::observed_enemies::player_hero(v).map(str::to_owned)
}
fn locate(slots: &[Slot; 10], player: &Value, unit: &Value, team: &str) -> Option<usize> {
    let offset = match team {
        "radiant" => 0,
        "dire" => 5,
        _ => return None,
    };
    let name = hero(unit);
    if let Some(slot) = crate::draft::player_slot(player, Some(team)).map(|n| n as usize) {
        if slots[slot]
            .hero
            .as_ref()
            .zip(name.as_ref())
            .is_none_or(|(a, b)| a == b)
        {
            return Some(slot);
        }
    }
    let name = name?;
    let mut matches = (offset..offset + 5).filter(|i| slots[*i].hero.as_ref() == Some(&name));
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}
fn merge(
    slots: &mut [Slot; 10],
    player: &Value,
    unit: &Value,
    team: &str,
    local: bool,
    peer: Option<&str>,
) {
    if let Some(i) = locate(slots, player, unit, team) {
        let slot = &mut slots[i];
        if slot.hero.is_none() {
            slot.hero = hero(unit);
        }
        for (index, key) in ["kills", "deaths", "assists"].iter().enumerate() {
            if let Some(n) = number(&player[*key]) {
                slot.kda[index] = Some(n);
            }
        }
        for (index, key) in ["gpm", "xpm", "gold", "total_gold"].iter().enumerate() {
            if let Some(n) = number(&player[*key]) {
                slot.economy[index] = Some(n);
            }
        }
        slot.local |= local;
        if let Some(name) = peer {
            slot.peer = Some(name.to_owned());
        }
    }
}
fn rows(
    raw: &Value,
    members: &[TeamMember],
    combat: Option<&CombatHistory>,
    clock: Option<f64>,
) -> [Slot; 10] {
    let mut slots: [Slot; 10] = std::array::from_fn(|i| Slot {
        hero: raw["dk2b_draft"][i.to_string()]["hero"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| combat.and_then(|c| c.heroes[i].clone())),
        ..Default::default()
    });
    for (team, key) in [("radiant", "team2"), ("dire", "team3")] {
        for i in 0..10 {
            let player = format!("player{i}");
            let p = &raw["player"][key][&player];
            let h = &raw["hero"][key][&player];
            if p["team_name"].as_str().is_none_or(|v| v == team) {
                merge(&mut slots, p, h, team, false, None);
            }
        }
    }
    for member in members
        .iter()
        .filter(|m| !m.stale && clock.is_none_or(|t| m.frame.clock <= t))
    {
        let v = &member.frame.state;
        merge(
            &mut slots,
            &v["player"],
            &v["hero"],
            &member.frame.team,
            false,
            Some(&member.nickname),
        );
    }
    if let Some(team) = raw["player"]["team_name"].as_str() {
        merge(&mut slots, &raw["player"], &raw["hero"], team, true, None);
    }
    if let (Some(combat), Some(clock)) = (combat, clock) {
        for event in combat.kills.iter().filter(|e| e.clock <= clock) {
            if let Some((killer, victim)) = event.killer.zip(event.victim)
                && killer / 5 != victim / 5
                && let Some(k) = slots.get_mut(killer as usize)
            {
                k.observed[0] += 1;
            }
            if let Some(d) = event.victim.and_then(|i| slots.get_mut(i as usize)) {
                d.observed[1] += 1;
            }
        }
    }
    slots
}
fn metric(slot: &Slot, i: usize) -> String {
    slot.kda[i]
        .map(|n| {
            n.max(slot.observed.get(i).copied().unwrap_or(0))
                .to_string()
        })
        .or_else(|| {
            slot.observed
                .get(i)
                .filter(|n| **n > 0)
                .map(|n| n.to_string())
        })
        .unwrap_or_else(|| "\u{00b7}".into())
}
fn approximate(slot: &Slot, i: usize) -> bool {
    slot.observed
        .get(i)
        .is_some_and(|n| *n > slot.kda[i].unwrap_or(0))
}
const COLUMN: f32 = 28.;
impl BuddyApp {
    pub(super) fn scoreboard(
        &mut self,
        ui: &mut Ui,
        raw: &Value,
        members: &[TeamMember],
        combat: Option<&CombatHistory>,
        clock: Option<f64>,
    ) {
        let slots = rows(raw, members, combat, clock);
        let table = |app: &mut Self, ui: &mut Ui, side: usize| {
            desktop::surface().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let team = if side == 0 { "Radiant" } else { "Dire" };
                let color = if side == 0 {
                    Color32::from_rgb(127, 207, 149)
                } else {
                    Color32::from_rgb(239, 128, 119)
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(team).size(15.).strong().color(color));
                    let key = if side == 0 {
                        "radiant_score"
                    } else {
                        "dire_score"
                    };
                    ui.label(
                        RichText::new(
                            number(&raw["map"][key])
                                .map(|n| n.to_string())
                                .unwrap_or_else(|| "\u{2014}".into()),
                        )
                        .size(19.)
                        .strong()
                        .color(color),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        for icon in ["users", "skull", "sword"] {
                            ui.add_sized(
                                [COLUMN - ui.spacing().item_spacing.x, 18.],
                                egui::Label::new(
                                    RichText::new(crate::phosphor::glyph(icon))
                                        .color(ui.visuals().weak_text_color()),
                                )
                                .selectable(false),
                            )
                            .on_hover_text(tr(ui, "K / D / A"));
                        }
                    });
                });
                ui.separator();
                for i in side * 5..side * 5 + 5 {
                    let slot = &slots[i];
                    let key = slot.hero.as_deref();
                    let (r, response) = ui
                        .allocate_exact_size(vec2(ui.available_width(), 23.), egui::Sense::hover());
                    let p = ui.painter_at(r);
                    if slot.local {
                        p.rect_filled(r, 3., Color32::from_rgb(84, 46, 36));
                    } else if response.hovered() {
                        p.rect_filled(r, 3., Color32::from_rgb(59, 43, 35));
                    }
                    let art =
                        egui::Rect::from_min_size(r.left_top() + vec2(3., 2.), vec2(34., 19.));
                    if let Some(texture) = key.and_then(|k| app.icons.get(ui.ctx(), "heroes", k)) {
                        p.image(
                            texture.id(),
                            art,
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                            Color32::WHITE,
                        );
                    } else {
                        p.rect_filled(art, 2., Color32::from_rgb(50, 42, 38));
                        p.text(
                            art.center(),
                            egui::Align2::CENTER_CENTER,
                            (i % 5 + 1).to_string(),
                            egui::FontId::proportional(12.),
                            Color32::GRAY,
                        );
                    }
                    let name = key
                        .map(|h| crate::history_row::hero_name(h, &app.chat_text, lang(ui)))
                        .unwrap_or_else(|| format!("{team} {}", i % 5 + 1));
                    for col in 0..3 {
                        let number = metric(slot, col);
                        let center = egui::pos2(
                            r.right() - (2 - col) as f32 * COLUMN - COLUMN / 2.,
                            r.center().y,
                        );
                        p.text(
                            center,
                            egui::Align2::CENTER_CENTER,
                            &number,
                            egui::FontId::monospace(12.),
                            if approximate(slot, col) || slot.kda[col].is_none() {
                                ui.visuals().weak_text_color()
                            } else {
                                Color32::WHITE
                            },
                        );
                    }
                    let nr = egui::Rect::from_min_max(
                        egui::pos2(art.right() + 7., r.top()),
                        egui::pos2(
                            (r.right() - 3. * COLUMN - 4.).max(art.right() + 7.),
                            r.bottom(),
                        ),
                    );
                    p.with_clip_rect(nr).text(
                        nr.left_center(),
                        egui::Align2::LEFT_CENTER,
                        &name,
                        egui::FontId::proportional(12.),
                        if slot.local {
                            color
                        } else {
                            ui.visuals().text_color()
                        },
                    );
                    let participant = combat.and_then(|c| c.party_slots[i].as_ref());
                    #[cfg(test)]
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(egui::Id::new(("scoreboard-slot", i)), r));
                    response.on_hover_ui(|ui| {
                        if slot.local {
                            ui.strong(tr(ui, "You"));
                        }
                        if let Some(crate::model::ArchivedParticipant::Peer {
                            endpoint_id,
                            nickname,
                        }) = participant
                        {
                            let label = app
                                .snapshot
                                .as_ref()
                                .and_then(|s| {
                                    s.party
                                        .contacts
                                        .iter()
                                        .find(|c| c.endpoint_id == *endpoint_id)
                                })
                                .map(|c| c.nickname.as_str())
                                .filter(|n| !n.is_empty())
                                .unwrap_or(nickname);
                            ui.strong(label);
                        } else if let Some(name) = &slot.peer {
                            ui.strong(name);
                        }
                        ui.label(name);
                        ui.label(format!(
                            "{}  {}/{}/{}",
                            tr(ui, "K / D / A"),
                            metric(slot, 0),
                            metric(slot, 1),
                            metric(slot, 2)
                        ));
                        let inferred = (0..2)
                            .filter(|i| approximate(slot, *i))
                            .map(|i| {
                                format!("{} {}", if i == 0 { "K" } else { "D" }, metric(slot, i))
                            })
                            .collect::<Vec<_>>();
                        if !inferred.is_empty() {
                            ui.small(format!(
                                "{}: {}",
                                tr(ui, "Observed minimum"),
                                inferred.join(" · ")
                            ));
                        }
                        for (i, key) in ["GPM", "XPM", "Gold", "Total gold"].into_iter().enumerate()
                        {
                            if let Some(value) = slot.economy[i] {
                                ui.small(format!("{}  {value}", tr(ui, key)));
                            }
                        }
                    });
                }
            });
        };
        if ui.available_width() >= 460. {
            ui.columns(2, |cols| {
                table(self, &mut cols[0], 0);
                table(self, &mut cols[1], 1);
            });
        } else {
            table(self, ui, 0);
            table(self, ui, 1);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CombatHistory, HeroKill};
    use serde_json::json;
    #[test]
    fn kda_does_not_invent_assists_or_future_counts() {
        let raw = json!({"player":{"team_name":"radiant","team_slot":0,"kills":7,"deaths":2,"assists":9},"hero":{"name":"npc_dota_hero_sniper"},"dk2b_draft":{"0":{"hero":"sniper"},"5":{"hero":"axe"}}});
        let combat = CombatHistory {
            kills: vec![
                HeroKill {
                    clock: 10.,
                    killer: Some(5),
                    victim: Some(0),
                },
                HeroKill {
                    clock: 999.,
                    killer: Some(5),
                    victim: Some(0),
                },
            ],
            ..Default::default()
        };
        let rows = rows(&raw, &[], Some(&combat), Some(20.));
        assert_eq!(metric(&rows[0], 0), "7");
        assert_eq!(metric(&rows[5], 0), "1");
        assert!(approximate(&rows[5], 0));
        assert_eq!(metric(&rows[5], 2), "\u{00b7}");
        assert_eq!(metric(&rows[6], 0), "\u{00b7}");
    }
}
