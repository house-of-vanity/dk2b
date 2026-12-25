use crate::i18n::{lang, tr};
use egui::{self, Color32, Ui, vec2};
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub struct Peer<'a> {
    pub state: &'a Value,
    pub team: &'a str,
    pub nickname: &'a str,
    pub clock: f64,
    pub stale: bool,
}
#[derive(Default)]
pub struct Combat {
    pub heroes: [Option<String>; 10],
    pub party_names: [Option<String>; 10],
    pub kills: Vec<HeroKill>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FinalPlayerStats {
    pub kills: Option<u64>,
    pub deaths: Option<u64>,
    pub assists: Option<u64>,
    pub gpm: Option<u64>,
    pub xpm: Option<u64>,
    /// Explicit cumulative gold only; never GPM * duration or net worth.
    pub total_gold: Option<u64>,
    pub gold_balance: Option<u64>,
    pub observed_clock: Option<f64>,
    pub observed_kills_min: Option<u64>,
    pub observed_deaths_min: Option<u64>,
}

impl FinalPlayerStats {
    /// Reported counter, or a stronger lower bound from the deduplicated log.
    /// The second result indicates that the value is an observed minimum.
    pub fn kda_metric(&self, index: usize) -> (Option<u64>, bool) {
        let (reported, minimum) = match index {
            0 => (self.kills, self.observed_kills_min),
            1 => (self.deaths, self.observed_deaths_min),
            2 => (self.assists, None),
            _ => return (None, false),
        };
        if let Some(n) = minimum.filter(|n| *n > 0 && reported.is_none_or(|r| *n > r)) {
            (Some(n), true)
        } else {
            (reported, false)
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HeroKill {
    pub clock: f64,
    pub killer: Option<u8>,
    pub victim: Option<u8>,
}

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
    crate::hero_identity::player_hero(v).map(str::to_owned)
}
fn locate(slots: &[Slot; 10], player: &Value, unit: &Value, team: &str) -> Option<usize> {
    let offset = match team {
        "radiant" => 0,
        "dire" => 5,
        _ => return None,
    };
    let name = hero(unit);
    if let Some(slot) = crate::player_slot(player, Some(team)).map(|n| n as usize) {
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
    members: &[Peer<'_>],
    combat: Option<&Combat>,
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
        .filter(|m| !m.stale && clock.is_none_or(|t| m.clock <= t))
    {
        let v = member.state;
        merge(
            &mut slots,
            &v["player"],
            &v["hero"],
            member.team,
            false,
            Some(member.nickname),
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
const KDA_COLUMN: f32 = 18.;
const RATE_COLUMN: f32 = 29.;
const METRICS_WIDTH: f32 = 3. * KDA_COLUMN + 2. * RATE_COLUMN;
type Range = Option<(u64, u64)>;
const RATE_LOW: Color32 = Color32::from_rgb(239, 128, 119);
const RATE_MID: Color32 = Color32::from_rgb(233, 190, 129);
const RATE_HIGH: Color32 = Color32::from_rgb(128, 218, 156);
fn rate_ranges(team: &[Slot]) -> [Range; 2] {
    std::array::from_fn(|metric| {
        let mut values = team.iter().filter_map(|s| s.economy[metric]);
        let first = values.next()?;
        Some(values.fold((first, first), |(low, high), n| (low.min(n), high.max(n))))
    })
}
fn rate_color(value: Option<u64>, range: Range) -> Color32 {
    let Some((n, (lo, hi))) = value.zip(range) else {
        return Color32::GRAY;
    };
    if lo == hi {
        return RATE_MID;
    }
    let f = ((n.saturating_sub(lo) as f64) / (hi - lo) as f64).clamp(0., 1.) as f32;
    let (a, b, t) = if f < 0.5 {
        (RATE_LOW, RATE_MID, f * 2.)
    } else {
        (RATE_MID, RATE_HIGH, (f - 0.5) * 2.)
    };
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}
fn compact_rate(n: u64) -> String {
    if n < 1000 {
        n.to_string()
    } else if n < 100_000 {
        let tenths = n.saturating_add(50) / 100;
        if tenths % 10 == 0 {
            format!("{}k", tenths / 10)
        } else {
            format!("{}.{}k", tenths / 10, tenths % 10)
        }
    } else if n < 1_000_000 {
        format!("{}k", n / 1000)
    } else {
        format!("{}M", n / 1_000_000)
    }
}
const SELF_ROW: Color32 = Color32::from_rgb(35, 57, 78);
const PARTY_ROW: Color32 = Color32::from_rgb(32, 54, 51);
fn kda_color(slot: &Slot, col: usize, unknown: Color32) -> Color32 {
    if slot.kda[col].is_none() && !approximate(slot, col) {
        return unknown;
    }
    match col {
        0 => Color32::from_rgb(157, 212, 169),
        1 => Color32::from_rgb(228, 143, 143),
        _ => Color32::from_gray(192),
    }
}
fn kda_x(r: egui::Rect, col: usize) -> f32 {
    r.right() - 2. * RATE_COLUMN - (2 - col) as f32 * KDA_COLUMN - KDA_COLUMN / 2.
}
fn rate_x(r: egui::Rect, col: usize) -> f32 {
    r.right() - (1 - col) as f32 * RATE_COLUMN - RATE_COLUMN / 2.
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ScoreOrder {
    column: Option<usize>,
    ascending: bool,
}
impl ScoreOrder {
    fn click(&mut self, column: usize) {
        if self.column == Some(column) {
            self.ascending = !self.ascending;
        } else {
            self.column = Some(column);
            self.ascending = false;
        }
    }
}
fn order_slots(slots: &[Slot; 10], side: usize, order: ScoreOrder) -> [usize; 5] {
    let mut indices = std::array::from_fn(|i| side * 5 + i);
    if let Some(col) = order.column.filter(|c| *c < 5) {
        let metric = |i: usize| {
            let s = &slots[i];
            if col < 3 {
                s.kda[col]
                    .map(|n| n.max(s.observed.get(col).copied().unwrap_or(0)))
                    .or_else(|| s.observed.get(col).copied().filter(|n| *n > 0))
            } else {
                s.economy[col - 3]
            }
        };
        indices.sort_by(|a, b| match (metric(*a), metric(*b)) {
            (Some(a), Some(b)) => {
                if order.ascending {
                    a.cmp(&b)
                } else {
                    b.cmp(&a)
                }
            }
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            _ => std::cmp::Ordering::Equal,
        });
    }
    indices
}

pub fn scoreboard(
    icons: &mut dyn crate::icons::Icons,
    catalog: &dyn crate::icons::Catalog,
    ui: &mut Ui,
    raw: &Value,
    members: &[Peer<'_>],
    combat: Option<&Combat>,
    clock: Option<f64>,
) {
    let mut slots = rows(raw, members, combat, clock);
    // Keep the scoreboard consistent with the rate charts, which omit the
    // unstable initial rate calculation at nearly zero game time.
    if clock.is_some_and(|t| t < 30.) {
        for slot in &mut slots {
            slot.economy[0] = None;
            slot.economy[1] = None;
        }
    }
    let mut table = |ui: &mut Ui, side: usize| {
        crate::theme::surface().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let team = if side == 0 { "Radiant" } else { "Dire" };
            let color = if side == 0 {
                Color32::from_rgb(127, 207, 149)
            } else {
                Color32::from_rgb(239, 128, 119)
            };
            let ranges = rate_ranges(&slots[side * 5..side * 5 + 5]);
            let (header, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 28.), egui::Sense::hover());
            let painter = ui.painter_at(header);
            let label = painter.layout_no_wrap(team.into(), egui::FontId::proportional(16.), color);
            let text_x = header.left() + 3.;
            let score_x = text_x + label.size().x + 5.;
            let title_clip = egui::Rect::from_min_max(
                header.min,
                egui::pos2(
                    (header.right() - METRICS_WIDTH - 3.).max(header.left()),
                    header.bottom(),
                ),
            );
            let title_painter = painter.with_clip_rect(title_clip);
            title_painter.galley(
                egui::pos2(text_x, header.center().y - label.size().y / 2.),
                label,
                color,
            );
            let key = if side == 0 {
                "radiant_score"
            } else {
                "dire_score"
            };
            let score = number(&raw["map"][key])
                .map(|n| n.to_string())
                .unwrap_or_else(|| "—".into());
            title_painter.text(
                egui::pos2(score_x, header.center().y),
                egui::Align2::LEFT_CENTER,
                score,
                egui::FontId::proportional(20.),
                color,
            );
            let sort_id = ui.id().with(("scoreboard-order", side));
            let mut order = ui
                .data(|d| d.get_temp::<ScoreOrder>(sort_id))
                .unwrap_or_default();
            for (col, (icon, name)) in [
                ("sword", "Kills"),
                ("skull", "Deaths"),
                ("users", "Assists"),
                ("coins", "GPM"),
                ("lightning", "XPM"),
            ]
            .into_iter()
            .enumerate()
            {
                let (x, width) = if col < 3 {
                    (kda_x(header, col), KDA_COLUMN)
                } else {
                    (rate_x(header, col - 3), RATE_COLUMN)
                };
                let center = egui::pos2(x, header.center().y);
                let hit = egui::Rect::from_center_size(center, vec2(width, header.height()));
                let r = ui
                    .interact(hit, sort_id.with(col), egui::Sense::click())
                    .on_hover_text(format!("{}: {}", tr(ui, "Sort by"), tr(ui, name)));
                if r.clicked() {
                    order.click(col);
                }
                let active = order.column == Some(col);
                let base = match col {
                    3 => RATE_MID,
                    4 => Color32::from_rgb(184, 152, 239),
                    _ => ui.visuals().weak_text_color(),
                };
                if r.hovered() || active {
                    painter.rect_filled(hit.shrink(1.), 3., Color32::from_rgb(62, 45, 36));
                }
                painter.text(
                    center - egui::vec2(0., if active { 2. } else { 0. }),
                    egui::Align2::CENTER_CENTER,
                    crate::phosphor::glyph(icon),
                    egui::FontId::proportional(13.),
                    if active { crate::theme::GOLD } else { base },
                );
                if active {
                    let y = header.bottom() - 4.;
                    let direction = if order.ascending { -1. } else { 1. };
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            egui::pos2(x - 3., y - direction * 2.),
                            egui::pos2(x + 3., y - direction * 2.),
                            egui::pos2(x, y + direction * 2.),
                        ],
                        crate::theme::GOLD,
                        egui::Stroke::NONE,
                    ));
                }
            }
            ui.data_mut(|d| d.insert_temp(sort_id, order));
            ui.separator();
            for i in order_slots(&slots, side, order) {
                let slot = &slots[i];
                let key = slot.hero.as_deref();
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 27.), egui::Sense::hover());
                let p = ui.painter_at(r);
                let participant = combat.and_then(|c| c.party_names[i].as_deref());
                if slot.local {
                    p.rect_filled(r, 3., SELF_ROW);
                } else if slot.peer.is_some() || participant.is_some() {
                    p.rect_filled(r, 3., PARTY_ROW);
                } else if response.hovered() {
                    p.rect_filled(r, 3., Color32::from_rgb(59, 43, 35));
                }
                let art = egui::Rect::from_min_size(r.left_top() + vec2(3., 2.), vec2(35., 23.));
                if let Some(texture) = key.and_then(|k| icons.get(ui.ctx(), "heroes", k)) {
                    crate::icons::paint_fitted(&p, art, &texture, Color32::WHITE);
                } else {
                    p.rect_filled(art, 2., Color32::from_rgb(50, 42, 38));
                    p.text(
                        art.center(),
                        egui::Align2::CENTER_CENTER,
                        (i % 5 + 1).to_string(),
                        egui::FontId::proportional(13.),
                        Color32::GRAY,
                    );
                }
                let name = key
                    .map(|h| crate::hud::hero_name(h, catalog, lang(ui)))
                    .unwrap_or_else(|| format!("{team} {}", i % 5 + 1));
                for col in 0..3 {
                    let number = metric(slot, col);
                    let center = egui::pos2(kda_x(r, col), r.center().y);
                    p.text(
                        center,
                        egui::Align2::CENTER_CENTER,
                        &number,
                        egui::FontId::monospace(12.),
                        kda_color(slot, col, ui.visuals().weak_text_color()),
                    );
                }
                for col in 0..2 {
                    let value = slot.economy[col];
                    let center = egui::pos2(rate_x(r, col), r.center().y);
                    let color = rate_color(value, ranges[col]);
                    p.text(
                        center,
                        egui::Align2::CENTER_CENTER,
                        value.map_or_else(|| "\u{00b7}".into(), compact_rate),
                        egui::FontId::proportional(11.),
                        color,
                    );
                }
                let nr = egui::Rect::from_min_max(
                    egui::pos2(art.right() + 5., r.top()),
                    egui::pos2(
                        (r.right() - METRICS_WIDTH - 4.).max(art.right() + 5.),
                        r.bottom(),
                    ),
                );
                p.with_clip_rect(nr).text(
                    nr.left_center(),
                    egui::Align2::LEFT_CENTER,
                    &name,
                    egui::FontId::proportional(13.),
                    if slot.local {
                        Color32::from_rgb(179, 216, 249)
                    } else {
                        ui.visuals().text_color()
                    },
                );
                #[cfg(debug_assertions)]
                ui.ctx()
                    .data_mut(|d| d.insert_temp(egui::Id::new(("scoreboard-slot", i)), r));
                response.on_hover_ui(|ui| {
                    if slot.local {
                        ui.strong(tr(ui, "You"));
                    }
                    if let Some(label) = participant {
                        ui.strong(label);
                    } else if let Some(name) = &slot.peer {
                        ui.strong(name);
                    }
                    ui.label(name);
                    stats_tooltip(
                        ui,
                        &FinalPlayerStats {
                            kills: slot.kda[0],
                            deaths: slot.kda[1],
                            assists: slot.kda[2],
                            gpm: slot.economy[0],
                            xpm: slot.economy[1],
                            gold_balance: slot.economy[2],
                            total_gold: slot.economy[3],
                            observed_kills_min: Some(slot.observed[0]),
                            observed_deaths_min: Some(slot.observed[1]),
                            ..Default::default()
                        },
                        false,
                    );
                });
            }
        });
    };
    if ui.available_width() >= 460. {
        ui.columns(2, |cols| {
            table(&mut cols[0], 0);
            table(&mut cols[1], 1);
        });
    } else {
        table(ui, 0);
        table(ui, 1);
    }
}

pub fn stats_tooltip(ui: &mut Ui, stats: &FinalPlayerStats, final_record: bool) {
    use egui::{Color32, RichText};
    let language = lang(ui);
    let kda = std::array::from_fn::<_, 3, _>(|i| stats.kda_metric(i));
    let economy = [
        (
            "coins",
            "Gold",
            stats.gold_balance,
            Color32::from_rgb(233, 190, 129),
        ),
        (
            "database",
            "Total gold",
            stats.total_gold,
            Color32::from_rgb(233, 190, 129),
        ),
        ("coins", "GPM", stats.gpm, Color32::from_rgb(130, 220, 170)),
        (
            "lightning",
            "XPM",
            stats.xpm,
            Color32::from_rgb(184, 152, 239),
        ),
    ];
    if kda.iter().all(|(value, _)| value.is_none())
        && economy.iter().all(|(_, _, v, _)| v.is_none())
    {
        ui.small(language.text("No data"));
        return;
    }
    let colors = [
        Color32::from_rgb(128, 218, 156),
        Color32::from_rgb(239, 128, 119),
        Color32::from_gray(180),
    ];
    let labels = ["Kills", "Deaths", "Assists"];
    let glyphs = ["sword", "skull", "users"];
    ui.horizontal(|ui| {
        for i in 0..3 {
            let (value, _) = kda[i];
            let color = colors[i];
            let text = value.map_or_else(|| "·".into(), |n| n.to_string());
            egui::Frame::new()
                .fill(color.gamma_multiply(0.13))
                .corner_radius(3)
                .inner_margin(egui::Margin::symmetric(5, 2))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(crate::phosphor::glyph(glyphs[i])).color(color));
                        ui.label(RichText::new(text).strong().color(if value.is_some() {
                            color
                        } else {
                            ui.visuals().weak_text_color()
                        }));
                    });
                })
                .response
                .on_hover_text(language.text(labels[i]));
        }
    });
    let minimum = (0..3)
        .filter(|i| kda[*i].1)
        .map(|i| crate::phosphor::glyph(glyphs[i]))
        .collect::<Vec<_>>();
    if !minimum.is_empty() {
        ui.small(format!(
            "{} {}",
            minimum.join(" "),
            language.text("Minimum")
        ));
    }
    ui.horizontal_wrapped(|ui| {
        for (icon, label, value, color) in economy {
            if let Some(value) = value {
                ui.label(
                    RichText::new(format!(
                        "{}  {} {}",
                        crate::phosphor::glyph(icon),
                        language.text(label),
                        value
                    ))
                    .size(11.)
                    .color(color),
                );
            }
        }
    });
    if final_record && let Some(clock) = stats.observed_clock.filter(|clock| clock.is_finite()) {
        ui.small(language.format("Time {0}", &[crate::clock_label(clock)]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn score_sort_keeps_unknown_last_and_original_slot_identity() {
        let mut slots: [Slot; 10] = std::array::from_fn(|_| Slot::default());
        slots[0].economy[0] = Some(300);
        slots[2].economy[0] = Some(100);
        slots[3].economy[0] = Some(300);
        slots[5].economy[0] = Some(900);
        let mut order = ScoreOrder::default();
        assert_eq!(order_slots(&slots, 0, order), [0, 1, 2, 3, 4]);
        order.click(3);
        assert_eq!(order_slots(&slots, 0, order), [0, 3, 2, 1, 4]);
        order.click(3);
        assert_eq!(order_slots(&slots, 0, order), [2, 0, 3, 1, 4]);
        assert_eq!(order_slots(&slots, 1, order), [5, 6, 7, 8, 9]);
    }
    #[test]
    fn rate_numbers_stay_compact() {
        assert_eq!(compact_rate(999), "999");
        assert_eq!(compact_rate(1000), "1k");
        assert_eq!(compact_rate(1120), "1.1k");
        assert_eq!(compact_rate(17559), "17.6k");
    }
    #[test]
    fn rates_compare_separately_within_each_team_and_ignore_unknowns() {
        let mut slots: [Slot; 10] = std::array::from_fn(|_| Slot::default());
        slots[0].economy = [Some(200), Some(800), None, None];
        slots[1].economy = [Some(400), Some(600), None, None];
        slots[2].economy = [Some(600), Some(400), None, None];
        slots[5].economy = [Some(900), Some(1000), None, None];
        slots[6].economy = [Some(1000), Some(1000), None, None];
        let r = rate_ranges(&slots[..5]);
        let d = rate_ranges(&slots[5..]);
        assert_eq!(r, [Some((200, 600)), Some((400, 800))]);
        assert_eq!(d, [Some((900, 1000)), Some((1000, 1000))]);
        assert_eq!(rate_color(slots[0].economy[0], r[0]), RATE_LOW);
        assert_eq!(rate_color(slots[0].economy[1], r[1]), RATE_HIGH);
        assert_eq!(rate_color(slots[1].economy[0], r[0]), RATE_MID);
        assert_eq!(rate_color(slots[5].economy[0], d[0]), RATE_LOW);
        assert_eq!(rate_color(slots[5].economy[1], d[1]), RATE_MID);
        assert_eq!(rate_color(None, r[0]), Color32::GRAY);
    }
    #[test]
    fn kda_does_not_invent_assists_or_future_counts() {
        let raw = json!({"player":{"team_name":"radiant","team_slot":0,"kills":7,"deaths":2,"assists":9},"hero":{"name":"npc_dota_hero_sniper"},"dk2b_draft":{"0":{"hero":"sniper"},"5":{"hero":"axe"}}});
        let combat = Combat {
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
