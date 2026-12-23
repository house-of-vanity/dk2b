use super::*;
#[path = "combo.rs"]
mod combo;
use crate::overlay_tooltip::Hover as _;
use crate::{
    history_row::{clock_label, hero_name},
    overlay_metrics::{GroupRange, PlayerMetrics},
    readiness::death::{self, Buyback},
    readiness::spell_timing::{self, Timer, Timing},
    team_state::TeamMember,
};

const MANA_TIMER: Color32 = Color32::from_rgb(143, 205, 255);
const ICON_DETAIL: Color32 = Color32::from_rgb(26, 31, 37);
const DEATH_INK: Color32 = Color32::from_rgb(251, 221, 212);
const DIEBACK_INK: Color32 = Color32::from_rgb(255, 87, 89);
const DEAD_PORTRAIT_WASH: Color32 = Color32::from_rgba_unmultiplied_const(134, 18, 34, 98);
const DEAD_ROW_LEFT: Color32 = Color32::from_rgba_unmultiplied_const(155, 44, 54, 88);
const DEAD_ROW_RIGHT: Color32 = Color32::from_rgba_unmultiplied_const(155, 44, 54, 24);
const BUYBACK_MUTED: Color32 = Color32::from_rgb(155, 164, 175);
const AVATAR: f32 = 18.;
const BADGE: f32 = 24.;
const TP: egui::Vec2 = egui::vec2(21., 16.);
const NEUTRAL: egui::Vec2 = egui::vec2(18., 15.);
const PORTRAIT_GAP: f32 = 2.;
const SPELL_GAP: f32 = 3.;
const MAX_SPELL_GAP: f32 = 7.;
const SECTION_GAP: f32 = 5.;
const STATUS_GAP: f32 = 2.;

fn spell_side(compact: bool) -> f32 {
    if compact { 20. } else { 21. }
}

fn resource_width(compact: bool) -> f32 {
    if compact { 76. } else { 82. }
}

/// The native HUD and the painter budget identical, full-size spell cells.
pub(crate) fn row_width(compact: bool, spells: usize) -> f32 {
    AVATAR
        + resource_width(compact)
        + BADGE
        + TP.x
        + NEUTRAL.x
        + PORTRAIT_GAP
        + 2. * SECTION_GAP
        + 2. * STATUS_GAP
        + spells as f32 * spell_side(compact)
        + spells.saturating_sub(1) as f32 * SPELL_GAP
}

struct Row<'a> {
    id: &'a str,
    nickname: &'a str,
    raw: &'a Value,
    metrics: PlayerMetrics,
    observed: Option<f64>,
    elapsed: f64,
    range: Option<GroupRange>,
    distance: Option<f64>,
    trend: Option<crate::team_state::proximity::Trend>,
    stale: bool,
    timing: Timing<'a>,
}

impl<'a> Row<'a> {
    fn peer(
        member: &'a TeamMember,
        local: &Value,
        local_age: f64,
        clock: Option<f64>,
        knowledge: &ChatText,
    ) -> Self {
        let raw = &member.frame.state;
        let metrics: PlayerMetrics =
            serde_json::from_value(raw["metrics"].clone()).unwrap_or_default();
        let age = (clock.unwrap_or(member.frame.clock) - member.frame.clock).max(0.);
        let stale = member.stale || age * 1000. > crate::team_state::STALE_AFTER_MS as f64;
        let (range, distance) =
            if stale || local_age * 1000. > crate::team_state::STALE_AFTER_MS as f64 {
                (GroupRange::Unknown, None)
            } else {
                crate::overlay_metrics::group_location(local, raw)
            };
        Self {
            id: &member.endpoint_id,
            nickname: &member.nickname,
            raw,
            observed: Some(member.frame.clock),
            elapsed: age,
            range: Some(range),
            distance: distance
                .filter(|_| local["hero"]["alive"] == true && raw["hero"]["alive"] == true),
            trend: member
                .proximity_trend
                .filter(|_| age <= 3. && local_age <= 3. && local["map"]["paused"] != true),
            stale,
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

    fn combo_preview(&self) -> Option<spell_timing::ComboMana> {
        self.timing.combo.filter(|_| {
            !self.stale
                && self.raw["hero"]["alive"] == true
                && self
                    .timing
                    .slots
                    .iter()
                    .filter(|s| s.combo_cast)
                    .take(2)
                    .count()
                    == 2
        })
    }

    fn status(&self, language: Language) -> (String, Color32, &'static str) {
        if self.stale {
            return ("—".into(), MUTED, language.text("Stale data"));
        }
        let (value, color, hint) = match &self.timing.timer {
            Timer::Ready if self.timing.combo.is_none() => {
                ("?".into(), MUTED, language.text("Combo mana unknown"))
            }
            Timer::Ready if self.timing.combo.is_some_and(|c| c.missing > 0.) => {
                (glyph("drop").into(), GOLD, language.text("Not enough mana"))
            }
            Timer::Ready => (
                glyph("check").to_owned(),
                MINT,
                language.text("Spells ready"),
            ),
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
            Timer::AtLeast { seconds, reason } => (
                format!("≥{seconds}"),
                if reason.mana_shortage() {
                    MANA_TIMER
                } else {
                    Color32::WHITE
                },
                reason.text(language),
            ),
            Timer::NoActiveSpells => ("—".into(), MUTED, language.text("No learned active spells")),
            Timer::Unknown(reason) => {
                use spell_timing::Reason::*;
                let (mark, color) = match reason {
                    r if r.mana_shortage() => (glyph("drop"), MANA_TIMER),
                    Disabled | Silenced | Stunned | Disarmed | NoCharges => (glyph("hand"), GOLD),
                    _ => ("?", MUTED),
                };
                (mark.into(), color, reason.text(language))
            }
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
        id: "local_player",
        nickname: if snapshot.party.nickname.is_empty() {
            language.text("You")
        } else {
            &snapshot.party.nickname
        },
        raw,
        metrics: snapshot.metrics.clone(),
        observed,
        elapsed: age,
        range: None,
        distance: None,
        trend: None,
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
        .chain(
            peers
                .into_iter()
                .take(4)
                .map(|member| Row::peer(member, raw, age, clock, knowledge)),
        )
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
    if cursor.is_none() {
        return show_live(ui, snapshot, raw, icons, knowledge, false);
    }
    let rows = rows(snapshot, raw, knowledge, cursor, lang(ui), true);
    draw_rows(ui, &rows, icons, knowledge, false);
}

#[derive(Clone, Copy)]
pub(crate) struct PlayerOptions<'a> {
    pub bars: bool,
    pub compact_numbers: bool,
    pub fit_spells: bool,
    pub source: &'a str,
}
impl Default for PlayerOptions<'_> {
    fn default() -> Self {
        Self {
            bars: true,
            compact_numbers: false,
            fit_spells: false,
            source: "all",
        }
    }
}

pub(super) fn show_live(
    ui: &mut Ui,
    snapshot: &UiSnapshot,
    raw: &Value,
    icons: &mut Icons,
    knowledge: &ChatText,
    compact: bool,
) {
    show_configured_players(
        ui,
        snapshot,
        raw,
        icons,
        knowledge,
        compact,
        PlayerOptions::default(),
    );
}

pub(crate) fn show_configured_players(
    ui: &mut Ui,
    snapshot: &UiSnapshot,
    raw: &Value,
    icons: &mut Icons,
    knowledge: &ChatText,
    compact: bool,
    options: PlayerOptions<'_>,
) {
    let (clock, stale) = live_clock(
        &raw["map"],
        snapshot.health.last_received,
        crate::model::now_ms(),
    );
    let mut rows = rows(snapshot, raw, knowledge, clock, lang(ui), true);
    if stale {
        for row in &mut rows {
            row.distance = None;
            if row.range.is_none() {
                row.stale = true;
            } else {
                row.range = Some(GroupRange::Unknown);
            }
        }
    }
    if let (Some(received), Some(game_clock)) = (
        snapshot.health.last_received,
        raw["map"]["clock_time"].as_f64(),
    ) {
        let paused = raw["map"]["paused"].as_bool();
        let now = ui.input(|i| i.time);
        for row in &mut rows {
            let key = ui.id().with(("mana_countdown", row.id));
            let Timer::Wait {
                seconds,
                mana_limited: true,
            } = &mut row.timing.timer
            else {
                ui.data_mut(|d| d.remove::<ManaCountdown>(key));
                continue;
            };
            if stale || row.stale || paused == Some(true) {
                ui.data_mut(|d| d.remove::<ManaCountdown>(key));
                continue;
            }
            // Without a pause flag only advance when the game clock itself advances.
            let time = if paused == Some(false) {
                now
            } else {
                game_clock
            };
            let stream = egui::Id::new((
                snapshot.live_match_id,
                row.raw["hero"]["name"].as_str(),
                paused,
            ));
            let sample = ManaSample {
                received,
                player_clock: row.observed,
                mana: row.raw["hero"]["mana"].as_f64(),
                regen: row.metrics.mana_regen,
            };
            let counter = ui.data_mut(|d| {
                let counter = ManaCountdown::observe(
                    d.get_temp(key),
                    stream,
                    time,
                    game_clock,
                    sample,
                    *seconds,
                );
                d.insert_temp(key, counter);
                counter
            });
            *seconds = counter.remaining(time);
            if paused == Some(false) && *seconds > 1 {
                let next_tick = counter.deadline - time - f64::from(*seconds - 1);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(
                        next_tick.clamp(0.001, 1.),
                    ));
            }
        }
    }
    rows.retain(|row| match options.source {
        "local" => row.id == "local_player",
        "team" => row.id != "local_player",
        _ => true,
    });
    let party_spells = rows.iter().map(|r| r.timing.slots.len()).max().unwrap_or(0);
    for row in &rows {
        ui.push_id(row.id, |ui| {
            draw_configured_row(ui, row, icons, knowledge, compact, party_spells, options)
        });
    }
}

// Keep the predicted ready instant fixed through the one-second quantization of GSI.
// Both the badge and its tooltip consume the resulting row timer.
#[derive(Clone, Copy)]
struct ManaCountdown {
    stream: egui::Id,
    deadline: f64,
    last_draw: f64,
    game_clock: f64,
    sample: ManaSample,
}

#[derive(Clone, Copy, PartialEq)]
struct ManaSample {
    received: i64,
    player_clock: Option<f64>,
    mana: Option<f64>,
    regen: Option<f64>,
}

impl ManaCountdown {
    fn remaining(self, time: f64) -> u32 {
        // A prediction reaching zero is not confirmation from the game.
        (self.deadline - time).ceil().max(1.) as u32
    }

    fn observe(
        previous: Option<Self>,
        stream: egui::Id,
        time: f64,
        game_clock: f64,
        sample: ManaSample,
        seconds: u32,
    ) -> Self {
        let earlier = previous.filter(|p| {
            p.stream == stream && game_clock >= p.game_clock && time >= p.last_draw
                // The HUD may have been hidden throughout a pause.
                && (p.sample == sample || (
                    ((time - p.last_draw) - (game_clock - p.game_clock)).abs() < 3.
                        && p.remaining(time).abs_diff(seconds) < 2
                ))
        });
        Self {
            stream,
            game_clock,
            sample,
            last_draw: time,
            deadline: earlier.map_or(time + f64::from(seconds), |p| p.deadline),
        }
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

pub(super) fn show_recorded_peers(
    ui: &mut Ui,
    members: &[TeamMember],
    local: &Value,
    clock: Option<f64>,
    icons: &mut Icons,
    knowledge: &ChatText,
) {
    let local_age = clock
        .zip(local["map"]["clock_time"].as_f64())
        .map_or(0., |(now, observed)| (now - observed).max(0.));
    let rows: Vec<_> = members
        .iter()
        .map(|member| Row::peer(member, local, local_age, clock, knowledge))
        .collect();
    draw_rows(ui, &rows, icons, knowledge, false);
}

fn draw_rows(
    ui: &mut Ui,
    rows: &[Row<'_>],
    icons: &mut Icons,
    knowledge: &ChatText,
    compact: bool,
) {
    let party_spells = rows
        .iter()
        .map(|row| row.timing.slots.len())
        .max()
        .unwrap_or(0);
    for row in rows {
        ui.push_id(row.id, |ui| {
            draw_row(ui, row, icons, knowledge, compact, party_spells)
        });
    }
}

fn portrait(ui: &Ui, row: &Row<'_>, rect: Rect, death: Option<death::Death>, icons: &mut Icons) {
    let dead = death.is_some();
    let texture = icons.get(ui.ctx(), "heroes", row.hero());
    let p = ui.painter_at(rect);
    if let Some(tex) = texture {
        let [w, h] = tex.size();
        let half = (h as f32 / w.max(1) as f32).min(1.) * 0.5;
        let uv = Rect::from_min_max(egui::pos2(0.5 - half, 0.), egui::pos2(0.5 + half, 1.));
        let tint = if dead {
            Color32::from_rgb(226, 95, 98)
        } else if row.stale {
            MUTED
        } else {
            Color32::WHITE
        };
        p.image(tex.id(), rect, uv, tint);
    } else if !dead {
        p.rect_filled(rect, 3., Color32::from_white_alpha(18));
        let initial = row
            .hero()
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
    if let Some(death) = death {
        p.rect_filled(rect, 0., DEAD_PORTRAIT_WASH);
        paint_skull(&p, rect.center(), 1.35, death.after_buyback);
    }
}

fn row_status(row: &Row<'_>, language: Language) -> (String, Color32, &'static str) {
    let death = death::at(row.raw, row.elapsed, row.stale);
    let unconfirmed_life = death.is_none() && row.raw["hero"]["alive"] != true;
    match death {
        Some(death) => (
            death
                .respawn_seconds
                .map_or_else(|| "—".into(), |s| layout::clock(f64::from(s))),
            DEATH_INK,
            language.text(if death.after_buyback {
                "Death after buyback"
            } else {
                "Time to respawn"
            }),
        ),
        _ if unconfirmed_life && !row.stale => (
            "—".into(),
            MUTED,
            language.text("Awaiting a fresh observation"),
        ),
        _ => row.status(language),
    }
}

fn player_hint(
    ui: &mut Ui,
    row: &Row<'_>,
    _hint: &str,
    _color: Color32,
    icons: &mut Icons,
    knowledge: &ChatText,
) {
    let language = lang(ui);
    ui.set_max_width(186.);
    ui.spacing_mut().item_spacing = egui::vec2(3., 1.);
    ui.spacing_mut().interact_size.y = 12.;
    let (label, color, hint) = row_status(row, language);
    let death = death::at(row.raw, row.elapsed, row.stale);
    let hero = hero_name(row.hero(), knowledge, language);
    ui.add(
        egui::Label::new(RichText::new(format!("{} · {hero}", row.nickname)).strong()).truncate(),
    );
    let shortfall = row.raw["hero"]["mana"]
        .as_f64()
        .filter(|_| !row.stale && row.raw["hero"]["alive"] == true)
        .and_then(|mana| {
            row.timing
                .slots
                .iter()
                .filter_map(|s| match s.state {
                    readiness::State::NoMana(Some(cost)) if cost > mana => Some(cost - mana),
                    _ => None,
                })
                .reduce(f64::max)
        });
    let waiting_for_mana = match row.timing.timer {
        Timer::Wait { mana_limited, .. } => mana_limited,
        Timer::Unknown(reason) | Timer::AtLeast { reason, .. } => reason.mana_shortage(),
        _ => false,
    };
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 44.),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            let status = if label.chars().any(|c| c.is_ascii_digit()) {
                if label.contains(':') {
                    format!("{hint} · {label}")
                } else {
                    format!("{hint} · {label} {}", language.text("s"))
                }
            } else {
                hint.into()
            };
            ui.colored_label(
                if waiting_for_mana && shortfall.is_some() {
                    MUTED
                } else {
                    color
                },
                status,
            );
            if let Some(death) = death {
                ui.colored_label(
                    if death.buyback == Buyback::Available {
                        GOLD
                    } else {
                        MUTED
                    },
                    language.text(match death.buyback {
                        Buyback::Available => "Buyback available",
                        Buyback::Unavailable => "Buyback unavailable",
                        Buyback::Unknown => "Buyback status unknown",
                    }),
                );
            } else {
                if let Some(budget) = row.combo_preview() {
                    combo::show(ui, &row.timing, budget, icons);
                }
                if let Some(missing) = shortfall.filter(|_| row.combo_preview().is_none()) {
                    let mut line =
                        language.format("−{0} mana", &[format!("{:.0}", missing.ceil())]);
                    if let Timer::Wait {
                        seconds,
                        mana_limited: true,
                    } = row.timing.timer
                    {
                        line.push_str(&format!(" · {seconds} {}", language.text("s")));
                    }
                    ui.colored_label(MANA_TIMER, line);
                }
            }
        },
    );
    if let Some(clock) = row.observed {
        ui.small(clock_label(clock));
    }
    if let Some(units) = row.distance.filter(|_| !row.stale) {
        use crate::team_state::proximity::Trend;
        let label = match row.trend {
            Some(Trend::Closing) => "{0} units · closing",
            Some(Trend::Opening) => "{0} units · moving away",
            None => "Distance: {0} units",
        };
        ui.small(language.format(label, &[format!("{units:.0}")]));
    }
    if let Some(range) = row.range {
        ui.small(
            match if row.stale {
                GroupRange::Unknown
            } else {
                range
            } {
                GroupRange::SameLane => language.text("Same lane"),
                GroupRange::Nearby => language.text("Nearby"),
                GroupRange::Distant => language.text("Distant"),
                GroupRange::Unknown => language.text("Position unknown"),
            },
        );
    }
    if !row.stale {
        ui.horizontal(|ui| {
            for (value, unit) in [(row.metrics.gpm, "GPM"), (row.metrics.xpm, "XPM")] {
                if let Some(n) = value {
                    ui.small(format!("{n:.0} {unit}"));
                }
            }
        });
        for (field, regen_field, label, measured) in [
            (
                "health",
                "health_regen",
                glyph("heart"),
                row.metrics.hp_regen,
            ),
            ("mana", "mana_regen", glyph("drop"), row.metrics.mana_regen),
        ] {
            if let Some(n) = row.raw["hero"][field].as_f64() {
                let rate = row.raw["hero"][regen_field]
                    .as_f64()
                    .filter(|r| r.is_finite() && *r >= 0.)
                    .or(measured);
                let label = match rate {
                    Some(r) => format!("{label} {n:.0} +{r:.1}/{}", language.text("s")),
                    None => format!("{label} {n:.0} —/{}", language.text("s")),
                };
                let maximum = row.raw["hero"][format!("max_{field}")].as_f64();
                let ratio = maximum
                    .filter(|m| *m > 0.)
                    .map_or(0., |m| (n / m).clamp(0., 1.) as f32);
                ui.add(
                    egui::ProgressBar::new(ratio)
                        .desired_width(176.)
                        .desired_height(12.)
                        .fill(if field == "health" {
                            Color32::from_rgb(121, 66, 67)
                        } else {
                            Color32::from_rgb(55, 91, 126)
                        })
                        .text(label),
                );
            }
        }
    }
    ui.small(language.text(if row.stale {
        "Last known items"
    } else {
        "Items"
    }));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        ui.spacing_mut().interact_size.y = 16.;
        let side = ((ui.available_width() - 20.) / 8.).clamp(8., 22.);
        for slot in [
            "slot0",
            "slot1",
            "slot2",
            "slot3",
            "slot4",
            "slot5",
            "neutral0",
            "teleport0",
        ] {
            if slot == "neutral0" || slot == "teleport0" {
                ui.add_space(3.);
            }
            let item = if slot == "teleport0" {
                let (name, observed) = teleport(row.raw);
                observed.map(|_| name)
            } else {
                row.raw["items"][slot]["name"]
                    .as_str()
                    .and_then(|s| s.strip_prefix("item_"))
                    .filter(|s| !s.is_empty() && *s != "empty")
            };
            let (art, _) = ui.allocate_exact_size(egui::vec2(side, 16.), Sense::hover());
            if let Some(id) = item {
                image(
                    ui,
                    art,
                    icons
                        .get(ui.ctx(), "items", id)
                        .map(|t| (t, if row.stale { MUTED } else { Color32::WHITE })),
                    "coins",
                );
            } else {
                image(
                    ui,
                    art,
                    None,
                    if row.stale || !row.raw["items"].is_object() {
                        "circle"
                    } else {
                        "minus"
                    },
                );
            }
        }
    });
}

fn teleport(raw: &Value) -> (&str, Option<&Value>) {
    let items = &raw["items"];
    let active = ["slot0", "slot1", "slot2", "slot3", "slot4", "slot5"];
    let name = [
        ("item_travel_boots_2", "travel_boots_2"),
        ("item_travel_boots", "travel_boots"),
    ]
    .into_iter()
    .find(|(id, _)| active.iter().any(|slot| items[*slot]["name"] == *id))
    .map_or("tpscroll", |(_, name)| name);
    // The scroll owns the timer even when Travel Boots supply the artwork.
    let scroll = items.as_object().and_then(|items| {
        items
            .iter()
            .filter(|(slot, _)| slot.starts_with("teleport"))
            .map(|(_, item)| item)
            .chain(active.iter().filter_map(|slot| items.get(*slot)))
            .find(|item| item["name"] == "item_tpscroll")
    });
    (name, scroll)
}

fn teleport_duration(scroll: &Value, knowledge: &ChatText, name: &str) -> Option<f64> {
    positive_seconds(&scroll["max_cooldown"]).or_else(|| {
        knowledge.with_definition("items", name, |definition| {
            let item = definition?;
            if name != "tpscroll" {
                // Valve stores the modified scroll cooldown in AbilityValues.
                // The normalized item catalog exposes the same field in attrib.
                let modifier = &item["values"]["tp_cooldown"];
                let duration = positive_seconds(modifier)
                    .or_else(|| positive_seconds(&modifier["value"]))
                    .or_else(|| {
                        let attr = item["attrib"]
                            .as_array()?
                            .iter()
                            .find(|a| a["key"] == "tp_cooldown")?;
                        positive_seconds(&attr["value"])
                    });
                if duration.is_some() {
                    return duration;
                }
            }
            positive_seconds(&item["cd"])
        })
    })
}

fn draw_teleport(
    ui: &mut Ui,
    row: &Row<'_>,
    rect: Rect,
    id: egui::Id,
    icons: &mut Icons,
    knowledge: &ChatText,
) {
    let (name, scroll) = teleport(row.raw);
    if !row.stale && row.raw["items"].is_object() && scroll.is_none() {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 2., Color32::from_black_alpha(20));
        painter.rect_stroke(
            rect.shrink(0.5),
            2.,
            egui::Stroke::new(0.7_f32, MUTED.gamma_multiply(0.55)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            glyph("minus"),
            FontId::proportional(11.),
            MUTED,
        );
        ui.interact(rect, id, Sense::hover())
            .hud_hover(tr(ui, "No TP scroll"));
        return;
    }
    let observed = scroll.filter(|_| !row.stale);
    let state = observed.map_or(readiness::State::Unknown, |item| {
        match positive_seconds(&item["cooldown"]) {
            Some(cd) if cd > row.elapsed => readiness::State::Cooldown(cd - row.elapsed),
            Some(_) => readiness::State::Unknown,
            None => readiness::state("items", item, &row.raw["hero"], None),
        }
    });
    image(
        ui,
        rect,
        icons
            .get(ui.ctx(), "items", name)
            .map(|t| (t, if row.stale { MUTED } else { Color32::WHITE })),
        "sign-out",
    );
    if let (readiness::State::Cooldown(seconds), Some(scroll)) = (&state, observed) {
        let seconds = *seconds;
        let painter = ui.painter_at(rect);
        cooldown_sector(
            &painter,
            rect,
            seconds,
            teleport_duration(scroll, knowledge, name),
        );
        let label = super::layout::clock(seconds);
        let font =
            FontId::monospace(7.5_f32.min((rect.width() - 2.) / (label.len() as f32 * 0.65)));
        let text = painter.layout_no_wrap(label, font, GOLD);
        let pos = Align2::CENTER_CENTER
            .align_size_within_rect(text.size(), rect)
            .min;
        let stroke = 0.7_f32.max(1. / ui.ctx().pixels_per_point());
        for offset in [
            egui::vec2(-stroke, 0.),
            egui::vec2(stroke, 0.),
            egui::vec2(0., -stroke),
            egui::vec2(0., stroke),
        ] {
            painter.galley_with_override_text_color(pos + offset, text.clone(), Color32::BLACK);
        }
        painter.galley(pos, text, GOLD);
    }
    ui.interact(rect, id, Sense::hover()).hud_hover(format!(
        "{} · {}",
        display_name(knowledge, "items", name, name),
        state.text(lang(ui))
    ));
}

fn draw_neutral(
    ui: &mut Ui,
    row: &Row<'_>,
    rect: Rect,
    id: egui::Id,
    icons: &mut Icons,
    knowledge: &ChatText,
) {
    use readiness::State;
    let item = &row.raw["items"]["neutral0"];
    let Some(name) = item["name"]
        .as_str()
        .and_then(|s| s.strip_prefix("item_"))
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    let (state, duration) = knowledge.with_definition("items", name, |definition| {
        let observed = readiness::state("items", item, &row.raw["hero"], definition);
        let state = match observed {
            _ if row.stale => State::Unknown,
            State::Cooldown(seconds) if seconds > row.elapsed => {
                State::Cooldown(seconds - row.elapsed)
            }
            State::Cooldown(_) => State::Unknown,
            other => other,
        };
        let duration = positive_seconds(&item["max_cooldown"])
            .or_else(|| positive_seconds(&definition?["cd"]));
        (state, duration)
    });
    let tint = match state {
        State::Ready | State::Cooldown(_) => Color32::WHITE,
        State::Passive => Color32::from_gray(210),
        _ => MUTED,
    };
    image(
        ui,
        rect,
        icons.get(ui.ctx(), "items", name).map(|tex| (tex, tint)),
        "coins",
    );
    let color = readiness_badge(ui, rect, &state, duration);
    let response = ui.interact(rect, id, Sense::hover());
    knowledge.attach_effect_tooltip(
        &response,
        rect,
        name,
        if matches!(state, State::Passive) {
            None
        } else {
            Some((state.text(lang(ui)), color))
        },
    );
}

fn paint_skull(p: &egui::Painter, center: egui::Pos2, scale: f32, after_buyback: bool) {
    let ink = if after_buyback {
        DIEBACK_INK
    } else {
        DEATH_INK
    };
    let at = |x, y| center + egui::vec2(x, y) * scale;
    p.circle_filled(at(0., -0.5), 3.75 * scale, ink);
    p.rect_filled(
        Rect::from_center_size(at(0., 2.5), egui::vec2(4.8, 3.5) * scale),
        1.,
        ink,
    );
    for x in [-1.65, 1.65] {
        p.circle_filled(at(x, -0.2), 0.95 * scale, ICON_DETAIL);
    }
    p.line_segment(
        [at(0., 2.8), at(0., 4.1)],
        egui::Stroke::new(0.9 * scale, ICON_DETAIL),
    );
}

/// Two silhouettes stay distinct at the HUD's native size, even over a bright game scene.
fn death_badge(ui: &mut Ui, rect: Rect, _id: egui::Id, death: death::Death) {
    let p = ui.painter_at(rect);
    let y = rect.bottom() - 6.5;
    let skull = egui::pos2(rect.left() + 6.5, y);
    paint_skull(&p, skull, 1., death.after_buyback);
    let coin = egui::pos2(rect.right() - 6.5, y);
    match death.buyback {
        Buyback::Available => {
            p.circle_filled(coin, 4., GOLD);
            let arrow = [
                egui::vec2(1.8, -1.4),
                egui::vec2(1.8, 0.3),
                egui::vec2(-1.6, 0.3),
            ];
            p.add(egui::Shape::line(
                arrow.map(|v| coin + v).to_vec(),
                egui::Stroke::new(0.95_f32, ICON_DETAIL),
            ));
            let head = [
                egui::vec2(-0.2, -1.1),
                egui::vec2(-1.7, 0.3),
                egui::vec2(-0.2, 1.7),
            ];
            p.add(egui::Shape::line(
                head.map(|v| coin + v).to_vec(),
                egui::Stroke::new(0.95_f32, ICON_DETAIL),
            ));
            "Buyback available"
        }
        Buyback::Unavailable => {
            p.circle_stroke(coin, 3.6, egui::Stroke::new(1.1_f32, BUYBACK_MUTED));
            let diagonal = egui::vec2(3.7, -3.7);
            p.line_segment(
                [coin - diagonal, coin + diagonal],
                egui::Stroke::new(2.6_f32, ICON_DETAIL),
            );
            p.line_segment(
                [coin - diagonal, coin + diagonal],
                egui::Stroke::new(1.2_f32, BUYBACK_MUTED),
            );
            "Buyback unavailable"
        }
        Buyback::Unknown => {
            p.text(
                coin,
                Align2::CENTER_CENTER,
                "?",
                FontId::monospace(9.),
                BUYBACK_MUTED,
            );
            "Buyback status unknown"
        }
    };
}

fn proximity_color(units: f64) -> Color32 {
    let far = (units / crate::overlay_metrics::NEARBY_RADIUS).clamp(0., 1.) as f32;
    let near = egui::Rgba::from(Color32::from_rgb(92, 224, 153));
    let distant = egui::Rgba::from(Color32::from_rgb(134, 144, 154));
    (near * (1. - far) + distant * far).into()
}

fn draw_row(
    ui: &mut Ui,
    row: &Row<'_>,
    icons: &mut Icons,
    knowledge: &ChatText,
    compact: bool,
    party_spells: usize,
) {
    draw_configured_row(
        ui,
        row,
        icons,
        knowledge,
        compact,
        party_spells,
        PlayerOptions::default(),
    );
}

// Keep the party's spell columns aligned. The last column holds TP and the
// neutral item vertically, leaving the full height of the timer for buyback.
fn fitted_strip(width: f32, spells: usize, compact: bool) -> (f32, f32, usize, f32) {
    let budget =
        width - AVATAR - PORTRAIT_GAP - 2. * FITTED_SECTION_GAP - BADGE - STATUS_GAP - TP.x;
    let columns = (((budget - 54. + 1.) / 15.).floor().max(1.) as usize).min(spells.max(4));
    let gap = 1.;
    let usable = budget - gap * (columns - 1) as f32;
    let side = ((usable - 60.) / columns as f32).clamp(14., spell_side(compact));
    let bars = (usable - side * columns as f32).clamp(1., resource_width(compact));
    let gap = ((budget - bars - side * columns as f32) / (columns - 1).max(1) as f32)
        .clamp(gap, MAX_SPELL_GAP);
    (side, bars, columns, gap)
}

const FITTED_SECTION_GAP: f32 = 2.;

fn draw_configured_row(
    ui: &mut Ui,
    row: &Row<'_>,
    icons: &mut Icons,
    knowledge: &ChatText,
    compact: bool,
    party_spells: usize,
    options: PlayerOptions<'_>,
) {
    let language = lang(ui);
    let death = death::at(row.raw, row.elapsed, row.stale);
    let unconfirmed_life = death.is_none() && row.raw["hero"]["alive"] != true;
    let unconfirmed_spells = row.stale || unconfirmed_life;
    let (label, color, hint) = row_status(row, language);
    // Reserve both lines of digits including the font's descenders and pixel rounding.
    let row_height = 27.;
    let count = row.timing.slots.len();
    let width = ui.available_width().max(1.);
    let fitted = options.fit_spells && width < row_width(compact, party_spells.max(4));
    let (side, bars_width, columns, gap) = if fitted {
        fitted_strip(width, party_spells, compact)
    } else {
        let side = spell_side(compact);
        let ideal_resources = resource_width(compact);
        let surplus = width - row_width(compact, party_spells);
        let intervals = party_spells.saturating_sub(1) as f32;
        // Give a spare slot's width back to the gaps across the active spell strip.
        // The resource bars use the remaining room in a wide replay panel.
        let extra_gaps = surplus.clamp(0., intervals * (MAX_SPELL_GAP - SPELL_GAP));
        let bars_width = (ideal_resources + surplus - extra_gaps).clamp(64., 110.);
        // Embedded/replay panels can be narrower than the native HUD. Wrap the
        // spell strip there instead of scaling either the artwork or its countdown.
        let spell_space = width - row_width(compact, 0) + ideal_resources - bars_width;
        let columns = ((spell_space + SPELL_GAP + 0.01) / (side + SPELL_GAP))
            .floor()
            .max(1.) as usize;
        let columns_used = columns.min(party_spells);
        let gap = if columns_used > 1 {
            ((spell_space - columns_used as f32 * side) / (columns_used - 1) as f32)
                .clamp(SPELL_GAP, MAX_SPELL_GAP)
        } else {
            SPELL_GAP
        };
        (side, bars_width, columns, gap)
    };
    let lines = count.div_ceil(columns).max(1);
    let height = row_height + (lines - 1) as f32 * (side + SPELL_GAP);
    let (bounds, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    if !compact {
        ui.painter()
            .rect_filled(bounds, 4., Color32::from_white_alpha(8));
    }
    if death.is_some() {
        let mut wash = egui::Mesh::default();
        wash.colored_vertex(bounds.left_top(), DEAD_ROW_LEFT);
        wash.colored_vertex(bounds.right_top(), DEAD_ROW_RIGHT);
        wash.colored_vertex(bounds.right_bottom(), DEAD_ROW_RIGHT);
        wash.colored_vertex(bounds.left_bottom(), DEAD_ROW_LEFT);
        wash.add_triangle(0, 1, 2);
        wash.add_triangle(0, 2, 3);
        ui.painter().add(wash);
    }
    let mid = bounds.center().y;
    let top = mid - row_height / 2.;
    let painter = ui.painter_at(bounds);
    let avatar = Rect::from_min_size(
        egui::pos2(bounds.left(), mid - AVATAR / 2.),
        egui::Vec2::splat(AVATAR),
    );
    portrait(ui, row, avatar, death, icons);
    if let Some(units) = row.distance.filter(|_| death.is_none()) {
        let stripe = Rect::from_min_size(avatar.min, egui::vec2(3., avatar.height()));
        painter.rect_filled(stripe.expand(0.5), 1., ICON_DETAIL);
        painter.rect_filled(stripe, 1., proximity_color(units));
    }
    let resources = Rect::from_min_size(
        egui::pos2(avatar.right() + PORTRAIT_GAP, top),
        egui::vec2(bars_width, row_height),
    );
    let has_score = ["kills", "deaths", "assists"]
        .iter()
        .any(|key| row.raw["player"][*key].is_number());
    let kda = (!row.stale && has_score).then(|| crate::hud::kda(row.raw));
    for (index, field, maximum, tint, background) in [
        (
            0,
            "health",
            "max_health",
            Color32::from_rgb(157, 66, 75),
            Color32::from_rgb(52, 33, 40),
        ),
        (
            1,
            "mana",
            "max_mana",
            Color32::from_rgb(53, 100, 163),
            Color32::from_rgb(29, 42, 61),
        ),
    ] {
        let track = Rect::from_min_size(
            resources.min + egui::vec2(0., 1. + index as f32 * 13.),
            egui::vec2(resources.width(), 12.),
        );
        let value = (!row.stale)
            .then(|| row.raw["hero"][field].as_f64())
            .flatten();
        let digits = match value {
            Some(v)
                if (options.compact_numbers && v >= 1000.) || (field == "health" && v > 5000.) =>
            {
                format!("{:.1}k", v / 1000.)
            }
            _ => layout::number(value),
        };
        if options.bars {
            painter.rect_filled(track, 2., background);
        }
        if let Some(ratio) = value
            .filter(|_| options.bars)
            .zip(row.raw["hero"][maximum].as_f64())
            .filter(|(_, max)| *max > 0.)
            .map(|(v, max)| (v / max).clamp(0., 1.))
        {
            painter.rect_filled(
                Rect::from_min_size(
                    track.min,
                    egui::vec2(track.width() * ratio as f32, track.height()),
                ),
                2.,
                tint,
            );
        }
        let value_rect = painter.text(
            track.left_center() + egui::vec2(3., 0.),
            Align2::LEFT_CENTER,
            digits,
            FontId::monospace(10.),
            if value.is_some() {
                Color32::from_gray(246)
            } else {
                MUTED
            },
        );
        if let Some(score) = kda.as_deref() {
            let (label, size, color) = if index == 0 {
                ("KDA", 7., Color32::from_gray(207))
            } else {
                (score, 9., Color32::from_gray(246))
            };
            let available = (track.right() - value_rect.right() - 6.).max(1.);
            let galley =
                painter.layout_no_wrap(label.to_owned(), FontId::proportional(size), color);
            let galley = if galley.size().x > available {
                let fit = FontId::proportional(size * available / galley.size().x);
                painter.layout_no_wrap(label.to_owned(), fit, color)
            } else {
                galley
            };
            let pos = track.right_center() - egui::vec2(galley.size().x + 3., galley.size().y / 2.);
            painter.galley(pos, galley, color);
        }
    }
    let first = egui::pos2(
        resources.right()
            + if fitted {
                FITTED_SECTION_GAP
            } else {
                SECTION_GAP
            },
        bounds.top() + (row_height - side) / 2.,
    );
    for (index, slot) in row.timing.slots.iter().enumerate() {
        let offset = egui::vec2(
            (index % columns) as f32 * (side + gap),
            (index / columns) as f32 * (side + SPELL_GAP),
        );
        let rect = Rect::from_min_size(first + offset, egui::Vec2::splat(side));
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
    }
    let tp = if fitted {
        Rect::from_min_size(
            egui::pos2(bounds.right() - TP.x, top),
            egui::vec2(TP.x, 13.),
        )
    } else {
        Rect::from_min_size(egui::pos2(bounds.right() - TP.x, mid - TP.y / 2.), TP)
    };
    let timer_rect = Rect::from_min_size(
        egui::pos2(tp.left() - STATUS_GAP - BADGE, top),
        egui::vec2(BADGE, row_height),
    );
    let neutral = if fitted {
        Rect::from_center_size(
            egui::pos2(tp.center().x, top + 20.5),
            egui::vec2(NEUTRAL.x, 13.),
        )
    } else {
        Rect::from_center_size(
            egui::pos2(timer_rect.left() - STATUS_GAP - NEUTRAL.x / 2., mid),
            NEUTRAL,
        )
    };
    draw_neutral(
        ui,
        row,
        neutral,
        response.id.with("neutral"),
        icons,
        knowledge,
    );
    draw_teleport(ui, row, tp, response.id.with("tp"), icons, knowledge);
    let timer_at = if let Some(death) = death {
        death_badge(ui, timer_rect, response.id.with("buyback"), death);
        egui::pos2(timer_rect.center().x, timer_rect.top() + 6.5)
    } else {
        timer_rect.center()
    };
    let font_size: f32 = if death.is_some() || label == "—" {
        10.
    } else {
        13.
    };
    if color == GOLD && label == glyph("drop") {
        combo::badge(&painter, timer_at);
    } else {
        painter.text(
            timer_at,
            Align2::CENTER_CENTER,
            &label,
            if [glyph("check"), glyph("drop"), glyph("hand")].contains(&label.as_str()) {
                FontId::proportional(13.)
            } else {
                FontId::monospace(font_size.min(BADGE / (label.chars().count() as f32 * 0.62)))
            },
            color,
        );
    }
    let left = avatar.union(resources);
    let status_zone = ui.ctx().pointer_hover_pos().is_some_and(|p| {
        let p = ui
            .ctx()
            .layer_transform_to_global(ui.layer_id())
            .map_or(p, |t| t.inverse() * p);
        timer_rect.contains(p) || left.contains(p)
    });
    let status = ui.interact(
        left.union(timer_rect),
        response.id.with("player_status"),
        Sense::hover(),
    );
    if status_zone {
        status.hud_hover_ui(|ui| player_hint(ui, row, hint, color, icons, knowledge));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::team_state::TeamFrame;
    use serde_json::json;

    #[test]
    fn hovered_status_updates_without_pointer_movement_and_always_shows_inventory() {
        let ctx = egui::Context::default();
        ctx.style_mut(|s| {
            s.interaction.tooltip_delay = 0.;
            s.interaction.show_tooltips_only_when_still = false;
        });
        let dir = tempfile::tempdir().unwrap();
        let knowledge = ChatText::new(dir.path().into());
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let snapshot = UiSnapshot::default();
        let mut raw = json!({"hero":{"name":"npc_dota_hero_enigma","alive":true,"health":1000,"max_health":1200,"mana":600,"max_mana":700,"mana_regen":3.},
            "abilities":{"ability0":{"name":"enigma_malefice","level":4,"mana_cost":110,"cooldown":0,"can_cast":true}},
            "items":{"slot0":{"name":"item_branches"}}});
        let pointer = egui::pos2(320. - TP.x - STATUS_GAP - BADGE / 2., 13.);
        for _ in 0..3 {
            render(
                &ctx,
                &snapshot,
                &raw,
                &mut icons,
                &knowledge,
                (320., true),
                Some(pointer),
            );
        }
        for (alive, mana, cooldown) in [
            (true, 600, 0),
            (false, 0, 0),
            (true, 20, 0),
            (true, 600, 18),
            (true, 600, 0),
        ] {
            raw["hero"]["alive"] = alive.into();
            raw["hero"]["mana"] = mana.into();
            raw["hero"]["respawn_seconds"] = 32.into();
            raw["abilities"]["ability0"]["cooldown"] = cooldown.into();
            raw["abilities"]["ability0"]["can_cast"] =
                (alive && mana >= 110 && cooldown == 0).into();
            let roster = rows(&snapshot, &raw, &knowledge, None, Language::English, true);
            let (_, _, expected) = row_status(&roster[0], Language::English);
            let output = render(
                &ctx,
                &snapshot,
                &raw,
                &mut icons,
                &knowledge,
                (320., true),
                None,
            );
            let texts = text_shapes(&output);
            assert!(
                texts.iter().any(|(t, _, _)| t.contains(expected)),
                "missing {expected}: {texts:?}"
            );
            assert!(texts.iter().any(|(t, _, _)| t == "Items"));
        }
    }

    #[test]
    fn ready_silencer_card_shows_ultimate_alternatives_and_shortfall_on_one_line() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let knowledge = ChatText::new(dir.path().into());
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let raw = json!({"hero":{"name":"npc_dota_hero_silencer","alive":true,"mana":502},
            "abilities":{
            "ability0":{"name":"silencer_curse_of_the_silent","level":1,"can_cast":true},
            "ability2":{"name":"silencer_last_word","level":3,"can_cast":true},
            "ability4":{"name":"silencer_global_silence","level":1,"ultimate":true,"can_cast":true}
        }});
        let snapshot = UiSnapshot::default();
        let roster = rows(&snapshot, &raw, &knowledge, None, Language::English, true);
        let row = &roster[0];
        let (_, color, hint) = row.status(Language::English);
        assert_eq!(color, GOLD);
        for width in [140., 186.] {
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ui.set_width(width);
                    player_hint(ui, row, hint, color, &mut icons, &knowledge);
                });
            });
            let texts = text_shapes(&output);
            let rect = |name: &str| texts.iter().find(|(s, _, _)| s == name).unwrap().1;
            let mana = rect(&format!("{} 202", glyph("drop")));
            let deficit = rect("−28");
            let either = rect("/");
            assert!(mana.right() < either.left() && either.right() < deficit.left());
            assert!((mana.center().y - deficit.center().y).abs() < 1.);
            assert!(deficit.right() - rect("→").left() < width);
        }
    }

    #[test]
    fn player_card_keeps_inventory_on_one_line_and_combines_mana_status() {
        let ctx = egui::Context::default();
        let dir = tempfile::tempdir().unwrap();
        let knowledge = ChatText::new(dir.path().into());
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let mut raw = json!({
            "hero":{"name":"npc_dota_hero_silencer","alive":true,"mana":73,"mana_regen":2},
            "abilities":{"ability0":{"name":"silencer_curse_of_the_silent","level":1,"cooldown":0,"can_cast":false}},
            "items":{"neutral0":{"name":"item_trusty_shovel"}}
        });
        for i in 0..6 {
            raw["items"][format!("slot{i}")] = json!({"name":"item_branches"});
        }
        let snapshot = UiSnapshot::default();
        let roster = rows(&snapshot, &raw, &knowledge, None, Language::English, true);
        let row = &roster[0];
        let (_, color, hint) = row.status(Language::English);
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_width(186.);
                player_hint(ui, row, hint, color, &mut icons, &knowledge);
            });
        });
        let text = text_shapes(&output);
        let status: Vec<_> = text
            .iter()
            .filter(|(_, _, color)| *color == MANA_TIMER)
            .collect();
        assert_eq!(status.len(), 1);
        assert_eq!(status[0].0, "−47 mana · 24 s");
        assert!(
            text.iter()
                .any(|(s, _, _)| s == &format!("{} 73 +2.0/s", glyph("drop")))
        );
        let items: Vec<_> = text
            .iter()
            .filter(|(s, _, _)| s == glyph("coins"))
            .collect();
        assert_eq!(items.len(), 7);
        assert!(
            items
                .windows(2)
                .all(|p| p[0].1.center().y == p[1].1.center().y && p[0].1.right() < p[1].1.left())
        );
    }

    #[test]
    fn teleport_uses_scroll_cooldown_and_equipped_travel_boots_tier() {
        let mut raw = json!({"items": {
            "teleport0":{"name":"item_tpscroll","cooldown":67,"can_cast":false},
            "slot0":{"name":"item_travel_boots","cooldown":0},
            "stash0":{"name":"item_travel_boots_2","cooldown":0},
            "backpack0":{"name":"item_tpscroll","cooldown":0}
        }});
        let (icon, source) = teleport(&raw);
        assert_eq!(icon, "travel_boots");
        assert_eq!(source.unwrap()["cooldown"], 67);
        raw["items"]["slot0"]["name"] = json!("item_travel_boots_2");
        assert_eq!(teleport(&raw).0, "travel_boots_2");
        raw["items"]["slot0"]["name"] = json!("empty");
        assert_eq!(teleport(&raw).0, "tpscroll");
        raw["items"].as_object_mut().unwrap().remove("teleport0");
        assert!(teleport(&raw).1.is_none());
        raw["items"]["teleport0"] = json!({"name":"empty"});
        assert!(teleport(&raw).1.is_none());
        raw["items"]["teleport0"] = json!({"name":"item_tpscroll","charges":1});
        assert!(teleport(&raw).1.is_some());
    }

    #[test]
    fn teleport_duration_prefers_live_data_then_the_equipped_item_definition() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("items.json"),
            json!({
                "tpscroll":{"cd":80},
                "travel_boots":{"cd":false,"attrib":[{"key":"tp_cooldown","value":"40"}]},
                "travel_boots_2":{"values":{"tp_cooldown":{"value":"35"}}}
            })
            .to_string(),
        )
        .unwrap();
        let knowledge = ChatText::new(dir.path().into());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !knowledge.with_definition("items", "tpscroll", |d| d.is_some()) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        for (item, expected) in [
            ("tpscroll", 80.),
            ("travel_boots", 40.),
            ("travel_boots_2", 35.),
        ] {
            assert_eq!(
                teleport_duration(&Value::Null, &knowledge, item),
                Some(expected)
            );
            assert_eq!(
                teleport_duration(&json!({"max_cooldown":27.5}), &knowledge, item),
                Some(27.5)
            );
        }
    }

    #[test]
    fn mana_countdown_ticks_between_packets_and_reanchors_only_on_a_real_change() {
        let stream = egui::Id::new("local");
        let mut previous = None;
        let mut tick = |wall: f64, game, packet, seconds, stream| {
            let sample = ManaSample {
                received: packet,
                player_clock: Some(game),
                mana: None,
                regen: None,
            };
            let next = ManaCountdown::observe(previous, stream, wall, game, sample, seconds);
            previous = Some(next);
            next.remaining(wall)
        };
        assert_eq!(tick(0., 15., 1, 11, stream), 11);
        assert_eq!(tick(0.4, 15., 2, 10, stream), 11);
        assert_eq!(tick(1.0, 16., 3, 10, stream), 10);
        assert_eq!(tick(1.25, 16., 4, 11, stream), 10);
        assert_eq!(tick(2.0, 16., 4, 11, stream), 9);
        assert_eq!(tick(3.0, 18., 5, 10, stream), 10); // two seconds above prediction
        assert_eq!(tick(3.1, 18., 6, 28, stream), 28); // another spell spent mana
        assert_eq!(tick(3.2, 18., 7, 6, stream), 6); // mana restored
        assert_eq!(tick(9.4, 18., 7, 6, stream), 1); // no new packet
        assert_eq!(tick(9.5, -1., 8, 2, stream), 2); // game clock rewound
        assert_eq!(tick(9.6, -1., 9, 3, egui::Id::new("next match")), 3);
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
                        show_live(ui, &snapshot, &raw, &mut icons, &knowledge, true)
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
                                .scope(|ui| show_live(ui, snapshot, raw, icons, knowledge, true))
                                .response;
                            if width >= row_width(true, 6) {
                                assert!(
                                    response.rect.height()
                                        <= (27. + ui.spacing().item_spacing.y)
                                            * (1 + snapshot.teammates.len()) as f32
                                            + 0.1
                                );
                            }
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

    fn spell_borders(output: &egui::FullOutput) -> Vec<Rect> {
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(r) if r.stroke.width == 1. && r.fill == Color32::TRANSPARENT => {
                    Some(r.rect)
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn neutral_slot_is_between_spells_and_timer_and_dieback_has_its_own_skull() {
        let dir = tempfile::tempdir().unwrap();
        let knowledge = ChatText::new(dir.path().into());
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let ctx = egui::Context::default();
        let snapshot = UiSnapshot::default();
        let mut raw = json!({"hero":{"name":"npc_dota_hero_lion","alive":true},
            "items":{"neutral0":{"name":"item_trusty_shovel","cooldown":47,"can_cast":false}},
            "abilities":{"ability0":{"name":"lion_impale","level":1,"can_cast":true}}});
        for compact in [true, false] {
            let size = (row_width(compact, 6), compact);
            let out = render(&ctx, &snapshot, &raw, &mut icons, &knowledge, size, None);
            let borders = spell_borders(&out);
            let neutral = borders.iter().find(|r| r.size() == NEUTRAL).unwrap();
            assert!(neutral.left() > borders[0].right() && neutral.right() < size.0 - TP.x - BADGE);
            assert!(
                text_shapes(&out)
                    .iter()
                    .any(|(s, r, _)| s == "47" && neutral.contains(r.center()))
            );
        }
        raw["hero"]["alive"] = json!(false);
        raw["player"]["deaths"] = json!(4);
        raw["hero"][death::BUYBACK_LIFE] = json!(3);
        let out = render(
            &ctx,
            &snapshot,
            &raw,
            &mut icons,
            &knowledge,
            (260., true),
            None,
        );
        assert_eq!(
            out.shapes
                .iter()
                .filter(|s| matches!(&s.shape, egui::Shape::Circle(c) if c.fill==DIEBACK_INK))
                .count(),
            2
        );
    }

    #[test]
    fn mixed_party_keeps_status_and_centered_teleport_sweeps_in_shared_right_columns() {
        let dir = tempfile::tempdir().unwrap();
        let knowledge = ChatText::new(dir.path().into());
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let ctx = egui::Context::default();
        let player = |count, alive, cooldown| {
            let mut raw = json!({
                "player":{"steamid":if alive {"1"} else {"2"}, "team_name":"radiant"},
                "map":{"clock_time":100,"matchid":"1000","paused":true},
                "hero":{"name":"npc_dota_hero_enigma","alive":alive,"mana":500,"respawn_seconds":19},
                "items":{"teleport0":{"name":"item_tpscroll","cooldown":cooldown,"max_cooldown":80,"can_cast":false}}
            });
            for i in 0..count {
                raw["abilities"][format!("ability{i}")] = json!({
                    "name":format!("enigma_spell_{i}"),"level":1,"mana_cost":0,"can_cast":true,"cooldown":0
                });
            }
            raw
        };
        for (local_count, peer_count) in [(4, 6), (6, 4)] {
            let local = player(local_count, true, 40);
            let peer = player(peer_count, false, 20);
            let snapshot = UiSnapshot {
                teammates: vec![TeamMember {
                    proximity_trend: None,
                    endpoint_id: "peer".into(),
                    nickname: "Peer".into(),
                    frame: TeamFrame::from_gsi(&peer).unwrap(),
                    stale: false,
                }],
                ..Default::default()
            };
            for compact in [true, false] {
                for width in [200., row_width(compact, 6), 320.] {
                    let output = render(
                        &ctx,
                        &snapshot,
                        &local,
                        &mut icons,
                        &knowledge,
                        (width, compact),
                        None,
                    );
                    let spells = spell_borders(&output);
                    assert_eq!(spells.len(), 10);
                    assert_eq!(spells[0].left(), spells[local_count].left());
                    let sectors: Vec<_> = output
                        .shapes
                        .iter()
                        .filter_map(|s| match &s.shape {
                            egui::Shape::Mesh(m)
                                if m.vertices[0].color == Color32::from_black_alpha(170) =>
                            {
                                Some(m)
                            }
                            _ => None,
                        })
                        .collect();
                    assert_eq!(sectors.len(), 2);
                    for (index, (label, status)) in [("40", glyph("check")), ("20", "19")]
                        .into_iter()
                        .enumerate()
                    {
                        let mesh = sectors[index];
                        let center = mesh.vertices[0].pos;
                        assert!((center.x - (width - TP.x / 2.)).abs() < 0.01);
                        let end = mesh.vertices.last().unwrap().pos;
                        let end_at = if index == 0 {
                            egui::vec2(0., 8.)
                        } else {
                            egui::vec2(8., 0.)
                        };
                        assert!(end.distance(center + end_at) < 0.01);
                        let mut outline = 0;
                        let mut digits = None;
                        for shape in &output.shapes {
                            if let egui::Shape::Text(t) = &shape.shape
                                && t.galley.job.text == label
                            {
                                if t.override_text_color == Some(Color32::BLACK) {
                                    outline += 1;
                                } else {
                                    digits = Some(t);
                                }
                            }
                        }
                        let digits = digits.expect("Teleport seconds");
                        assert!(
                            digits
                                .galley
                                .rect
                                .translate(digits.pos.to_vec2())
                                .center()
                                .distance(center)
                                < 1.
                        );
                        assert!(digits.galley.job.sections[0].format.font_id.size < 8.);
                        assert_eq!(outline, 4);
                        let badge = text_shapes(&output)
                            .into_iter()
                            .find(|(s, _, _)| s == status)
                            .unwrap()
                            .1;
                        assert!(
                            (badge.center().x - (width - TP.x - STATUS_GAP - BADGE / 2.)).abs()
                                < 1.
                        );
                    }
                }
            }
        }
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
            for (raw, seconds, buyback, hint) in [
                (&ready, glyph("check"), None, ""),
                (&waiting, "98", None, ""),
                (
                    &dead,
                    "2:06",
                    Some(Buyback::Available),
                    language.text("Buyback available"),
                ),
                (
                    &broke,
                    "2:06",
                    Some(Buyback::Unavailable),
                    language.text("Buyback unavailable"),
                ),
                (
                    &no_cost,
                    "2:06",
                    Some(Buyback::Unknown),
                    language.text("Buyback status unknown"),
                ),
                (&unconfirmed, "—", None, ""),
                (&ready, glyph("check"), None, ""),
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
                        if m.vertices.len() == 4
                            && m.vertices[0].color == DEAD_ROW_LEFT
                            && m.vertices[1].color == DEAD_ROW_RIGHT =>
                    {
                        Some(m)
                    }
                    _ => None,
                });
                assert_eq!(gradient.is_some(), buyback.is_some());
                if let Some(mesh) = gradient {
                    assert_eq!(mesh.calc_bounds().width(), 234.);
                }
                let spells = spell_borders(&output);
                assert_eq!(spells.len(), 6);
                assert_eq!(
                    spell_positions.get_or_insert_with(|| spells.clone()),
                    &spells
                );
                let badge_x = 234. - TP.x - STATUS_GAP - BADGE / 2.;
                let timer = text
                    .iter()
                    .find(|(s, r, _)| s == seconds && (r.center().x - badge_x).abs() < 1.)
                    .unwrap()
                    .1;
                assert!(timer.left() > spells[5].right());
                assert!(!text.iter().any(|(s, _, _)| ["Ready", "Dead", "Готово", "Мёртв"].contains(&s.as_str())));
                let dead_portrait = output.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Rect(r) if r.fill == DEAD_PORTRAIT_WASH => Some(r.rect),
                    _ => None,
                });
                assert_eq!(dead_portrait.is_some(), buyback.is_some());
                if let Some(avatar) = dead_portrait {
                    assert_eq!(avatar.size(), egui::Vec2::splat(AVATAR));
                    let silhouette = output
                        .shapes
                        .iter()
                        .filter_map(|s| match &s.shape {
                            egui::Shape::Circle(c)
                                if c.fill == DEATH_INK && avatar.contains(c.center) =>
                            {
                                Some(Rect::from_center_size(
                                    c.center,
                                    egui::Vec2::splat(2. * c.radius),
                                ))
                            }
                            egui::Shape::Rect(r)
                                if r.fill == DEATH_INK && avatar.contains_rect(r.rect) =>
                            {
                                Some(r.rect)
                            }
                            _ => None,
                        })
                        .fold(Rect::NOTHING, Rect::union);
                    assert!(avatar.contains_rect(silhouette));
                    assert!(silhouette.center().distance(avatar.center()) < 0.01);
                    assert!(silhouette.width() > AVATAR / 2.);
                }
                let skull = output.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Circle(c)
                        if c.fill == DEATH_INK && c.center.x > spells[5].right() =>
                    {
                        Some(c)
                    }
                    _ => None,
                });
                assert_eq!(skull.is_some(), buyback.is_some());
                if let Some(expected) = buyback {
                    let skull = skull.unwrap();
                    assert!(skull.center.y - skull.radius >= timer.bottom() - 1.);
                    let coin = egui::pos2(badge_x + BADGE / 2. - 6.5, skull.center.y + 0.5);
                    assert!(skull.center.x + skull.radius < coin.x - 4.);
                    assert_eq!(
                        output.shapes.iter().any(|s| matches!(&s.shape,
                        egui::Shape::Circle(c) if c.fill == GOLD && c.center.distance(coin) < 0.1)),
                        expected == Buyback::Available
                    );
                    assert_eq!(
                        output.shapes.iter().any(|s| matches!(&s.shape,
                        egui::Shape::LineSegment { stroke, .. } if stroke.color == BUYBACK_MUTED)),
                        expected == Buyback::Unavailable
                    );
                    assert_eq!(
                        text.iter().any(|(s, r, _)| s == "?" && r.contains(coin)),
                        expected == Buyback::Unknown
                    );
                    frame(Some(coin));
                    let tooltip = text_shapes(&frame(None));
                    assert!(tooltip.iter().any(|(text, _, _)| text == hint), "{hint}");
                }
            }
        }
    }

    #[test]
    fn four_to_six_spells_keep_their_original_art_size_and_readable_seconds() {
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
            for count in [4, 5, 6] {
                let mut raw = json!({"hero":{"name":"npc_dota_hero_enigma","health":1595,"max_health":3190,"mana":600,"max_mana":2400,"alive":true},
                    "player":{"kills":12,"deaths":0,"assists":27},
                    "items":{"neutral0":{"name":"item_trusty_shovel","cooldown":0,"can_cast":true}},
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
                    (true, row_width(true, count)),
                    (false, row_width(false, count)),
                    (true, row_width(true, 6)),
                    (false, row_width(false, 6)),
                    (true, 234.),
                    (true, 244.),
                    (true, 260.),
                    (false, 300.),
                    (false, 336.),
                ] {
                    let output = render(
                        &ctx,
                        &snapshot,
                        &raw,
                        &mut icons,
                        &knowledge,
                        (width, compact),
                        None,
                    );
                    let text = text_shapes(&output);
                    let mut art = spell_borders(&output);
                    assert!(!text.iter().any(|(t, _, _)| t.contains("Очень")));
                    for (label, fraction, fill) in [
                        ("1595", 0.5, Color32::from_rgb(157, 66, 75)),
                        ("600", 0.25, Color32::from_rgb(53, 100, 163)),
                    ] {
                        let number = text.iter().find(|(t, _, _)| t == label).unwrap().1;
                        let bar = output
                            .shapes
                            .iter()
                            .find_map(|s| match &s.shape {
                                egui::Shape::Rect(r) if r.fill == fill => Some(r.rect),
                                _ => None,
                            })
                            .unwrap();
                        let track_width = art[0].left() - SECTION_GAP - bar.left();
                        assert!(track_width >= 64. && bar.height() >= 11.);
                        assert!((bar.width() - track_width * fraction).abs() < 0.01);
                        assert!(number.left() >= bar.left() && number.right() < art[0].left());
                        assert!((bar.center().y - number.center().y).abs() < 1.);
                        let kda = if label == "1595" { "KDA" } else { "12/0/27" };
                        let score = text.iter().find(|(t, _, _)| t == kda).unwrap().1;
                        assert!(
                            score.left() > number.right()
                                && score.right() <= bar.left() + track_width
                        );
                        assert!((score.center().y - number.center().y).abs() < 1.);
                    }
                    let neutral = art.pop().unwrap();
                    assert_eq!(neutral.size(), NEUTRAL);
                    assert_eq!(art.len(), count, "Wrong count of visible spells at {width}");
                    let side = if compact { 20. } else { 21. };
                    for (i, rect) in art.iter().enumerate() {
                        assert!(
                            (rect.size() - egui::Vec2::splat(side)).length() < 0.01,
                            "Shrunk spell at {width}"
                        );
                        if i > 0 {
                            let prev = art[i - 1];
                            if rect.top() == prev.top() {
                                let gap = rect.left() - prev.right();
                                assert!((SPELL_GAP - 0.01..=MAX_SPELL_GAP + 0.01).contains(&gap));
                            } else {
                                assert!(width < row_width(compact, count));
                                assert_eq!(rect.top(), prev.bottom() + SPELL_GAP);
                                assert_eq!(rect.left(), art[0].left());
                            }
                        }
                        let seconds = (85 - 5 * i).to_string();
                        assert!(text.iter().any(|(t, trect, _)| t == &seconds
                            && rect.contains(trect.center())));
                    }
                    let end = art.iter().map(Rect::right).fold(0., f32::max);
                    assert!(neutral.left() - end >= SECTION_GAP - 0.01);
                    if count == 5 && width == row_width(compact, 6) {
                        assert!((neutral.left() - end - SECTION_GAP).abs() < 0.01);
                        assert!((art[1].left() - art[0].right() - MAX_SPELL_GAP).abs() < 0.01);
                    }
                    let (_, timer, color) = text
                        .iter()
                        .find(|(t, rect, _)| t == "85" && rect.left() > end)
                        .expect("Missing right-hand seconds");
                    assert!(
                        (timer.center().x - (width - TP.x - STATUS_GAP - BADGE / 2.)).abs() < 1.
                    );
                    let tp = text
                        .iter()
                        .find(|(t, r, _)| t == glyph("minus") && r.center().x > width - TP.x)
                        .unwrap()
                        .1;
                    assert!(!text.iter().any(|(t, _, _)| t == glyph("sign-out")));
                    assert!((tp.center().x - (width - TP.x / 2.)).abs() < 1.);
                    assert!(tp.right() <= width);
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
    fn expired_peer_respawn_or_disconnect_clears_the_portrait_and_buyback() {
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
                proximity_trend: None,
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
            let washes: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Mesh(m)
                        if m.vertices.first().is_some_and(|v| v.color == DEAD_ROW_LEFT) =>
                    {
                        Some(m.calc_bounds())
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(washes.len(), usize::from(confirmed));
            if let Some(wash) = washes.first() {
                let timer = text_shapes(&output)
                    .into_iter()
                    .find(|(s, _, _)| s == seconds)
                    .unwrap()
                    .1;
                assert!(wash.contains(timer.center()));
            }
            assert_eq!(
                output.shapes.iter().any(
                    |s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == DEAD_PORTRAIT_WASH)
                ),
                confirmed
            );
            let text = text_shapes(&output);
            if disconnected {
                assert!(text.iter().any(|(s, _, _)| s == "—"));
                continue;
            }
            assert!(text.iter().any(|(s, _, _)| s == seconds));
            assert_eq!(
                output.shapes.iter().any(|s| matches!(&s.shape,
                    egui::Shape::Circle(c) if c.fill == GOLD)),
                confirmed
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
        remote["player"]["kills"] = json!(0);
        remote["player"]["assists"] = json!(15);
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
                proximity_trend: None,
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
                let output = render(
                    &ctx,
                    &snapshot,
                    &raw,
                    &mut icons,
                    &knowledge,
                    (252., compact),
                    None,
                );
                let stripes = output.shapes.iter().filter(|s| matches!(&s.shape,
                    egui::Shape::Rect(r) if r.fill == proximity_color(6000.) && r.rect.width() == 3.
                )).count();
                assert_eq!(stripes, usize::from(!stale));
                let text = text_shapes(&output);
                assert_eq!(text.iter().any(|(s, _, _)| s == "0/—/15"), !stale);
                let (_, local, _) = text
                    .iter()
                    .find(|(s, _, color)| s == glyph("check") && *color == MINT)
                    .expect("Ready local timer");
                if stale {
                    assert!(!text.iter().any(|(s, _, _)| s == "30"));
                    assert!(
                        text.iter()
                            .any(|(s, rect, _)| s == "—" && rect.top() > local.bottom())
                    );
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
