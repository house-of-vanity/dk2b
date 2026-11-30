use super::*;
use crate::overlay_tooltip::Hover as _;
use crate::{
    history_row::{clock_label, hero_name},
    overlay_metrics::{GroupRange, PlayerMetrics, group_range},
    readiness::death::{self, Buyback, Death},
    readiness::spell_timing::{self, Timer, Timing},
    team_state::TeamMember,
};

const MANA_TIMER: Color32 = Color32::from_rgb(84, 153, 211);
const BUYBACK_SPACE: f32 = 12.;

enum MiniState {
    Ready,
    Waiting,
    Dead(Death),
    Unconfirmed,
}

impl MiniState {
    fn from_row(row: &Row<'_>) -> Self {
        if let Some(death) = death::at(row.raw, row.elapsed, row.stale) {
            return Self::Dead(death);
        }
        if row.stale || row.raw["hero"]["alive"].as_bool() != Some(true) {
            return Self::Unconfirmed;
        }
        match row.timing.timer {
            Timer::Ready => Self::Ready,
            Timer::Wait { .. } | Timer::NoActiveSpells => Self::Waiting,
            Timer::Unknown(_)
                if row.timing.slots.iter().any(|s| {
                    matches!(
                        s.state,
                        readiness::State::Cooldown(_)
                            | readiness::State::NoMana(_)
                            | readiness::State::NoCharges
                            | readiness::State::Disabled
                            | readiness::State::Disarmed
                            | readiness::State::Silenced
                            | readiness::State::Stunned
                    )
                }) =>
            {
                Self::Waiting
            }
            _ => Self::Unconfirmed,
        }
    }
}

struct Row<'a> {
    nickname: &'a str,
    avatar: Option<&'a str>,
    raw: &'a Value,
    metrics: PlayerMetrics,
    observed: Option<f64>,
    elapsed: f64,
    range: Option<GroupRange>,
    stale: bool,
    timing: Timing<'a>,
}

impl<'a> Row<'a> {
    fn peer(
        member: &'a TeamMember,
        avatar: Option<&'a str>,
        range: Option<GroupRange>,
        clock: Option<f64>,
        knowledge: &ChatText,
    ) -> Self {
        let raw = &member.frame.state;
        let metrics: PlayerMetrics =
            serde_json::from_value(raw["metrics"].clone()).unwrap_or_default();
        let age = (clock.unwrap_or(member.frame.clock) - member.frame.clock).max(0.);
        Self {
            nickname: &member.nickname,
            avatar,
            raw,
            observed: Some(member.frame.clock),
            elapsed: age,
            range,
            stale: member.stale || age > 25.,
            timing: spell_timing::project(raw, knowledge, metrics.mana_regen, age),
            metrics,
        }
    }

    fn hero(&self) -> &str {
        self.raw["hero"]["name"]
            .as_str()
            .unwrap_or("")
            .trim_start_matches("npc_dota_hero_")
    }

    fn status(&self, language: Language) -> (String, Color32, &'static str) {
        if self.stale {
            return ("—".into(), MUTED, language.text("Stale data"));
        }
        let (value, color, hint) = match &self.timing.timer {
            Timer::Ready => ("0".to_owned(), Color32::WHITE, language.text("Ready")),
            Timer::Wait {
                seconds,
                mana_limited,
            } if *mana_limited => (
                seconds.to_string(),
                MANA_TIMER,
                language.text("Waiting for mana"),
            ),
            Timer::Wait { seconds, .. } => (
                seconds.to_string(),
                Color32::WHITE,
                language.text("Waiting for cooldowns"),
            ),
            Timer::Dead => ("—".into(), MUTED, language.text("Hero is dead")),
            Timer::NoActiveSpells => ("—".into(), MUTED, language.text("No learned active spells")),
            Timer::Unknown(reason) => (
                "—".into(),
                if matches!(
                    reason,
                    spell_timing::Reason::RegenUnknown
                        | spell_timing::Reason::NoRegen
                        | spell_timing::Reason::ManaCapacity
                        | spell_timing::Reason::ConflictingMana
                ) {
                    MANA_TIMER
                } else {
                    MUTED
                },
                reason.text(language),
            ),
        };
        (value, color, hint)
    }
}

fn rows<'a>(
    snapshot: &'a UiSnapshot,
    raw: &'a Value,
    knowledge: &ChatText,
    cursor: Option<f64>,
    language: Language,
    include_stale: bool,
) -> Vec<Row<'a>> {
    let observed = raw.pointer("/map/clock_time").and_then(Value::as_f64);
    let clock = cursor.or(observed);
    let age = clock
        .zip(observed)
        .map_or(0., |(now, seen)| (now - seen).max(0.));
    let local = raw["hero"]["name"].as_str().map(|_| Row {
        nickname: if snapshot.party.nickname.is_empty() {
            language.text("You")
        } else {
            &snapshot.party.nickname
        },
        avatar: snapshot.party.avatar_hash.as_deref(),
        raw,
        metrics: snapshot.metrics.clone(),
        observed,
        elapsed: age,
        range: None,
        stale: age > 25.,
        timing: spell_timing::project(raw, knowledge, snapshot.metrics.mana_regen, age),
    });
    let mut peers: Vec<_> = snapshot
        .teammates
        .iter()
        .filter(|m| include_stale || !m.stale)
        .collect();
    peers.sort_by(|a, b| a.endpoint_id.cmp(&b.endpoint_id));
    local
        .into_iter()
        .chain(peers.into_iter().take(4).map(|member| {
            let avatar = snapshot
                .party
                .members
                .iter()
                .chain(&snapshot.party.contacts)
                .find(|p| p.endpoint_id == member.endpoint_id)
                .and_then(|p| p.avatar_hash.as_deref());
            let range = if age > 25. {
                GroupRange::Unknown
            } else {
                group_range(raw, &member.frame.state)
            };
            Row::peer(member, avatar, Some(range), clock, knowledge)
        }))
        .collect()
}

pub(super) fn show(
    ui: &mut Ui,
    snapshot: &UiSnapshot,
    raw: &Value,
    icons: &mut Icons,
    knowledge: &ChatText,
    cursor: Option<f64>,
) {
    let rows = rows(snapshot, raw, knowledge, cursor, lang(ui), cursor.is_some());
    if rows.is_empty() {
        return;
    }
    for row in &rows {
        ui.push_id(
            row.raw["player"]["steamid"]
                .as_str()
                .unwrap_or(row.nickname),
            |ui| draw_row(ui, row, icons, knowledge, false),
        );
    }
}

pub(crate) fn show_compact(
    ui: &mut Ui,
    snapshot: &UiSnapshot,
    raw: &Value,
    icons: &mut Icons,
    knowledge: &ChatText,
) {
    let (clock, stale) = live_clock(
        &raw["map"],
        snapshot.health.last_received,
        crate::model::now_ms(),
    );
    for mut row in rows(snapshot, raw, knowledge, clock, lang(ui), false) {
        if row.range.is_none() && stale {
            row.stale = true;
        }
        draw_row(ui, &row, icons, knowledge, true);
    }
}

// Only a GSI packet refreshes this clock. A chat reply, a socket refresh or a
// teammate update may repaint the window while the local match stays paused.
fn live_clock(map: &Value, received_ms: Option<i64>, now_ms: i64) -> (Option<f64>, bool) {
    let observed = map["clock_time"].as_f64();
    let age_ms = received_ms.map_or(0, |received| now_ms.saturating_sub(received).max(0));
    let stale = age_ms > crate::team_state::STALE_AFTER_MS;
    if stale || map["paused"].as_bool() != Some(false) {
        return (observed, stale);
    }
    (observed.map(|clock| clock + age_ms as f64 / 1_000.), false)
}

pub(super) fn show_recorded_peer(
    ui: &mut Ui,
    member: &TeamMember,
    clock: Option<f64>,
    icons: &mut Icons,
    knowledge: &ChatText,
) {
    draw_row(
        ui,
        &Row::peer(member, None, None, clock, knowledge),
        icons,
        knowledge,
        false,
    );
}

fn portrait(ui: &Ui, row: &Row<'_>, rect: Rect, icons: &mut Icons) {
    let texture = row
        .avatar
        .and_then(|hash| icons.get(ui.ctx(), "avatars", hash))
        .or_else(|| icons.get(ui.ctx(), "heroes", row.hero()));
    let p = ui.painter_at(rect);
    if let Some(tex) = texture {
        let [w, h] = tex.size();
        let half = (h as f32 / w.max(1) as f32).min(1.) * 0.5;
        let uv = Rect::from_min_max(egui::pos2(0.5 - half, 0.), egui::pos2(0.5 + half, 1.));
        p.image(
            tex.id(),
            rect,
            uv,
            if row.stale { MUTED } else { Color32::WHITE },
        );
    } else {
        p.rect_filled(rect, 3., Color32::from_white_alpha(18));
        let initial = row
            .nickname
            .chars()
            .next()
            .unwrap_or('·')
            .to_uppercase()
            .to_string();
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            initial,
            FontId::proportional(12.),
            MUTED,
        );
    }
}

fn player_hint(
    ui: &mut Ui,
    row: &Row<'_>,
    hint: &str,
    color: Color32,
    compact: bool,
    icons: &mut Icons,
    knowledge: &ChatText,
) {
    let language = lang(ui);
    ui.set_max_width(186.);
    let hero = hero_name(row.hero(), knowledge, language);
    ui.add(
        egui::Label::new(RichText::new(format!("{} · {hero}", row.nickname)).strong()).truncate(),
    );
    ui.colored_label(color, hint);
    if compact {
        return;
    }
    if let Some(clock) = row.observed {
        ui.small(clock_label(clock));
    }
    if let Some(range) = row.range {
        ui.small(match range {
            GroupRange::SameLane => language.text("Same lane"),
            GroupRange::Nearby => language.text("Nearby"),
            GroupRange::Distant => language.text("Distant"),
            GroupRange::Unknown => language.text("Position unknown"),
        });
    }
    if !row.stale {
        ui.horizontal(|ui| {
            for (value, unit) in [(row.metrics.gpm, "GPM"), (row.metrics.xpm, "XPM")] {
                if let Some(n) = value {
                    ui.small(format!("{n:.0} {unit}"));
                }
            }
        });
        for (field, label, rate) in [
            ("health", language.text("Health"), row.metrics.hp_regen),
            ("mana", language.text("Mana"), row.metrics.mana_regen),
        ] {
            if let Some(n) = row.raw["hero"][field].as_f64() {
                ui.small(match rate {
                    Some(r) => format!("{label} · {n:.0} (+{r:.1}/{})", language.text("s")),
                    None => format!("{label} · {n:.0}"),
                });
            }
        }
        if ui.ctx().viewport_id() != egui::ViewportId::ROOT {
            return;
        }
        for slot in 0..6 {
            if let Some(id) = row.raw["items"][format!("slot{slot}")]["name"]
                .as_str()
                .and_then(|s| s.strip_prefix("item_"))
            {
                ui.horizontal(|ui| {
                    let (art, _) = ui.allocate_exact_size(egui::vec2(22., 16.), Sense::hover());
                    image(
                        ui,
                        art,
                        icons
                            .get(ui.ctx(), "items", id)
                            .map(|t| (t, Color32::WHITE)),
                        "package",
                    );
                    ui.small(display_name(knowledge, "items", id, id));
                });
            }
        }
    }
}

fn teleport(raw: &Value) -> Option<(&str, &Value)> {
    let items = raw["items"].as_object()?;
    let scroll = items.values().find(|v| v["name"] == "item_tpscroll");
    let boots = ["travel_boots_2", "travel_boots"].into_iter().find(|name| {
        (0..6).any(|i| {
            raw["items"][format!("slot{i}")]["name"].as_str() == Some(&format!("item_{name}"))
        })
    });
    // Modern Travel Boots modify the TP scroll. Use its observed cooldown;
    // boots' zero cooldown alone must never imply teleport availability.
    Some((boots.unwrap_or("tpscroll"), scroll?))
}

fn draw_teleport(
    ui: &mut Ui,
    row: &Row<'_>,
    rect: Rect,
    id: egui::Id,
    icons: &mut Icons,
    knowledge: &ChatText,
) {
    let boots = ["travel_boots_2", "travel_boots"].into_iter().find(|name| {
        (0..6).any(|i| {
            row.raw["items"][format!("slot{i}")]["name"].as_str() == Some(&format!("item_{name}"))
        })
    });
    let observed = teleport(row.raw);
    let name = boots
        .or(observed.map(|(name, _)| name))
        .unwrap_or("tpscroll");
    let state = if row.stale {
        readiness::State::Unknown
    } else if let Some((_, item)) = observed {
        let mut item = item.clone();
        if let Some(cd) = item["cooldown"].as_f64() {
            item["cooldown"] = serde_json::json!((cd - row.elapsed).max(0.));
        }
        readiness::state("items", &item, &row.raw["hero"], None)
    } else {
        readiness::State::Unknown
    };
    image(
        ui,
        rect,
        icons
            .get(ui.ctx(), "items", name)
            .map(|t| (t, if row.stale { MUTED } else { Color32::WHITE })),
        "sign-out",
    );
    // Leave the scroll art visible. Only an active cooldown needs a badge.
    if let readiness::State::Cooldown(seconds) = state {
        let label = super::layout::clock(seconds);
        let text = ui
            .painter()
            .layout_no_wrap(label, FontId::monospace(8.), GOLD);
        let pos = rect.right_bottom() - text.size();
        ui.painter_at(rect).rect_filled(
            Rect::from_min_size(pos, text.size()),
            2.,
            Color32::from_black_alpha(200),
        );
        ui.painter_at(rect).galley(pos, text, GOLD);
    }
    ui.interact(rect, id, Sense::hover()).hud_hover(format!(
        "{} · {}",
        display_name(knowledge, "items", name, name),
        state.text(lang(ui))
    ));
}

fn draw_row(ui: &mut Ui, row: &Row<'_>, icons: &mut Icons, knowledge: &ChatText, compact: bool) {
    let language = lang(ui);
    let mini = Some(MiniState::from_row(row));
    let unconfirmed_life =
        matches!(mini, Some(MiniState::Unconfirmed)) && row.raw["hero"]["alive"] != true;
    let unconfirmed_spells = row.stale || unconfirmed_life;
    let (label, color, hint) = match &mini {
        Some(MiniState::Dead(death)) => (
            death
                .respawn_seconds
                .map_or_else(|| "—".into(), |s| s.to_string()),
            Color32::WHITE,
            language.text("Time to respawn"),
        ),
        _ if unconfirmed_life && !row.stale => (
            "—".into(),
            MUTED,
            language.text("Awaiting a fresh observation"),
        ),
        _ => row.status(language),
    };
    let (height, max_icon, avatar_side, _font) = if compact {
        (24., 20., 18., 18.)
    } else {
        (25., 21., 18., 17.)
    };
    let width = ui.available_width().max(1.);
    let (bounds, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    if let Some(state) = &mini {
        let _ = state;
    } else {
        ui.painter()
            .rect_filled(bounds, 4., Color32::from_white_alpha(8));
    }
    let row_rect = bounds.shrink2(egui::vec2(if compact { 2. } else { 4. }, 0.));
    let mid = row_rect.center().y;
    let painter = ui.painter_at(row_rect);
    let label = if let (Some(MiniState::Dead(_)), Ok(seconds)) = (&mini, label.parse::<f64>()) {
        super::layout::clock(seconds)
    } else {
        label
    };
    let timer = painter.layout_no_wrap(label, FontId::monospace(10.), color);
    // One stable badge holds readiness or the stacked respawn and buyback state.
    let timer_width = 28.;
    let tp_width = if compact { 27. } else { 22. };
    let timer_rect = Rect::from_min_max(
        egui::pos2(row_rect.right() - timer_width - tp_width, row_rect.top()),
        egui::pos2(row_rect.right() - tp_width, row_rect.bottom()),
    );
    let count = row.timing.slots.len().min(8);
    let gap = 1.;
    let fixed_name = if compact { 54. } else { 58. };
    let area =
        timer_rect.left() - row_rect.left() - avatar_side - fixed_name - gap * (count as f32 + 1.);
    let side = if count == 0 {
        max_icon
    } else {
        (area / count as f32).clamp(1., max_icon)
    };
    let name_width = fixed_name + (area - count as f32 * side).max(0.);
    let avatar = Rect::from_min_size(
        egui::pos2(row_rect.left(), mid - avatar_side / 2.),
        egui::Vec2::splat(avatar_side),
    );
    portrait(ui, row, avatar, icons);
    let mut x = avatar.right() + gap;
    let mut identity = avatar;
    if name_width >= 40. {
        let name_rect = Rect::from_min_max(
            egui::pos2(x, row_rect.top()),
            egui::pos2(x + name_width - gap, row_rect.bottom()),
        );
        let title = Rect::from_min_size(name_rect.min, egui::vec2(name_rect.width(), 9.));
        super::layout::text(
            ui,
            title,
            response.id.with("nickname"),
            row.nickname,
            8.5,
            Color32::WHITE,
        );
        for (i, field, maximum, tint) in [
            (0, "health", "max_health", Color32::from_rgb(250, 118, 118)),
            (1, "mana", "max_mana", BLUE),
        ] {
            let line = Rect::from_min_size(
                name_rect.min + egui::vec2(0., 9. + i as f32 * 8.),
                egui::vec2(name_rect.width(), 8.),
            );
            let value = (!row.stale)
                .then(|| row.raw["hero"][field].as_f64())
                .flatten();
            let track = Rect::from_min_size(line.min, egui::vec2(line.width(), 7.));
            painter.rect_filled(track, 0., Color32::from_white_alpha(24));
            if let Some(ratio) = value
                .zip(row.raw["hero"][maximum].as_f64())
                .filter(|(_, max)| *max > 0.)
                .map(|(v, max)| (v / max).clamp(0., 1.))
            {
                painter.rect_filled(
                    Rect::from_min_size(
                        track.min,
                        egui::vec2(track.width() * ratio as f32, track.height()),
                    ),
                    0.,
                    tint,
                );
            }
            let digits = match value {
                Some(v) if field == "health" && v > 5000. => format!("{:.1}k", v / 1000.),
                _ => super::layout::number(value),
            };
            painter.text(
                line.right_center() + egui::vec2(1., 1.),
                Align2::RIGHT_CENTER,
                &digits,
                FontId::monospace(8.),
                Color32::BLACK,
            );
            painter.text(
                line.right_center(),
                Align2::RIGHT_CENTER,
                digits,
                FontId::monospace(8.),
                Color32::WHITE,
            );
        }
        identity = identity.union(name_rect);
        x += name_width;
    }
    ui.interact(identity, response.id.with("player"), Sense::hover())
        .hud_hover_ui(|ui| player_hint(ui, row, hint, color, compact, icons, knowledge));
    for (index, slot) in row.timing.slots.iter().take(8).enumerate() {
        let rect = Rect::from_min_size(egui::pos2(x, mid - side / 2.), egui::Vec2::splat(side));
        let state = if unconfirmed_spells {
            &readiness::State::Unknown
        } else {
            &slot.state
        };
        let duration = if matches!(state, readiness::State::Cooldown(_)) {
            cooldown_duration(slot.ability, knowledge, slot.name)
        } else {
            None
        };
        let tint = spell_art(ui, slot.name, state, duration, rect, icons);
        let response = ui.interact(rect, response.id.with(("ability", index)), Sense::hover());
        if compact {
            let fallback = slot
                .name
                .strip_prefix(row.hero())
                .and_then(|s| s.strip_prefix('_'))
                .unwrap_or(slot.name);
            let title = display_name(knowledge, "abilities", slot.name, fallback);
            response.hud_hover_ui(|ui| {
                ui.set_max_width(170.);
                ui.strong(&title);
                ui.colored_label(
                    tint,
                    if unconfirmed_spells {
                        hint.into()
                    } else {
                        state.text(language)
                    },
                );
            });
        } else {
            knowledge.attach_tooltip(
                &response,
                rect,
                "abilities",
                slot.name,
                Some((
                    if unconfirmed_spells {
                        hint.into()
                    } else {
                        state.text(language)
                    },
                    tint,
                )),
            );
        }
        x += side + gap;
    }
    let tp = Rect::from_min_size(
        egui::pos2(row_rect.right() - 21., mid - 8.),
        egui::vec2(21., 16.),
    );
    draw_teleport(ui, row, tp, response.id.with("tp"), icons, knowledge);
    painter.rect_filled(timer_rect.shrink(1.), 3., color.gamma_multiply(0.10));
    let mut timer_hover = timer_rect;
    if let Some(MiniState::Dead(death)) = mini {
        painter.text(
            egui::pos2(timer_rect.center().x, timer_rect.top() + 6.),
            Align2::CENTER_CENTER,
            &timer.job.text,
            FontId::monospace(10.),
            Color32::WHITE,
        );
        painter.text(
            egui::pos2(timer_rect.left() + 7., timer_rect.bottom() - 6.),
            Align2::CENTER_CENTER,
            glyph("skull"),
            FontId::proportional(12.),
            Color32::WHITE,
        );
        let buyback_rect = Rect::from_center_size(
            egui::pos2(timer_rect.right() - 7., timer_rect.bottom() - 6.),
            egui::vec2(BUYBACK_SPACE, 11.),
        );
        let (coin, hint) = match death.buyback {
            Buyback::Available => (GOLD, language.text("Buyback available")),
            Buyback::Unavailable => (Color32::GRAY, language.text("Buyback unavailable")),
            Buyback::Unknown => (Color32::GRAY, language.text("Buyback status unknown")),
        };
        painter.text(
            buyback_rect.center(),
            Align2::CENTER_CENTER,
            glyph("coins"),
            FontId::proportional(11.),
            coin,
        );
        if death.buyback != Buyback::Available {
            painter.line_segment(
                [buyback_rect.left_bottom(), buyback_rect.right_top()],
                egui::Stroke::new(1.3_f32, Color32::GRAY),
            );
        }
        timer_hover.max.y = timer_rect.center().y;
        ui.interact(buyback_rect, response.id.with("buyback"), Sense::hover())
            .hud_hover(hint);
    } else {
        painter.text(
            timer_rect.center(),
            Align2::CENTER_CENTER,
            &timer.job.text,
            FontId::monospace(15.0_f32.min(26. / (timer.job.text.len().max(1) as f32 * 0.61))),
            color,
        );
    }
    ui.interact(timer_hover, response.id.with("time"), Sense::hover())
        .hud_hover_ui(|ui| player_hint(ui, row, hint, color, compact, icons, knowledge));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team_state::TeamFrame;
    use serde_json::json;

    #[test]
    fn teleport_uses_scroll_cooldown_and_equipped_travel_boots_tier() {
        let mut raw = json!({"items": {
            "teleport0":{"name":"item_tpscroll","cooldown":67,"can_cast":false},
            "slot0":{"name":"item_travel_boots","cooldown":0},
            "stash0":{"name":"item_travel_boots_2","cooldown":0}
        }});
        let (icon, source) = teleport(&raw).unwrap();
        assert_eq!(icon, "travel_boots");
        assert_eq!(source["cooldown"], 67);
        raw["items"]["slot0"]["name"] = json!("item_travel_boots_2");
        assert_eq!(teleport(&raw).unwrap().0, "travel_boots_2");
        raw["items"]["slot0"]["name"] = json!("empty");
        assert_eq!(teleport(&raw).unwrap().0, "tpscroll");
        raw["items"].as_object_mut().unwrap().remove("teleport0");
        assert!(
            teleport(&raw).is_none(),
            "Missing scroll cooldown must stay unknown"
        );
    }

    #[test]
    fn live_countdowns_follow_game_seconds_and_expire_even_on_pause() {
        let mut map = json!({"clock_time": 86, "paused": false});
        assert_eq!(live_clock(&map, Some(1_000), 3_500), (Some(88.5), false));
        assert_eq!(live_clock(&map, Some(3_600), 3_500), (Some(86.), false));
        assert_eq!(live_clock(&map, None, 3_500), (Some(86.), false));
        for paused in [json!(true), Value::Null] {
            map["paused"] = paused;
            assert_eq!(live_clock(&map, Some(1_000), 3_500), (Some(86.), false));
            assert_eq!(live_clock(&map, Some(1_000), 27_000), (Some(86.), true));
        }
    }

    #[test]
    fn compact_cooldown_sector_uses_wire_duration_without_any_catalog_file() {
        let dir = tempfile::tempdir().unwrap();
        let knowledge = ChatText::new(dir.path().into());
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let raw = json!({"hero":{"name":"npc_dota_hero_enigma","alive":true,"mana":700},
            "abilities":{"ability3":{"name":"enigma_black_hole","level":2,"mana_cost":250,"ultimate":true,
                "max_cooldown":120,"cooldown":60,"can_cast":false}}});
        let snapshot = UiSnapshot::default();
        let ctx = egui::Context::default();
        ctx.style_mut(|s| {
            s.interaction.tooltip_delay = 0.;
            s.interaction.show_tooltips_only_when_still = false;
            s.animation_time = 0.;
        });
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(212., 80.));
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show_compact(ui, &snapshot, &raw, &mut icons, &knowledge)
                    });
                    knowledge.show_active_card(ctx, &mut icons);
                },
            )
        };
        let output = frame(vec![]);
        let sector = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Mesh(m)
                    if m.vertices.len() > 3
                        && m.vertices[0].color == Color32::from_black_alpha(170) =>
                {
                    Some(m)
                }
                _ => None,
            })
            .expect("Missing wire-backed radial cooldown sector");
        // Half of the effective cooldown remains. The shaded semicircle is right of center.
        let center = sector.vertices[0].pos;
        assert!(sector.vertices.iter().all(|v| v.pos.x >= center.x - 0.1));
        assert!(sector.vertices.iter().any(|v| v.pos.y > center.y + 9.));
        frame(vec![egui::Event::PointerMoved(center)]);
        let hovered = frame(vec![]);
        for name in ["Black Hole", "Cooldown: 60 s"] {
            let t = hovered
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text == name => Some(t),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing compact tooltip {name}"));
            assert!(
                screen
                    .expand(1.)
                    .contains_rect(t.galley.rect.translate(t.pos.to_vec2()))
            );
        }
    }

    fn render(
        ctx: &egui::Context,
        snapshot: &UiSnapshot,
        raw: &Value,
        icons: &mut Icons,
        knowledge: &ChatText,
        (width, compact): (f32, bool),
        pointer: Option<egui::Pos2>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 300.),
                )),
                events: pointer.into_iter().map(egui::Event::PointerMoved).collect(),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        if compact {
                            let response = ui
                                .scope(|ui| show_compact(ui, snapshot, raw, icons, knowledge))
                                .response;
                            assert!(
                                response.rect.height()
                                    <= 27. * (1 + snapshot.teammates.len()) as f32 + 0.1
                            );
                        } else {
                            show(ui, snapshot, raw, icons, knowledge, None);
                        }
                        assert!(ui.min_rect().right() <= width + 0.5);
                    });
            },
        )
    }

    fn text_shapes(output: &egui::FullOutput) -> Vec<(String, Rect, Color32)> {
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(t) => Some((
                    t.galley.job.text.clone(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                    t.galley.job.sections[0].format.color,
                )),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn mini_party_status_changes_without_moving_spells_or_overlapping_the_timer() {
        let dir = tempfile::tempdir().unwrap();
        let knowledge = ChatText::new(dir.path().into());
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let snapshot = UiSnapshot::default();
        let ctx = egui::Context::default();
        crate::ui::install_font(&ctx);
        ctx.style_mut(|s| {
            s.interaction.tooltip_delay = 0.;
            s.interaction.show_tooltips_only_when_still = false;
            s.animation_time = 0.;
        });
        let mut ready = json!({
            "hero":{"name":"npc_dota_hero_invoker", "alive":true, "mana":600,
                    "respawn_seconds":126, "buyback_cost":400, "buyback_cooldown":0},
            "player":{"gold":500}
        });
        for i in 0..6 {
            ready["abilities"][format!("ability{i}")] = json!({
                "name":format!("invoker_test_{i}"), "level":1, "can_cast":true, "mana_cost":0, "cooldown":0
            });
        }
        let mut waiting = ready.clone();
        waiting["abilities"]["ability5"]["cooldown"] = json!(98);
        waiting["abilities"]["ability5"]["can_cast"] = json!(false);
        let mut dead = ready.clone();
        dead["hero"]["alive"] = json!(false);
        let mut broke = dead.clone();
        broke["player"]["gold"] = json!(50);
        let mut no_cost = dead.clone();
        no_cost["hero"]["buyback_cost"] = Value::Null;
        let mut unconfirmed = ready.clone();
        unconfirmed["hero"]["alive"] = Value::Null;

        for language in [Language::English, Language::Russian] {
            crate::i18n::install(&ctx, language);
            let mut spell_positions: Option<Vec<Rect>> = None;
            for (raw, seconds, coin, hint, hue) in [
                (&ready, "0", None, "", "green"),
                (&waiting, "98", None, "", "yellow"),
                (
                    &dead,
                    "2:06",
                    Some(GOLD),
                    language.text("Buyback available"),
                    "red",
                ),
                (
                    &broke,
                    "2:06",
                    Some(Color32::GRAY),
                    language.text("Buyback unavailable"),
                    "red",
                ),
                (
                    &no_cost,
                    "2:06",
                    Some(Color32::GRAY),
                    language.text("Buyback status unknown"),
                    "red",
                ),
                (&unconfirmed, "—", None, "", "neutral"),
            ] {
                let mut frame = |pointer| {
                    render(
                        &ctx,
                        &snapshot,
                        raw,
                        &mut icons,
                        &knowledge,
                        (234., true),
                        pointer,
                    )
                };
                let output = frame(Some(egui::pos2(1., 200.)));
                let text = text_shapes(&output);
                let gradient = output.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Mesh(m)
                        if m.vertices.len() == 4 && m.vertices[0].color != m.vertices[1].color =>
                    {
                        Some(m)
                    }
                    _ => None,
                });
                let _ = hue;
                assert!(gradient.is_none());
                let spells: Vec<_> = text
                    .iter()
                    .filter(|(s, _, _)| s == glyph("lightning"))
                    .map(|(_, r, _)| *r)
                    .collect();
                assert_eq!(spells.len(), 6);
                assert_eq!(
                    spell_positions.get_or_insert_with(|| spells.clone()),
                    &spells
                );
                let timer = text
                    .iter()
                    .find(|(s, r, _)| {
                        s == seconds && r.left() > spells[5].right() && r.right() < 206.
                    })
                    .unwrap()
                    .1;
                assert!((timer.center().x - 191.).abs() < 0.5);
                assert!(!text.iter().any(|(s, _, _)| ["Ready", "Dead", "Готово", "Мёртв"].contains(&s.as_str())));
                let shown = text.iter().find(|(s, _, _)| s == glyph("coins"));
                assert_eq!(shown.map(|(_, _, c)| *c), coin);
                if let Some((_, icon, _)) = shown {
                    assert!(spells[5].right() < icon.left() && icon.top() > timer.center().y);
                    frame(Some(icon.center()));
                    let tooltip = text_shapes(&frame(None));
                    assert!(tooltip.iter().any(|(text, _, _)| text == hint), "{hint}");
                }
            }
        }
    }

    #[test]
    fn ordered_icons_and_seconds_fit_at_four_and_six_slots_in_both_layouts() {
        let dir = tempfile::tempdir().unwrap();
        let knowledge = ChatText::new(dir.path().into());
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let mut snapshot = UiSnapshot::default();
        snapshot.party.nickname = "Очень длинное имя игрока без сокращений".into();
        let ctx = egui::Context::default();
        for language in [Language::Russian, Language::English] {
            crate::i18n::install(&ctx, language);
            for count in [4, 6] {
                let mut raw = json!({"hero":{"name":"npc_dota_hero_enigma","mana":600,"alive":true},
                    "abilities":{"ability1":{"name":"special_bonus_strength_10","level":0},
                                 "ability3":{"name":"generic_hidden","level":0}}});
                for (i, slot) in [0, 2, 4, 5, 6, 10].into_iter().take(count).enumerate() {
                    let cd = 84.2 - i as f64 * 5.;
                    raw["abilities"][format!("ability{slot}")] = json!({
                        "name":format!("enigma_observed_{slot}"), "level":1,"can_cast":false,
                        "cooldown":cd,"max_cooldown":100,"mana_cost":0
                    });
                }
                for (compact, width) in [
                    (true, 184.),
                    (false, 192.),
                    (true, 234.),
                    (true, 244.),
                    (true, 260.),
                    (false, 300.),
                    (false, 336.),
                ] {
                    let text = text_shapes(&render(
                        &ctx,
                        &snapshot,
                        &raw,
                        &mut icons,
                        &knowledge,
                        (width, compact),
                        None,
                    ));
                    let art: Vec<_> = text
                        .iter()
                        .filter(|(t, _, _)| t == glyph("lightning"))
                        .collect();
                    assert_eq!(art.len(), count, "Wrong count of visible spells at {width}");
                    for (i, (_, rect, _)) in art.iter().enumerate() {
                        if i > 0 {
                            assert!(rect.left() > art[i - 1].1.right());
                        }
                        assert_eq!(rect.center().y, art[0].1.center().y);
                        let seconds = (85 - 5 * i).to_string();
                        assert!(text.iter().any(|(t, trect, _)| t == &seconds
                            && (trect.center().x - rect.center().x).abs() < 1.));
                    }
                    let last = art.last().unwrap().1;
                    let (_, timer, color) = text
                        .iter()
                        .find(|(t, rect, _)| t == "85" && rect.left() > last.right())
                        .expect("Missing right-hand seconds");
                    assert!(timer.left() > last.right() && timer.right() <= width - 26.);
                    assert_eq!(*color, Color32::WHITE);
                    assert!(!text.iter().any(|(t, _, _)| t.contains("Observed")
                        || t.contains("1:25")
                        || t == "85s"
                        || t == "85с"
                        || t == "Combo"
                        || t == "Связка"
                        || t == "1"));
                }
            }
        }
    }

    #[test]
    fn expired_peer_respawn_or_disconnect_clears_the_buyback_and_row_tint() {
        let dir = tempfile::tempdir().unwrap();
        let knowledge = ChatText::new(dir.path().into());
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let remote = json!({
            "map":{"clock_time":120,"matchid":"100"},
            "player":{"steamid":"42","team_name":"radiant","gold":550},
            "hero":{"name":"npc_dota_hero_enigma","alive":false,"respawn_seconds":7,
                    "buyback_cost":500,"buyback_cooldown":0}
        });
        let mut snapshot = UiSnapshot {
            teammates: vec![TeamMember {
                endpoint_id: "peer".into(),
                nickname: "Peer".into(),
                frame: TeamFrame::from_gsi(&remote).unwrap(),
                stale: false,
            }],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        for (clock, disconnected, seconds) in
            [(122., false, "5"), (127., false, "—"), (122., true, "—")]
        {
            snapshot.teammates[0].stale = disconnected;
            let local = json!({"map":{"clock_time":clock}});
            let output = render(
                &ctx,
                &snapshot,
                &local,
                &mut icons,
                &knowledge,
                (234., true),
                None,
            );
            let confirmed = seconds == "5";
            let text = text_shapes(&output);
            if disconnected {
                assert!(text.is_empty());
                continue;
            }
            assert!(text.iter().any(|(s, _, _)| s == seconds));
            assert_eq!(
                text.iter()
                    .any(|(s, _, c)| s == glyph("coins") && *c == GOLD),
                confirmed
            );
            assert_eq!(
                output
                    .shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Mesh(m)
                if m.vertices.len() == 4 && m.vertices[0].color != m.vertices[1].color)),
                false
            );
        }
    }

    #[test]
    fn teammates_keep_their_own_limiting_factor_in_both_layouts() {
        let dir = tempfile::tempdir().unwrap();
        let knowledge = ChatText::new(dir.path().into());
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let ctx = egui::Context::default();
        let raw = json!({"map":{"clock_time":300,"matchid":"100"},"player":{"steamid":"1","team_name":"radiant"},
            "hero":{"name":"npc_dota_hero_enigma","xpos":0,"ypos":0,"mana":100,"alive":true},
            "abilities":{"ability1":{"name":"enigma_black_hole","level":1,"mana_cost":80,"cooldown":0,"can_cast":true}}});
        let mut remote = raw.clone();
        remote["hero"]["mana"] = json!(20);
        remote["hero"]["xpos"] = json!(6000);
        remote["abilities"]["ability1"]["cooldown"] = json!(2);
        remote["abilities"]["ability1"]["can_cast"] = json!(false);
        let mut frame = TeamFrame::from_gsi(&remote).unwrap();
        frame.state["metrics"] = json!(PlayerMetrics {
            mana_regen: Some(2.),
            ..Default::default()
        });
        let mut snapshot = UiSnapshot {
            teammates: vec![TeamMember {
                endpoint_id: "peer".into(),
                nickname: "Far".into(),
                frame,
                stale: false,
            }],
            ..Default::default()
        };
        for stale in [false, true] {
            snapshot.teammates[0].stale = stale;
            for compact in [false, true] {
                let text = text_shapes(&render(
                    &ctx,
                    &snapshot,
                    &raw,
                    &mut icons,
                    &knowledge,
                    (252., compact),
                    None,
                ));
                let (_, local, _) = text
                    .iter()
                    .find(|(s, _, color)| s == "0" && *color == Color32::WHITE)
                    .expect("Ready local timer");
                if stale {
                    assert!(!text.iter().any(|(s, _, _)| s == "30" || s == "Far"));
                    continue;
                }
                let (_, remote, color) = text
                    .iter()
                    .find(|(s, _, _)| s == if stale { "—" } else { "30" })
                    .expect("Peer timer");
                assert!(remote.top() > local.bottom());
                assert!((remote.center().x - local.center().x).abs() < 1.);
                assert_eq!(*color, if stale { MUTED } else { MANA_TIMER });
                assert_eq!(text.iter().any(|(s, _, _)| s == "2"), !stale);
            }
        }
    }
}
