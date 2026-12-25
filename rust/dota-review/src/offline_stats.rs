//! Post-match analytics from normalized ten-player snapshots and server combat events.
//! Integration: `let mut c = OfflineStatsCollector::default(); c.observe_frame(clock, &raw);`
//! For each replay combat entry call `crate::offline_metrics::observe(&mut c, clock, entry)`.
//! At the end persist `c.finish()` alongside the replay index and supply it to MatchDetail.
use crate::hero_identity;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OfflineStats {
    pub first_clock: Option<f64>,
    pub last_clock: Option<f64>,
    pub players: [PlayerStats; 10],
    pub economy: Vec<EconomySample>,
    pub objectives: Vec<ObjectiveEvent>,
    pub evidence: Evidence,
    pub advanced: crate::advanced_stats::AdvancedStats,
    pub vision_actions: crate::vision_actions::VisionActions,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerStats {
    pub hero: Option<String>,
    pub kills: Option<u64>,
    pub deaths: Option<u64>,
    pub assists: Option<u64>,
    pub gold: Option<u64>,
    pub net_worth: Option<u64>,
    pub total_gold: Option<u64>,
    pub gpm: Option<u64>,
    pub total_xp: Option<u64>,
    pub xpm: Option<u64>,
    pub last_hits: Option<u64>,
    pub denies: Option<u64>,
    pub observer_wards: Option<u64>,
    pub sentry_wards: Option<u64>,
    pub wards_destroyed: Option<u64>,
    pub camps_stacked: Option<u64>,
    pub creeps_stacked: Option<u64>,
    pub rune_pickups: Option<u64>,
    pub tower_kills: Option<u64>,
    pub roshan_kills: Option<u64>,

    pub hero_damage: u64,
    pub hero_damage_taken: u64,
    pub physical: u64,
    pub magical: u64,
    pub pure: u64,
    pub other_damage: u64,
    pub building_damage: u64,
    pub hero_healing: u64,
    pub logged_stun_seconds: f64,
    pub stun_sources: BTreeMap<String, StunSource>,
    pub unnamed_stuns: u64,
    pub logged_slow_seconds: f64,
    pub silences: u64,
    pub roots: u64,
    pub ability_casts: BTreeMap<String, u64>,
    pub unnamed_ability_casts: u64,
    pub unnamed_item_uses: u64,
    pub unnamed_purchases: u64,
    pub item_uses: BTreeMap<String, u64>,
    pub purchases: BTreeMap<String, u64>,
    pub observed_distance: f64,
    pub observed_alive_seconds: f64,
    pub walking_seconds: f64,
    pub movement_samples: u64,
    pub discontinuities: u64,
    pub control_events: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StunSource {
    pub hits: u64,
    pub seconds: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Evidence {
    pub hero_damage: bool,
    pub hero_damage_taken: bool,
    pub building_damage: bool,
    pub hero_healing: bool,
    pub stuns: bool,
    pub slows: bool,
    pub silences: bool,
    pub roots: bool,
    pub ability_casts: bool,
    pub item_uses: bool,
    pub purchases: bool,
    pub objectives: bool,
    pub unassigned_events: u64,
    pub truncated_objectives: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EconomySample {
    pub clock: f64,
    pub net_worth: [Option<u64>; 10],
    pub total_xp: [Option<u64>; 10],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectiveEvent {
    pub clock: f64,
    pub kind: ObjectiveKind,
    pub actor: Option<u8>,
    /// Side of the actor, when the combat log exposes it.
    pub team: Option<u8>,
    pub target: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectiveKind {
    Building,
    Roshan,
    Aegis,
    FirstBlood,
    Rune,
    Buyback,
    CampStack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    HeroDamage,
    BuildingDamage,
    HeroHealing,
    Stun,
    Slow,
    Silence,
    Root,
    AbilityCast,
    ItemUse,
    Purchase,
    HeroDeath,
    UnitDeath,
    GoldGain,
    XpGain,
    Objective(ObjectiveKind),
}

#[derive(Clone, Copy, Debug)]
pub struct CombatEvent<'a> {
    pub kind: EventKind,
    pub source: Option<&'a str>,
    pub source_team: Option<u8>,
    pub target: Option<&'a str>,
    pub target_team: Option<u8>,
    pub name: Option<&'a str>,
    pub amount: Option<f64>,
    pub damage_type: Option<u32>,
}
impl<'a> CombatEvent<'a> {
    pub fn new(kind: EventKind) -> Self {
        Self {
            kind,
            source: None,
            source_team: None,
            target: None,
            target_team: None,
            name: None,
            amount: None,
            damage_type: None,
        }
    }
}

#[derive(Clone, Copy)]
struct Position {
    clock: f64,
    x: f64,
    y: f64,
    alive: bool,
}

#[derive(Default)]
pub struct OfflineStatsCollector {
    stats: OfflineStats,
    previous: [Option<Position>; 10],
    economy_bucket: Option<i64>,
    advanced: crate::advanced_stats::Collector,
}
fn unsigned(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}
fn finite(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
}
fn keyed(raw: &Value, slot: usize) -> (&Value, &Value) {
    let team = format!("team{}", slot / 5 + 2);
    let player = format!("player{}", slot % 5);
    (&raw["player"][&team][&player], &raw["hero"][&team][&player])
}
fn set<T>(field: &mut Option<T>, value: Option<T>) {
    if value.is_some() {
        *field = value;
    }
}
fn same_team(team: Option<u8>, slot: usize) -> bool {
    team.is_none_or(|t| t as usize == slot / 5 + 2)
}
fn find_slot(players: &[PlayerStats; 10], name: Option<&str>, team: Option<u8>) -> Option<usize> {
    let hero = hero_identity::hero(name?)?;
    let mut slots = players
        .iter()
        .enumerate()
        .filter(|(i, p)| p.hero.as_deref() == Some(hero) && same_team(team, *i));
    let (slot, _) = slots.next()?;
    slots.next().is_none().then_some(slot)
}
fn count(map: &mut BTreeMap<String, u64>, name: Option<&str>) -> bool {
    let Some(name) = name.filter(|s| !s.is_empty() && s.len() <= 150) else {
        return false;
    };
    // Bound uncommon mod/ability names in corrupted or custom replays.
    if map.len() >= 256 && !map.contains_key(name) {
        return false;
    }
    let value = map.entry(name.to_owned()).or_default();
    *value = value.saturating_add(1);
    true
}
fn add(field: &mut u64, amount: u64) {
    *field = field.saturating_add(amount)
}

impl OfflineStatsCollector {
    pub fn set_map_version(&mut self, version: Option<&Value>) {
        self.advanced.set_map_version(version);
    }
    pub fn observe_frame(&mut self, clock: f64, raw: &Value) {
        if !clock.is_finite()
            || !(-600. ..=21600.).contains(&clock)
            || self.stats.last_clock.is_some_and(|last| last >= clock)
        {
            return;
        }
        self.stats.first_clock.get_or_insert(clock);
        self.stats.last_clock = Some(clock);
        let mut sample = EconomySample {
            clock,
            ..Default::default()
        };
        for i in 0..10 {
            let (player, hero) = keyed(raw, i);
            let Some(name) = hero_identity::player_hero(hero) else {
                self.previous[i] = None;
                continue;
            };
            let p = &mut self.stats.players[i];
            if p.hero.as_deref().is_some_and(|old| old != name) {
                self.previous[i] = None;
                continue;
            }
            p.hero = Some(name.into());
            for (field, key) in [
                (&mut p.kills, "kills"),
                (&mut p.deaths, "deaths"),
                (&mut p.assists, "assists"),
                (&mut p.gold, "gold"),
                (&mut p.net_worth, "net_worth"),
                (&mut p.total_gold, "total_gold"),
                (&mut p.total_xp, "total_xp"),
                (&mut p.gpm, "gpm"),
                (&mut p.xpm, "xpm"),
                (&mut p.last_hits, "last_hits"),
                (&mut p.denies, "denies"),
                (&mut p.observer_wards, "observer_wards"),
                (&mut p.sentry_wards, "sentry_wards"),
                (&mut p.wards_destroyed, "wards_destroyed"),
                (&mut p.camps_stacked, "camps_stacked"),
                (&mut p.creeps_stacked, "creeps_stacked"),
                (&mut p.rune_pickups, "rune_pickups"),
                (&mut p.tower_kills, "tower_kills"),
                (&mut p.roshan_kills, "roshan_kills"),
            ] {
                set(field, unsigned(&player[key]));
            }
            sample.net_worth[i] = unsigned(&player["net_worth"]);
            sample.total_xp[i] = unsigned(&player["total_xp"]);
            let pos = finite(&hero["xpos"])
                .zip(finite(&hero["ypos"]))
                .zip(hero["alive"].as_bool())
                .map(|((x, y), alive)| Position { clock, x, y, alive });
            if let Some((old, new)) = self.previous[i].zip(pos) {
                let dt = new.clock - old.clock;
                if old.alive && new.alive && old.clock >= 0. && dt > 0. && dt <= 3. {
                    let distance = (new.x - old.x).hypot(new.y - old.y);
                    p.observed_alive_seconds += dt;
                    // Exclude jumps and ambiguous disconnected periods from walking distance.
                    if distance <= 1250. * dt {
                        p.observed_distance += distance;
                        p.movement_samples += 1;
                        if distance > 25. * dt {
                            p.walking_seconds += dt;
                        }
                    } else {
                        p.discontinuities += 1;
                    }
                }
            }
            self.previous[i] = pos;
        }
        self.advanced.frame(clock, raw, &self.stats.players);
        // Bounded 15 s snapshots, including the latest frame in each bucket.
        let bucket = (clock / 15.).floor() as i64;
        if self.economy_bucket == Some(bucket) {
            if let Some(last) = self.stats.economy.last_mut() {
                *last = sample;
            }
        } else {
            self.economy_bucket = Some(bucket);
            self.stats.economy.push(sample);
        }
    }
    pub fn observe_event(&mut self, clock: f64, event: CombatEvent<'_>) {
        if !clock.is_finite() || !(-600. ..=21600.).contains(&clock) {
            return;
        }
        let source = find_slot(&self.stats.players, event.source, event.source_team);
        let target = find_slot(&self.stats.players, event.target, event.target_team);
        self.advanced.event(clock, &event, source, target);
        let amount = event.amount.filter(|v| v.is_finite() && *v >= 0.);
        let amount_int = amount.filter(|v| *v <= u32::MAX as f64).map(|v| v as u64);
        let evidence = &mut self.stats.evidence;
        let players = &mut self.stats.players;
        let mut applied = false;
        match event.kind {
            EventKind::HeroDamage => {
                if let Some(v) = amount_int {
                    if let Some(s) = source {
                        if target.is_none_or(|t| t / 5 != s / 5)
                            && event.target_team.is_none_or(|t| t as usize != s / 5 + 2)
                        {
                            let p = &mut players[s];
                            evidence.hero_damage = true;
                            add(&mut p.hero_damage, v);
                            let mix = match event.damage_type {
                                Some(1) => &mut p.physical,
                                Some(2) => &mut p.magical,
                                Some(4) => &mut p.pure,
                                _ => &mut p.other_damage,
                            };
                            add(mix, v);
                            applied = true;
                        }
                    }
                    if let Some(t) = target {
                        if source.is_none_or(|s| s / 5 != t / 5)
                            && event.source_team.is_none_or(|s| s as usize != t / 5 + 2)
                        {
                            evidence.hero_damage_taken = true;
                            add(&mut players[t].hero_damage_taken, v);
                            applied = true;
                        }
                    }
                }
            }
            EventKind::BuildingDamage => {
                if let Some(v) = amount_int {
                    if let Some(s) = source {
                        evidence.building_damage = true;
                        add(&mut players[s].building_damage, v);
                        applied = true;
                    }
                }
            }
            EventKind::HeroHealing => {
                if let Some(v) = amount_int {
                    if let Some(s) = source {
                        evidence.hero_healing = true;
                        add(&mut players[s].hero_healing, v);
                        applied = true;
                    }
                }
            }
            EventKind::Stun | EventKind::Slow => {
                if let Some(v) = amount.filter(|v| *v > 0. && *v <= 600.) {
                    if let Some(s) = source.filter(|s| target.is_some_and(|t| t / 5 != s / 5)) {
                        if event.kind == EventKind::Stun {
                            evidence.stuns = true;
                        } else {
                            evidence.slows = true;
                        }
                        let p = &mut players[s];
                        if event.kind == EventKind::Stun {
                            p.logged_stun_seconds += v;
                            if let Some(name) = event.name.filter(|n| {
                                !n.is_empty()
                                    && n.len() <= 150
                                    && (p.stun_sources.len() < 256
                                        || p.stun_sources.contains_key(*n))
                            }) {
                                let source = p.stun_sources.entry(name.to_owned()).or_default();
                                add(&mut source.hits, 1);
                                source.seconds += v;
                            } else {
                                add(&mut p.unnamed_stuns, 1);
                            }
                        } else {
                            p.logged_slow_seconds += v
                        };
                        add(&mut p.control_events, 1);
                        applied = true;
                    }
                }
            }
            EventKind::Silence | EventKind::Root => {
                if let Some(s) = source.filter(|s| target.is_some_and(|t| t / 5 != s / 5)) {
                    if event.kind == EventKind::Silence {
                        evidence.silences = true;
                    } else {
                        evidence.roots = true;
                    }
                    let p = &mut players[s];
                    if event.kind == EventKind::Silence {
                        add(&mut p.silences, 1)
                    } else {
                        add(&mut p.roots, 1)
                    };
                    applied = true;
                }
            }
            EventKind::AbilityCast | EventKind::ItemUse | EventKind::Purchase => {
                // The event owner may be known even when its string table key is
                // missing. Record that fact, not a fictional named action or zero.
                let actor = if event.kind == EventKind::Purchase {
                    target.or(source)
                } else {
                    source
                };
                if let Some(i) = actor {
                    let p = &mut players[i];
                    let (map, unnamed, covered) = match event.kind {
                        EventKind::AbilityCast => (
                            &mut p.ability_casts,
                            &mut p.unnamed_ability_casts,
                            &mut evidence.ability_casts,
                        ),
                        EventKind::ItemUse => (
                            &mut p.item_uses,
                            &mut p.unnamed_item_uses,
                            &mut evidence.item_uses,
                        ),
                        _ => (
                            &mut p.purchases,
                            &mut p.unnamed_purchases,
                            &mut evidence.purchases,
                        ),
                    };
                    if !count(map, event.name) {
                        add(unnamed, 1);
                    }
                    *covered = true;
                    applied = true;
                }
            }
            EventKind::HeroDeath
            | EventKind::UnitDeath
            | EventKind::GoldGain
            | EventKind::XpGain => {
                applied = true;
            }
            EventKind::Objective(kind) => {
                evidence.objectives = true;
                if self.stats.objectives.len() < 1024 {
                    let team = source
                        .map(|i| (i / 5 + 2) as u8)
                        .or(event.source_team.filter(|t| *t == 2 || *t == 3));
                    self.stats.objectives.push(ObjectiveEvent {
                        clock,
                        kind,
                        actor: source.map(|v| v as u8),
                        team,
                        target: event
                            .target
                            .filter(|s| s.len() <= 150 && !s.is_empty())
                            .or(event.name.filter(|s| s.len() <= 150 && !s.is_empty()))
                            .map(str::to_owned),
                    });
                    applied = true;
                } else {
                    evidence.truncated_objectives = true;
                }
            }
        }
        if !applied {
            add(&mut evidence.unassigned_events, 1);
        }
    }
    pub fn finish(mut self) -> OfflineStats {
        self.stats
            .objectives
            .sort_by(|a, b| a.clock.total_cmp(&b.clock));
        for p in &mut self.stats.players {
            let known: Vec<&str> = p
                .ability_casts
                .keys()
                .chain(p.item_uses.keys())
                .map(String::as_str)
                .collect();
            let mut merged: BTreeMap<String, StunSource> = BTreeMap::new();
            for (raw, source) in std::mem::take(&mut p.stun_sources) {
                let modifier = raw.strip_prefix("modifier_").unwrap_or(&raw);
                let resolved = known
                    .iter()
                    .copied()
                    .filter(|name| {
                        modifier == *name
                            || modifier
                                .strip_prefix(*name)
                                .is_some_and(|suffix| suffix.starts_with('_'))
                    })
                    .max_by_key(|name| name.len())
                    .unwrap_or(&raw);
                let value = merged.entry(resolved.to_owned()).or_default();
                add(&mut value.hits, source.hits);
                value.seconds += source.seconds;
            }
            p.stun_sources = merged;
        }
        self.stats.advanced = self.advanced.finish();
        self.stats
    }
}
use crate::{i18n::tr, icons::Icons, theme};
use egui::{self, Align2, Color32, RichText, Stroke, Ui, pos2, vec2};

const RADIANT: Color32 = Color32::from_rgb(125, 215, 164);
const DIRE: Color32 = Color32::from_rgb(231, 115, 111);
const PHYSICAL: Color32 = Color32::from_rgb(234, 167, 111);
const MAGICAL: Color32 = Color32::from_rgb(119, 163, 232);
const PURE: Color32 = Color32::from_rgb(194, 145, 235);
const OTHER: Color32 = Color32::from_gray(130);
const COLORS: [Color32; 10] = [
    Color32::from_rgb(102, 211, 154),
    Color32::from_rgb(116, 187, 230),
    Color32::from_rgb(222, 198, 105),
    Color32::from_rgb(164, 139, 220),
    Color32::from_rgb(106, 202, 205),
    Color32::from_rgb(232, 108, 102),
    Color32::from_rgb(225, 165, 102),
    Color32::from_rgb(224, 124, 187),
    Color32::from_rgb(175, 152, 122),
    Color32::from_rgb(203, 188, 176),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    Overview,
    Combat,
    Control,
    Economy,
    Casts,
    Movement,
    Objectives,
    Chat,
    Laning,
    Teamfights,
    Vision,
}
impl Tab {
    const ALL: [Self; 10] = [
        Self::Overview,
        Self::Combat,
        Self::Control,
        Self::Economy,
        Self::Casts,
        Self::Movement,
        Self::Objectives,
        Self::Laning,
        Self::Teamfights,
        Self::Vision,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Combat => "Combat",
            Self::Control => "Control",
            Self::Economy => "Economy",
            Self::Casts => "Items & casts",
            Self::Movement => "Movement",
            Self::Objectives => "Objectives",
            Self::Chat => "Chat",
            Self::Laning => "Laning",
            Self::Teamfights => "Teamfights",
            Self::Vision => "Vision & actions",
        }
    }
}
impl OfflineStats {
    pub fn has_data(&self) -> bool {
        self.players.iter().any(|p| p.hero.is_some()) && self.last_clock.is_some()
    }
}
/// Use the same tab bar on both desktop and WASM. A tab belongs to one match.
pub fn tabs(ui: &mut Ui, id: impl std::hash::Hash) -> Tab {
    tabs_with_chat(ui, id, false)
}
pub fn tabs_with_chat(ui: &mut Ui, id: impl std::hash::Hash, chat_available: bool) -> Tab {
    let id = ui.id().with(("offline-analysis-tab", id));
    let mut tab = ui.data(|d| d.get_temp::<Tab>(id)).unwrap_or_default();
    if !chat_available && tab == Tab::Chat {
        tab = Tab::Overview;
    }
    ui.horizontal_wrapped(|ui| {
        for choice in Tab::ALL {
            ui.selectable_value(&mut tab, choice, tr(ui, choice.label()));
        }
        if chat_available {
            ui.selectable_value(&mut tab, Tab::Chat, tr(ui, "Chat"));
        }
    });
    ui.data_mut(|d| d.insert_temp(id, tab));
    tab
}
fn team_color(slot: usize) -> Color32 {
    if slot < 5 { RADIANT } else { DIRE }
}
fn number_text(value: u64) -> String {
    if value >= 1_000_000 {
        format!("{:.2}M", value as f64 / 1_000_000.)
    } else if value >= 10_000 {
        format!("{:.1}K", value as f64 / 1000.)
    } else {
        value.to_string()
    }
}
fn count_sum(map: &BTreeMap<String, u64>) -> u64 {
    map.values().fold(0u64, |sum, v| sum.saturating_add(*v))
}
fn human_name(name: &str) -> String {
    crate::hero_title(
        name.trim_start_matches("npc_dota_hero_")
            .trim_start_matches("item_")
            .trim_start_matches("npc_dota_"),
    )
}
fn hero_cell(ui: &mut Ui, slot: usize, p: &PlayerStats, icons: &mut dyn Icons) {
    let title = p
        .hero
        .as_deref()
        .map(human_name)
        .unwrap_or_else(|| format!("#{}", slot + 1));
    let team = tr(ui, if slot < 5 { "Radiant" } else { "Dire" }).to_owned();
    ui.horizontal(|ui| {
        let (r, response) = ui.allocate_exact_size(vec2(32., 20.), egui::Sense::hover());
        if let Some(key) = p.hero.as_deref() {
            if let Some(t) = icons.get(ui.ctx(), "heroes", key) {
                crate::icons::paint_fitted(ui.painter(), r, &t, Color32::WHITE);
            } else {
                ui.painter()
                    .rect_filled(r, 2., team_color(slot).gamma_multiply(0.35));
            }
        }
        let kda = p
            .kills
            .zip(p.deaths)
            .zip(p.assists)
            .map(|((k, d), a)| format!("\n{k}/{d}/{a}"))
            .unwrap_or_default();
        let tooltip = format!("{title} · {team}{kda}");
        response.on_hover_text(&tooltip);
        // A Grid child may advertise zero remaining width until its first
        // measurement. Reserve actual space rather than truncating to '...'.
        ui.add(
            egui::Label::new(RichText::new(&title).color(team_color(slot)).size(13.))
                .halign(egui::Align::Min)
                .truncate(),
        )
        .on_hover_text(tooltip);
    });
}
#[path = "advanced_ui.rs"]
mod advanced_ui;
fn stats_surface() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::SURFACE.gamma_multiply(0.55))
        .corner_radius(3.)
        .inner_margin(3.)
        .stroke(egui::Stroke::NONE)
}
/// A hard dashboard viewport: widgets may have their own bounded scroll area,
/// but this page never consumes wheel input or extends the parent layout.
pub(crate) fn bounded_page<T>(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    render: impl FnOnce(&mut Ui) -> T,
) -> (T, egui::Rect, egui::Vec2) {
    let area = ui.available_rect_before_wrap();
    let area = egui::Rect::from_min_size(area.min, area.size().max(vec2(1., 1.)));
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new("offline-page-height"), area.height()));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id)
            .max_rect(area)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    child.set_max_width(area.width());
    child.set_max_height(area.height());
    let output = render(&mut child);
    let measured = child.min_rect().size();
    ui.advance_cursor_after_rect(area);
    (output, area, measured)
}
fn page_height(ui: &Ui) -> f32 {
    ui.ctx()
        .data(|d| d.get_temp::<f32>(egui::Id::new("offline-page-height")))
        .unwrap_or_else(|| ui.available_height())
        .max(1.)
}
fn submode(ui: &mut Ui, id: &str, choices: &[&str]) -> usize {
    let key = ui.id().with(("submode", id));
    let mut mode = ui
        .data(|d| d.get_temp::<usize>(key))
        .unwrap_or(0)
        .min(choices.len() - 1);
    ui.horizontal_wrapped(|ui| {
        for (i, label) in choices.iter().enumerate() {
            let response = ui.selectable_value(&mut mode, i, tr(ui, label));
            #[cfg(test)]
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::new(("submode-test", id, i)), response.rect));
            #[cfg(not(test))]
            let _ = response;
        }
    });
    ui.data_mut(|d| d.insert_temp(key, mode));
    mode
}
fn section(ui: &mut Ui, title: &str, description: &str) {
    ui.horizontal(|ui| {
        ui.heading(tr(ui, title));
        ui.small(RichText::new("ⓘ").color(theme::PAPER.gamma_multiply(0.55)))
            .on_hover_text(tr(ui, description));
    });
}

#[derive(Clone, Debug, PartialEq)]
enum SortKey {
    Number(f64),
    Text(String),
    Missing,
}
fn sort_number(v: Option<f64>) -> SortKey {
    v.filter(|v| v.is_finite())
        .map(SortKey::Number)
        .unwrap_or(SortKey::Missing)
}
fn sort_text(v: Option<&str>) -> SortKey {
    v.filter(|v| !v.is_empty())
        .map(|v| SortKey::Text(v.to_lowercase()))
        .unwrap_or(SortKey::Missing)
}
fn hero_sort(s: &OfflineStats, row: usize) -> SortKey {
    sort_text(s.players[row].hero.as_deref())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TableSort {
    column: usize,
    descending: bool,
}
impl TableSort {
    const fn new(column: usize, descending: bool) -> Self {
        Self { column, descending }
    }
}
fn ordered_rows(
    rows: usize,
    sort: TableSort,
    key: &impl Fn(usize, usize) -> SortKey,
) -> Vec<usize> {
    use std::cmp::Ordering::*;
    let mut keys: Vec<_> = (0..rows).map(|row| (row, key(row, sort.column))).collect();
    keys.sort_by(|(ai, a), (bi, b)| {
        let cmp = match (a, b) {
            (SortKey::Missing, SortKey::Missing) => Equal,
            (SortKey::Missing, _) => return Greater,
            (_, SortKey::Missing) => return Less,
            (SortKey::Number(a), SortKey::Number(b)) => a.total_cmp(b),
            (SortKey::Text(a), SortKey::Text(b)) => a.cmp(b),
            (SortKey::Number(_), SortKey::Text(_)) => Less,
            (SortKey::Text(_), SortKey::Number(_)) => Greater,
        };
        (if sort.descending { cmp.reverse() } else { cmp }).then_with(|| ai.cmp(bi))
    });
    keys.into_iter().map(|(row, _)| row).collect()
}
/// The horizontal scroll lives on the table only, never on a full page.
/// Fixed cell widths and stable sortable headers use the available space.
fn metric_icon(label: &str) -> Option<&'static str> {
    Some(crate::phosphor::glyph(match label {
        "Kills" | "Hero damage" => "sword",
        "Deaths" => "skull",
        "Assists" => "users",
        "Damage taken" => "shield",
        "Hero healing" => "heart",
        "Building damage" | "Tower kills" => "castle-turret",
        "GPM" | "Gold" | "Net worth" | "Total gold" | "Purchases" => "coins",
        "XPM" | "Total XP" => "lightning",
        "Stun duration" | "Alive time" => "timer",
        "Slow duration" | "Moving share" => "wind",
        "Observer wards" | "Sentry wards" | "Wards destroyed" => "eye",
        "Distance (map units)" => "person-simple-run",
        "Ability casts" => "magic-wand",
        "Item uses" => "hand",
        _ => return None,
    }))
}
fn metric_title(ui: &Ui, label: &str) -> String {
    metric_icon(label).map_or_else(
        || tr(ui, label).to_owned(),
        |glyph| format!("{glyph}  {}", tr(ui, label)),
    )
}
fn half_panels(ui: &mut Ui, mut render: impl FnMut(&mut Ui, bool)) {
    if ui.available_width() >= 660. {
        ui.columns(2, |cols| {
            render(&mut cols[0], true);
            render(&mut cols[1], false);
        });
    } else {
        render(ui, true);
        render(ui, false);
    }
}

/// A timestamp remains clickable, but is deliberately not a framed button.
pub(crate) fn time_link(ui: &mut Ui, clock: f64) -> egui::Response {
    ui.add(
        egui::Label::new(
            RichText::new(crate::clock_label(clock))
                .monospace()
                .size(11.)
                .color(theme::GOLD),
        )
        .sense(egui::Sense::click()),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}
fn short_heading(label: &str) -> &str {
    match label {
        "Observer wards" => "Obs",
        "Sentry wards" => "Sentry",
        "Wards destroyed" => "Dewards",
        "Camps stacked" => "Camps",
        "Creeps stacked" => "Stacks",
        "Rune pickups" => "Runes",
        "Tower kills" => "Towers",
        "Roshan kills" => "Roshan",
        "Hero damage" => "Damage",
        "Damage taken" => "Taken",
        "Hero healing" => "Healing",
        "Building damage" => "Buildings",
        "Stun duration" => "Stun time",
        "Slow duration" => "Slow time",
        "Distance (map units)" => "Distance",
        "Position jumps" => "Jumps",
        "Moving share" => "Moving",
        "Ability casts" => "Casts",
        "Item uses" => "Uses",
        "Total gold" => "Gold",
        "Total XP" => "XP",
        "Last hits" => "LH",
        "Denies" => "DN",
        "Net change" => "Net Δ",
        "XP change" => "XP Δ",
        _ => label,
    }
}
fn outline_panel() -> egui::Frame {
    egui::Frame::new()
        .stroke(Stroke::new(0.7_f32, theme::EDGE.gamma_multiply(0.6)))
        .corner_radius(4.)
        .inner_margin(5.)
        .fill(Color32::TRANSPARENT)
}
fn data_table(
    ui: &mut Ui,
    id: &str,
    headers: &[&str],
    weights: &[f32],
    minimum: f32,
    rows: usize,
    default_sort: TableSort,
    key: impl Fn(usize, usize) -> SortKey,
    mut render: impl FnMut(&mut Ui, usize, usize),
) {
    let available = ui.available_width().max(1.);
    let width = available.max(minimum);
    let spacing = 6.;
    let inner = (width - spacing * (headers.len().saturating_sub(1) as f32)).max(1.);
    let total: f32 = weights.iter().sum();
    let widths: Vec<_> = weights.iter().map(|w| inner * w / total).collect();
    let state_id = ui.id().with(("sort-table", id));
    let mut sort = ui
        .data(|d| d.get_temp::<TableSort>(state_id))
        .filter(|s| s.column < headers.len())
        .unwrap_or(default_sort);
    let mut draw = |ui: &mut Ui| {
        ui.set_min_width(width);
        egui::Grid::new(id)
            .num_columns(headers.len())
            .spacing(vec2(spacing, 2.))
            .striped(true)
            .show(ui, |ui| {
                for (i, label) in headers.iter().enumerate() {
                    ui.allocate_ui_with_layout(
                        vec2(widths[i], 23.),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_width(widths[i]);
                            let active = sort.column == i;
                            let arrow = if active {
                                if sort.descending {
                                    " \u{25bc}"
                                } else {
                                    " \u{25b2}"
                                }
                            } else {
                                ""
                            };
                            let color = if active {
                                theme::GOLD
                            } else {
                                theme::PAPER.gamma_multiply(0.82)
                            };
                            let (rect, response) =
                                ui.allocate_exact_size(vec2(widths[i], 24.), egui::Sense::click());
                            let full = tr(ui, short_heading(label));
                            let painter = ui.painter().with_clip_rect(rect);
                            if response.hovered() {
                                painter.rect_filled(rect, 3., theme::INK);
                            }
                            let font = egui::FontId::proportional(11.);
                            let mut text = format!("{full}{arrow}");
                            if painter
                                .layout_no_wrap(text.clone(), font.clone(), color)
                                .size()
                                .x
                                > rect.width() - 4.
                            {
                                if let Some(icon) = metric_icon(label) {
                                    text = format!("{icon}{arrow}");
                                } else {
                                    let mut chars = full.chars().collect::<Vec<_>>();
                                    while chars.len() > 1
                                        && painter
                                            .layout_no_wrap(
                                                format!(
                                                    "{}…{arrow}",
                                                    chars.iter().collect::<String>()
                                                ),
                                                font.clone(),
                                                color,
                                            )
                                            .size()
                                            .x
                                            > rect.width() - 4.
                                    {
                                        chars.pop();
                                    }
                                    text = format!("{}…{arrow}", chars.iter().collect::<String>());
                                }
                            }
                            let galley = painter.layout_no_wrap(text, font, color);
                            painter.galley(
                                rect.left_center() + vec2(2., -galley.size().y * 0.5),
                                galley,
                                color,
                            );
                            #[cfg(test)]
                            ui.data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::new(("sort-header-test", id, i)),
                                    response.rect,
                                )
                            });
                            if response
                                .on_hover_text(format!(
                                    "{} · {}",
                                    tr(ui, label),
                                    tr(
                                        ui,
                                        if active && sort.descending {
                                            "Sort ascending"
                                        } else if active {
                                            "Sort descending"
                                        } else {
                                            "Sort by this column"
                                        },
                                    )
                                ))
                                .clicked()
                            {
                                sort = if active {
                                    TableSort::new(i, !sort.descending)
                                } else {
                                    TableSort::new(
                                        i,
                                        (0..rows)
                                            .find_map(|r| match key(r, i) {
                                                SortKey::Number(_) => Some(true),
                                                SortKey::Text(_) => Some(false),
                                                _ => None,
                                            })
                                            .unwrap_or(true),
                                    )
                                };
                            }
                        },
                    );
                }
                ui.end_row();
                for row in ordered_rows(rows, sort, &key) {
                    for (col, w) in widths.iter().enumerate() {
                        let cell = ui.allocate_ui_with_layout(
                            vec2(*w, 23.),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_width(*w);
                                render(ui, row, col);
                            },
                        );
                        #[cfg(test)]
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                egui::Id::new(("table-cell-test", id, row, col)),
                                cell.response.rect,
                            )
                        });
                        #[cfg(not(test))]
                        let _ = cell;
                    }
                    ui.end_row();
                }
            });
    };
    if available + 0.5 < minimum {
        egui::ScrollArea::horizontal()
            .id_salt((id, "table-scroll"))
            .auto_shrink([false, true])
            .show(ui, |ui| draw(ui));
    } else {
        draw(ui);
    }
    ui.data_mut(|d| d.insert_temp(state_id, sort));
}
#[derive(Clone, Copy)]
enum RankCue {
    Positive,
    Descriptive,
    None,
}
fn team_rank(values: &[Option<f64>; 10], slot: usize) -> Option<(usize, usize, bool, bool)> {
    let v = values[slot].filter(|v| v.is_finite())?;
    let team = &values[slot / 5 * 5..slot / 5 * 5 + 5];
    let n = team.iter().flatten().filter(|v| v.is_finite()).count();
    if n == 0 {
        return None;
    }
    let higher = team
        .iter()
        .flatten()
        .filter(|n| n.is_finite() && **n > v)
        .count();
    let lower = team
        .iter()
        .flatten()
        .filter(|n| n.is_finite() && **n < v)
        .count();
    Some((
        higher + 1,
        n,
        higher == 0 && lower > 0,
        lower == 0 && higher > 0,
    ))
}
fn ranked_label(
    ui: &mut Ui,
    slots: &[Option<f64>; 10],
    slot: usize,
    format: impl Fn(f64) -> String,
    cue: RankCue,
) {
    let Some(value) = slots[slot].filter(|v| v.is_finite()) else {
        ui.weak("–");
        return;
    };
    let rank = team_rank(slots, slot);
    let (color, arrow) = match (cue, rank) {
        (RankCue::Positive, Some((_, _, true, _))) => (RADIANT, " ↑"),
        (RankCue::Positive, Some((_, _, _, true))) => (DIRE, " ↓"),
        (RankCue::Descriptive, Some((_, _, true, _))) => (theme::GOLD, " ↑"),
        (RankCue::Descriptive, Some((_, _, _, true))) => (theme::PAPER.gamma_multiply(0.64), " ↓"),
        _ => (theme::PAPER, ""),
    };
    let formatted = format(value);
    let label = format!("{formatted}{arrow}");
    let exact = if formatted.ends_with('K') || formatted.ends_with('M') {
        format!("{value:.0}")
    } else {
        formatted
    };
    let tooltip = if let Some((rank, n, _, _)) = rank.filter(|_| !matches!(cue, RankCue::None)) {
        format!("{exact} · {} {rank}/{n}", tr(ui, "Team rank"))
    } else {
        exact
    };
    ui.label(RichText::new(label).monospace().size(13.).color(color))
        .on_hover_text(tooltip);
}
fn numbers(s: &OfflineStats, get: impl Fn(&PlayerStats) -> Option<u64>) -> [Option<f64>; 10] {
    std::array::from_fn(|i| get(&s.players[i]).map(|v| v as f64))
}
fn integer(v: f64) -> String {
    number_text(v.max(0.) as u64)
}
fn duration(v: f64) -> String {
    format!("{v:.1}s")
}
fn bar_compare(
    ui: &mut Ui,
    s: &OfflineStats,
    title: &str,
    values: [Option<f64>; 10],
    fmt: impl Fn(f64) -> String + Copy,
    icons: &mut dyn Icons,
) {
    outline_panel().show(ui, |ui| {
        ui.label(RichText::new(metric_title(ui, title)).size(13.).strong());
        let max = values.iter().flatten().copied().fold(0., f64::max).max(1.);
        let width = ui.available_width().max(1.);
        let gap = 6.;
        let col = (width - gap) * 0.5;
        let height = 20.;
        let (rect, _) = ui.allocate_exact_size(vec2(width, 5. * height), egui::Sense::hover());
        for team in 0..2 {
            let mut rows: Vec<_> = (team * 5..team * 5 + 5).collect();
            rows.sort_by(|a, b| {
                values[*b]
                    .unwrap_or(-1.)
                    .total_cmp(&values[*a].unwrap_or(-1.))
            });
            for (r, i) in rows.into_iter().enumerate() {
                let left = rect.left() + team as f32 * (col + gap);
                let top = rect.top() + r as f32 * height;
                let row = egui::Rect::from_min_size(pos2(left, top), vec2(col, height));
                let painter = ui.painter().with_clip_rect(row);
                let portrait = egui::Rect::from_min_size(row.min + vec2(1., 1.), vec2(27., 17.));
                let title = s.players[i]
                    .hero
                    .as_deref()
                    .map(human_name)
                    .unwrap_or_else(|| format!("#{}", i + 1));
                if let Some(tex) = s.players[i]
                    .hero
                    .as_deref()
                    .and_then(|h| icons.get(ui.ctx(), "heroes", h))
                {
                    crate::icons::paint_fitted(&painter, portrait, &tex, Color32::WHITE);
                } else {
                    painter.rect_filled(portrait, 2., team_color(i).gamma_multiply(0.5));
                }
                let val = values[i].map(fmt).unwrap_or_else(|| "–".into());
                let num = egui::FontId::monospace(11.);
                let val_width = painter
                    .layout_no_wrap(val.clone(), num.clone(), theme::PAPER)
                    .size()
                    .x
                    + 4.;
                let available = (row.width() - 32. - val_width).max(1.);
                let name_width = if col > 205. {
                    (available * 0.52).min(100.)
                } else {
                    0.
                };
                if name_width > 0. {
                    let text = egui::Rect::from_min_size(
                        row.min + vec2(31., 0.),
                        vec2(name_width, height),
                    );
                    let p = painter.with_clip_rect(text);
                    p.text(
                        text.left_center(),
                        Align2::LEFT_CENTER,
                        &title,
                        egui::FontId::proportional(10.5),
                        team_color(i),
                    );
                }
                let bar = egui::Rect::from_min_max(
                    pos2(left + 31. + name_width, top + 7.),
                    pos2(
                        (row.right() - val_width - 3.).max(left + 32. + name_width),
                        top + 13.,
                    ),
                );
                painter.rect_filled(bar, 2., theme::EDGE.gamma_multiply(0.25));
                if let Some(v) = values[i] {
                    painter.rect_filled(
                        egui::Rect::from_min_size(
                            bar.min,
                            vec2(bar.width() * (v / max) as f32, bar.height()),
                        ),
                        2.,
                        team_color(i),
                    );
                }
                painter.text(
                    row.right_center() - vec2(1., 0.),
                    Align2::RIGHT_CENTER,
                    &val,
                    num,
                    theme::PAPER,
                );
                ui.interact(row, ui.id().with((title.as_str(), i)), egui::Sense::hover())
                    .on_hover_text(format!("{title}: {val}"));
                #[cfg(test)]
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new(("comparison-row", title.as_str(), i)), row)
                });
            }
        }
    });
}
fn damage_mix(ui: &mut Ui, p: &PlayerStats, max: u64, evidence: bool) {
    if !evidence {
        ui.weak("—");
        return;
    }
    let (r, response) = ui.allocate_exact_size(
        vec2(ui.available_width().max(80.), 13.),
        egui::Sense::hover(),
    );
    ui.painter().rect_filled(r, 2., theme::INK);
    let mut start = r.left();
    for (value, color) in [
        (p.physical, PHYSICAL),
        (p.magical, MAGICAL),
        (p.pure, PURE),
        (p.other_damage, OTHER),
    ] {
        let end = (start + r.width() * (value as f32 / max.max(1) as f32)).min(r.right());
        if end > start {
            ui.painter().rect_filled(
                egui::Rect::from_min_max(pos2(start, r.top()), pos2(end, r.bottom())),
                0.,
                color,
            );
        }
        start = end;
    }
    let lang = crate::i18n::lang(ui);
    response.on_hover_text(format!(
        "{}: {}\n{}: {}\n{}: {}\n{}: {}",
        lang.text("Physical"),
        number_text(p.physical),
        lang.text("Magical"),
        number_text(p.magical),
        lang.text("Pure"),
        number_text(p.pure),
        lang.text("Other damage"),
        p.other_damage
    ));
}
fn unknown_note(ui: &mut Ui) {
    ui.weak(tr(ui, "— = unavailable in replay"));
}
fn sum_side(values: &[Option<f64>; 10], side: usize) -> Option<f64> {
    values[side * 5..side * 5 + 5]
        .iter()
        .try_fold(0., |sum, v| Some(sum + (*v)?))
}
fn team_compare(ui: &mut Ui, title: &str, metrics: &[(&str, [Option<f64>; 10], bool)]) {
    outline_panel().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(tr(ui, title)).strong());
        ui.horizontal(|ui| {
            ui.colored_label(RADIANT, tr(ui, "Radiant"));
            ui.colored_label(DIRE, tr(ui, "Dire"));
        });
        for (label, values, is_duration) in metrics {
            let pair = [sum_side(values, 0), sum_side(values, 1)];
            ui.horizontal(|ui| {
                let namesize = (ui.available_width() * 0.22).clamp(110., 190.);
                ui.add_sized(
                    vec2(namesize, 17.),
                    egui::Label::new(metric_title(ui, label))
                        .halign(egui::Align::Min)
                        .truncate(),
                )
                .on_hover_text(tr(ui, label));
                let (r, response) = ui.allocate_exact_size(
                    vec2(ui.available_width().max(1.), 15.),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(r, 3., theme::INK);
                let total = pair.iter().flatten().copied().fold(0., f64::max).max(1.);
                let center = r.center();
                let half = r.width() * 0.5;
                for (i, color) in [(0, RADIANT), (1, DIRE)] {
                    if let Some(v) = pair[i] {
                        let w = half * (v / total) as f32;
                        let x = if i == 0 { center.x - w } else { center.x };
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height())),
                            2.,
                            color.gamma_multiply(0.65),
                        );
                    }
                    let label = pair[i]
                        .map(|v| {
                            if *is_duration {
                                duration(v)
                            } else {
                                integer(v)
                            }
                        })
                        .unwrap_or_else(|| "–".into());
                    ui.painter().text(
                        pos2(
                            if i == 0 {
                                r.left() + 4.
                            } else {
                                r.right() - 4.
                            },
                            center.y,
                        ),
                        if i == 0 {
                            Align2::LEFT_CENTER
                        } else {
                            Align2::RIGHT_CENTER
                        },
                        label,
                        egui::FontId::monospace(11.),
                        Color32::WHITE,
                    );
                }
                ui.painter().line_segment(
                    [pos2(center.x, r.top()), pos2(center.x, r.bottom())],
                    Stroke::new(1.0_f32, theme::EDGE),
                );
                response.on_hover_text(format!(
                    "{}: {}\n{}: {}",
                    tr(ui, "Radiant"),
                    pair[0]
                        .map(|v| if *is_duration {
                            duration(v)
                        } else {
                            integer(v)
                        })
                        .unwrap_or_else(|| "–".into()),
                    tr(ui, "Dire"),
                    pair[1]
                        .map(|v| if *is_duration {
                            duration(v)
                        } else {
                            integer(v)
                        })
                        .unwrap_or_else(|| "–".into())
                ));
            });
        }
    });
}
fn team_damage_mix(ui: &mut Ui, s: &OfflineStats) {
    if !s.evidence.hero_damage {
        return;
    }
    outline_panel().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.label(RichText::new(tr(ui, "Team damage composition")).strong());
        for side in 0..2 {
            let team = &s.players[side * 5..side * 5 + 5];
            let sums = [
                team.iter().map(|p| p.physical).fold(0, u64::saturating_add),
                team.iter().map(|p| p.magical).fold(0, u64::saturating_add),
                team.iter().map(|p| p.pure).fold(0, u64::saturating_add),
                team.iter()
                    .map(|p| p.other_damage)
                    .fold(0, u64::saturating_add),
            ];
            let total = sums.iter().copied().fold(0, u64::saturating_add);
            ui.horizontal(|ui| {
                ui.add_sized(
                    vec2(70., 19.),
                    egui::Label::new(
                        RichText::new(tr(ui, if side == 0 { "Radiant" } else { "Dire" }))
                            .color(team_color(side * 5)),
                    ),
                );
                let (r, response) = ui.allocate_exact_size(
                    vec2(ui.available_width().max(1.), 18.),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(r, 3., theme::INK);
                let mut x = r.left();
                for (i, color) in [PHYSICAL, MAGICAL, PURE, OTHER].into_iter().enumerate() {
                    let w = r.width() * (sums[i] as f64 / total.max(1) as f64) as f32;
                    if w > 0. {
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height())),
                            1.,
                            color,
                        );
                        if w > 42. {
                            ui.painter().text(
                                pos2(x + w / 2., r.center().y),
                                Align2::CENTER_CENTER,
                                format!("{:.0}%", 100. * sums[i] as f64 / total.max(1) as f64),
                                egui::FontId::monospace(11.),
                                theme::CANVAS,
                            );
                        }
                        x += w;
                    }
                }
                response.on_hover_text(format!(
                    "{}: {}\n{}: {}\n{}: {}\n{}: {}",
                    tr(ui, "Physical"),
                    number_text(sums[0]),
                    tr(ui, "Magical"),
                    number_text(sums[1]),
                    tr(ui, "Pure"),
                    number_text(sums[2]),
                    tr(ui, "Other damage"),
                    number_text(sums[3])
                ));
            });
        }
    });
}
fn combat(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) {
    section(
        ui,
        "Combat",
        "Attributed replay combat events (real heroes, no illusion damage attribution).",
    );
    let mode = submode(
        ui,
        "combat",
        &[
            "Summary",
            "Comparison",
            "Matchups",
            "Damage sources",
            "Deaths",
        ],
    );
    if mode == 2 {
        advanced_ui::matchups(ui, s, icons);
        return;
    }
    if mode == 3 {
        advanced_ui::damage_sources(ui, s, icons);
        return;
    }
    if mode == 4 {
        advanced_ui::deaths(ui, s, icons);
        return;
    }
    let e = &s.evidence;
    let kills = numbers(s, |p| p.kills);
    let deaths = numbers(s, |p| p.deaths);
    let assists = numbers(s, |p| p.assists);
    let dealt = numbers(s, |p| e.hero_damage.then_some(p.hero_damage));
    let received = numbers(s, |p| {
        (e.hero_damage_taken || p.hero_damage_taken > 0).then_some(p.hero_damage_taken)
    });
    let healing = if !s.advanced.progress.is_empty() && e.hero_healing {
        std::array::from_fn(|i| Some(s.advanced.allied_healing[i] as f64))
    } else {
        numbers(s, |p| e.hero_healing.then_some(p.hero_healing))
    };
    let building = numbers(s, |p| e.building_damage.then_some(p.building_damage));
    let max = s.players.iter().map(|p| p.hero_damage).max().unwrap_or(1);
    if mode == 0 {
        stats_surface().inner_margin(7.).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (name, c) in [
                    ("Physical", PHYSICAL),
                    ("Magical", MAGICAL),
                    ("Pure", PURE),
                    ("Other damage", OTHER),
                ] {
                    ui.colored_label(c, format!("● {}", tr(ui, name)));
                }
            });
            data_table(
                ui,
                "offline_combat_grid",
                &[
                    "Hero",
                    "Kills",
                    "Deaths",
                    "Assists",
                    "Hero damage",
                    "Damage taken",
                    "Hero healing",
                    "Building damage",
                    "Damage mix",
                ],
                &[1.9, 0.65, 0.7, 0.7, 1., 1., 1., 1., 1.2],
                760.,
                10,
                TableSort::new(4, true),
                |i, col| {
                    if col == 0 {
                        hero_sort(s, i)
                    } else {
                        sort_number(
                            [
                                kills, deaths, assists, dealt, received, healing, building, dealt,
                            ][col - 1][i],
                        )
                    }
                },
                |ui, i, col| match col {
                    0 => hero_cell(ui, i, &s.players[i], icons),
                    1 => ranked_label(ui, &kills, i, integer, RankCue::Positive),
                    2 => ranked_label(ui, &deaths, i, integer, RankCue::None),
                    3 => ranked_label(ui, &assists, i, integer, RankCue::Positive),
                    4 => ranked_label(ui, &dealt, i, integer, RankCue::Positive),
                    5 => ranked_label(ui, &received, i, integer, RankCue::None),
                    6 => ranked_label(ui, &healing, i, integer, RankCue::Positive),
                    7 => ranked_label(ui, &building, i, integer, RankCue::Positive),
                    _ => damage_mix(ui, &s.players[i], max, e.hero_damage),
                },
            );
        });
        unknown_note(ui);
        return;
    }
    half_panels(ui, |ui, left| {
        if left {
            team_compare(
                ui,
                "Team combat totals",
                &[
                    ("Hero damage", dealt, false),
                    ("Damage taken", received, false),
                    ("Hero healing", healing, false),
                    ("Building damage", building, false),
                ],
            );
        } else {
            team_damage_mix(ui, s);
        }
    });
    half_panels(ui, |ui, left| {
        if left {
            bar_compare(ui, s, "Hero damage", dealt, integer, icons);
        } else {
            bar_compare(ui, s, "Hero healing", healing, integer, icons);
        }
    });
    unknown_note(ui);
}
fn stun_tiles(ui: &mut Ui, p: &PlayerStats, icons: &mut dyn Icons) {
    let mut entries: Vec<_> = p.stun_sources.iter().collect();
    entries.sort_by(|(ka, a), (kb, b)| b.hits.cmp(&a.hits).then_with(|| ka.cmp(kb)));
    let max = ((ui.available_width() - 34.) / 72.).floor().max(1.) as usize;
    if entries.is_empty() && p.unnamed_stuns == 0 {
        ui.weak("–");
        return;
    }
    let detail = |name: &str, source: &StunSource| {
        let casts = p.ability_casts.get(name).or_else(|| p.item_uses.get(name));
        format!(
            "{}\n{} stuns · {:.1}s{}",
            human_name(name),
            source.hits,
            source.seconds,
            casts
                .map(|n| format!("\n{n} total uses"))
                .unwrap_or_default()
        )
    };
    for (name, source) in entries.iter().take(max) {
        let (r, response) = ui.allocate_exact_size(vec2(66., 23.), egui::Sense::hover());
        ui.painter().rect_filled(r, 3., theme::INK);
        let art = egui::Rect::from_min_size(r.min + vec2(1., 1.), vec2(21., 21.));
        let (kind, key) = if let Some(key) = name.strip_prefix("item_") {
            ("items", key)
        } else {
            ("abilities", name.as_str())
        };
        if let Some(texture) = icons.get(ui.ctx(), kind, key) {
            crate::icons::paint_fitted(ui.painter(), art, &texture, Color32::WHITE);
        } else {
            ui.painter().text(
                art.center(),
                Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(13.),
                theme::PAPER,
            );
        }
        ui.painter().text(
            r.right_center() - vec2(3., 0.),
            Align2::RIGHT_CENTER,
            p.ability_casts
                .get(*name)
                .or_else(|| p.item_uses.get(*name))
                .map(|uses| format!("{}/{}", source.hits, uses))
                .unwrap_or_else(|| source.hits.to_string()),
            egui::FontId::monospace(11.),
            theme::PAPER,
        );
        response.on_hover_text(detail(name, source));
    }
    if entries.len() > max || p.unnamed_stuns > 0 {
        let mut text = entries
            .iter()
            .skip(max)
            .map(|(name, source)| detail(name, source))
            .collect::<Vec<_>>();
        if p.unnamed_stuns > 0 {
            text.push(format!("{} unnamed stuns", p.unnamed_stuns));
        }
        ui.small(format!(
            "+{}",
            entries.len().saturating_sub(max) + usize::from(p.unnamed_stuns > 0)
        ))
        .on_hover_text(text.join("\n"));
    }
}
fn control(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) {
    section(
        ui,
        "Control",
        "Logged disable durations; overlapping effects are not deduplicated.",
    );
    let mode = submode(ui, "control", &["Summary", "Comparison"]);
    let stun =
        std::array::from_fn(|i| s.evidence.stuns.then_some(s.players[i].logged_stun_seconds));
    let slow =
        std::array::from_fn(|i| s.evidence.slows.then_some(s.players[i].logged_slow_seconds));
    let silences = numbers(s, |p| s.evidence.silences.then_some(p.silences));
    let roots = numbers(s, |p| s.evidence.roots.then_some(p.roots));
    if mode == 0 {
        stats_surface().inner_margin(7.).show(ui, |ui| {
            data_table(
                ui,
                "offline_control_grid",
                &[
                    "Hero",
                    "Stun duration",
                    "Slow duration",
                    "Silences",
                    "Roots",
                    "Stun sources",
                ],
                &[1.7, 1., 1., 0.8, 0.8, 3.2],
                780.,
                10,
                TableSort::new(1, true),
                |i, col| match col {
                    0 => hero_sort(s, i),
                    5 => sort_number(
                        s.evidence.stuns.then_some(
                            (s.players[i]
                                .stun_sources
                                .values()
                                .map(|v| v.hits)
                                .sum::<u64>()
                                + s.players[i].unnamed_stuns) as f64,
                        ),
                    ),
                    _ => sort_number([stun, slow, silences, roots][col - 1][i]),
                },
                |ui, i, col| match col {
                    0 => hero_cell(ui, i, &s.players[i], icons),
                    1 => ranked_label(ui, &stun, i, duration, RankCue::Positive),
                    2 => ranked_label(ui, &slow, i, duration, RankCue::Positive),
                    3 => ranked_label(ui, &silences, i, integer, RankCue::Positive),
                    4 => ranked_label(ui, &roots, i, integer, RankCue::Positive),
                    _ => stun_tiles(ui, &s.players[i], icons),
                },
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.weak(tr(ui, "Team control totals"));
            for (label, values, is_duration) in [
                ("Stun duration", stun, true),
                ("Slow duration", slow, true),
                ("Silences", silences, false),
                ("Roots", roots, false),
            ] {
                ui.separator();
                ui.label(metric_title(ui, label));
                for (side, color) in [(0, RADIANT), (1, DIRE)] {
                    let value = sum_side(&values, side)
                        .map(|v| if is_duration { duration(v) } else { integer(v) })
                        .unwrap_or_else(|| "–".into());
                    ui.colored_label(color, value)
                        .on_hover_text(tr(ui, if side == 0 { "Radiant" } else { "Dire" }));
                }
            }
        });
        unknown_note(ui);
        return;
    }
    half_panels(ui, |ui, left| {
        if left {
            bar_compare(ui, s, "Stun duration", stun, duration, icons);
        } else {
            bar_compare(ui, s, "Slow duration", slow, duration, icons);
        }
    });
    unknown_note(ui);
}
fn team_total(values: &[Option<u64>; 10], team: usize) -> Option<f64> {
    values[team * 5..team * 5 + 5]
        .iter()
        .try_fold(0., |sum, n| Some(sum + (*n)? as f64))
}
fn economy_series(time: &EconomySample, is_xp: bool, team: usize) -> Option<f64> {
    team_total(
        if is_xp {
            &time.total_xp
        } else {
            &time.net_worth
        },
        team,
    )
}
fn chart(ui: &mut Ui, s: &OfflineStats, title: &str, is_xp: bool, team_chart: bool) -> Option<f64> {
    ui.label(RichText::new(tr(ui, title)).strong());
    let values = |point: &EconomySample, i: usize| {
        if team_chart {
            economy_series(point, is_xp, i)
        } else {
            if is_xp {
                point.total_xp[i]
            } else {
                point.net_worth[i]
            }
            .map(|v| v as f64)
        }
    };
    let n = if team_chart { 2 } else { 10 };
    let count = s
        .economy
        .iter()
        .flat_map(|p| (0..n).filter_map(|i| values(p, i)))
        .count();
    if count == 0 {
        ui.weak(tr(ui, "No such observations in replay"));
        return None;
    }
    let max = s
        .economy
        .iter()
        .flat_map(|p| (0..n).filter_map(|i| values(p, i)))
        .fold(1., f64::max);
    let low = s.economy.first()?.clock;
    let high = s.economy.last()?.clock;
    if high <= low {
        return None;
    }
    let (outer, response) = ui.allocate_exact_size(
        vec2(
            ui.available_width().max(250.),
            (ui.available_height() - 18.)
                .min(page_height(ui) - 125.)
                .clamp(42., 380.),
        ),
        egui::Sense::click(),
    );
    let painter = ui.painter_at(outer);
    painter.rect_filled(outer, 4., theme::INK);
    let plot = egui::Rect::from_min_max(outer.min + vec2(36., 9.), outer.max - vec2(20., 25.));
    for k in 0..=4 {
        let t = k as f32 / 4.;
        let y = plot.bottom() - plot.height() * t;
        painter.line_segment(
            [pos2(plot.left(), y), pos2(plot.right(), y)],
            Stroke::new(0.7_f32, theme::EDGE),
        );
        painter.text(
            pos2(plot.left() - 4., y),
            Align2::RIGHT_CENTER,
            number_text((max * t as f64) as u64),
            egui::FontId::proportional(10.),
            theme::PAPER.gamma_multiply(0.65),
        );
        let x = plot.left() + plot.width() * t;
        painter.text(
            pos2(x, plot.bottom() + 6.),
            Align2::CENTER_TOP,
            crate::clock_label(low + (high - low) * t as f64),
            egui::FontId::proportional(10.),
            theme::PAPER.gamma_multiply(0.65),
        );
    }
    let x_of = |t: f64| plot.left() + plot.width() * ((t - low) / (high - low)) as f32;
    for i in 0..n {
        let color = if team_chart {
            team_color(i * 5)
        } else {
            COLORS[i]
        };
        let mut points = Vec::with_capacity(s.economy.len());
        let stroke = Stroke::new(if team_chart { 2.0_f32 } else { 1.4_f32 }, color);
        for point in &s.economy {
            if let Some(v) = values(point, i) {
                points.push(pos2(
                    x_of(point.clock),
                    plot.bottom() - plot.height() * (v / max) as f32,
                ));
            } else if points.len() > 1 {
                painter.add(egui::Shape::line(std::mem::take(&mut points), stroke));
            } else {
                points.clear();
            }
        }
        if points.len() > 1 {
            painter.add(egui::Shape::line(points, stroke));
        }
    }
    let pointer = response.hover_pos().filter(|p| plot.contains(*p));
    if let Some(pointer) = pointer {
        let t = low + (high - low) * (pointer.x - plot.left()) as f64 / plot.width() as f64;
        let next = s.economy.partition_point(|p| p.clock < t);
        let point = match (
            next.checked_sub(1).and_then(|i| s.economy.get(i)),
            s.economy.get(next),
        ) {
            (Some(a), Some(b)) => {
                if (a.clock - t).abs() <= (b.clock - t).abs() {
                    a
                } else {
                    b
                }
            }
            (Some(p), None) | (None, Some(p)) => p,
            _ => return None,
        };
        let x = x_of(point.clock);
        painter.line_segment(
            [pos2(x, plot.top()), pos2(x, plot.bottom())],
            Stroke::new(1.0_f32, theme::GOLD),
        );
        let lang = crate::i18n::lang(ui);
        let mut text = crate::clock_label(point.clock);
        for i in 0..n {
            if let Some(v) = values(point, i) {
                let label = if team_chart {
                    lang.text(if i == 0 { "Radiant" } else { "Dire" }).into()
                } else {
                    s.players[i]
                        .hero
                        .as_deref()
                        .map(human_name)
                        .unwrap_or_else(|| format!("#{}", i + 1))
                };
                text.push_str(&format!("\n{label}: {}", number_text(v as u64)));
            }
        }
        let clicked = response.clicked();
        let tooltip = painter.layout_no_wrap(text, egui::FontId::proportional(11.), theme::PAPER);
        let size = tooltip.size() + vec2(14., 10.);
        let mut at = pointer + vec2(13., 10.);
        if at.x + size.x > outer.right() {
            at.x = pointer.x - size.x - 13.;
        }
        if at.y + size.y > outer.bottom() {
            at.y = pointer.y - size.y - 10.;
        }
        at.x =
            at.x.clamp(outer.left(), (outer.right() - size.x).max(outer.left()));
        at.y =
            at.y.clamp(outer.top(), (outer.bottom() - size.y).max(outer.top()));
        let r = egui::Rect::from_min_size(at, size);
        painter.rect_filled(r, 5., Color32::from_rgb(35, 29, 27));
        painter.rect_stroke(
            r,
            5.,
            Stroke::new(1_f32, theme::EDGE),
            egui::StrokeKind::Inside,
        );
        painter.galley(at + vec2(7., 5.), tooltip, theme::PAPER);
        if clicked {
            return Some(point.clock);
        }
    }
    None
}
fn economy(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) -> Option<f64> {
    section(
        ui,
        "Economy",
        "Net worth and cumulative experience from the ten-player replay snapshots.",
    );
    let mode = submode(ui, "economy", &["Graphs", "Totals", "Farm", "Sources"]);
    if mode == 2 {
        advanced_ui::farm(ui, s, icons);
        return None;
    }
    if mode == 3 {
        advanced_ui::income(ui, s, icons);
        return None;
    }
    let mut seek = None;
    stats_surface().inner_margin(7.).show(ui, |ui| {
        if mode == 0 {
            let graph = submode(ui, "economy-chart", &["Players", "Teams", "Progress"]);
            ui.horizontal_wrapped(|ui| {
                for (i, p) in s.players.iter().enumerate() {
                    if let Some(h) = &p.hero {
                        let (r, response) =
                            ui.allocate_exact_size(vec2(24., 17.), egui::Sense::hover());
                        if let Some(t) = icons.get(ui.ctx(), "heroes", h) {
                            crate::icons::paint_fitted(ui.painter(), r, &t, Color32::WHITE);
                        }
                        ui.painter().rect_stroke(
                            r,
                            2.,
                            Stroke::new(1.3_f32, COLORS[i]),
                            egui::StrokeKind::Inside,
                        );
                        response.on_hover_text(human_name(h));
                    }
                }
            });
            if graph == 2 {
                seek = advanced_ui::advancement(ui, s);
                return;
            }
            half_panels(ui, |ui, left| {
                seek = chart(
                    ui,
                    s,
                    if graph == 0 {
                        if left { "Net worth" } else { "Total XP" }
                    } else {
                        if left { "Team net worth" } else { "Team XP" }
                    },
                    !left,
                    graph == 1,
                )
                .or(seek);
            });
            return;
        }
        let columns = [
            numbers(s, |p| p.net_worth),
            numbers(s, |p| p.total_gold),
            numbers(s, |p| p.gpm),
            numbers(s, |p| p.total_xp),
            numbers(s, |p| p.xpm),
            numbers(s, |p| p.last_hits),
            numbers(s, |p| p.denies),
        ];
        data_table(
            ui,
            "offline_economy_grid",
            &[
                "Hero",
                "Net worth",
                "Total gold",
                "GPM",
                "Total XP",
                "XPM",
                "Last hits",
                "Denies",
            ],
            &[1.7, 1., 1., 0.8, 1., 0.8, 0.8, 0.8],
            690.,
            10,
            TableSort::new(1, true),
            |i, col| {
                if col == 0 {
                    hero_sort(s, i)
                } else {
                    sort_number(columns[col - 1][i])
                }
            },
            |ui, i, col| {
                if col == 0 {
                    hero_cell(ui, i, &s.players[i], icons);
                } else {
                    ranked_label(ui, &columns[col - 1], i, integer, RankCue::Positive);
                }
            },
        );
    });
    unknown_note(ui);
    seek
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CastKind {
    Abilities,
    Items,
    Purchases,
}
impl CastKind {
    fn label(self) -> &'static str {
        match self {
            Self::Abilities => "Ability casts",
            Self::Items => "Item uses",
            Self::Purchases => "Purchases",
        }
    }
    fn art(self) -> &'static str {
        if self == Self::Abilities {
            "abilities"
        } else {
            "items"
        }
    }
    fn counts(self, p: &PlayerStats) -> (&BTreeMap<String, u64>, u64) {
        match self {
            Self::Abilities => (&p.ability_casts, p.unnamed_ability_casts),
            Self::Items => (&p.item_uses, p.unnamed_item_uses),
            Self::Purchases => (&p.purchases, p.unnamed_purchases),
        }
    }
    fn known(self, e: &Evidence) -> bool {
        match self {
            Self::Abilities => e.ability_casts,
            Self::Items => e.item_uses,
            Self::Purchases => e.purchases,
        }
    }
}
fn counter_tiles(
    ui: &mut Ui,
    stats: &BTreeMap<String, u64>,
    unnamed: u64,
    kind: CastKind,
    known: bool,
    icons: &mut dyn Icons,
) {
    if !known {
        ui.weak("–");
        return;
    }
    let mut entries: Vec<(Option<&str>, u64)> = stats
        .iter()
        .map(|(name, n)| (Some(name.as_str()), *n))
        .collect();
    if unnamed > 0 {
        entries.push((None, unnamed));
    }
    entries.sort_by(|(ka, a), (kb, b)| b.cmp(a).then_with(|| ka.cmp(kb)));
    if entries.is_empty() {
        ui.weak("–");
        return;
    }
    let shown = (((ui.available_width() - 66.) / 54.).floor().max(1.) as usize).min(entries.len());
    for &(name, count) in entries.iter().take(shown) {
        let (r, response) = ui.allocate_exact_size(vec2(48., 24.), egui::Sense::hover());
        ui.painter().rect_filled(r, 3., theme::INK);
        let art = egui::Rect::from_min_size(r.min + vec2(1., 1.), vec2(23., 22.));
        let label = name
            .map(human_name)
            .unwrap_or_else(|| tr(ui, "Unknown action name").into());
        if let Some(t) =
            name.and_then(|k| icons.get(ui.ctx(), kind.art(), k.trim_start_matches("item_")))
        {
            crate::icons::paint_fitted(ui.painter(), art, &t, Color32::WHITE);
        } else {
            ui.painter().text(
                art.center(),
                Align2::CENTER_CENTER,
                "?",
                egui::FontId::proportional(13.),
                theme::PAPER,
            );
        }
        ui.painter().text(
            r.right_center() - vec2(3., 0.),
            Align2::RIGHT_CENTER,
            count.to_string(),
            egui::FontId::monospace(11.),
            theme::PAPER,
        );
        response.on_hover_text(format!("{label} ×{count}"));
    }
    if shown < entries.len() {
        let response = ui.small_button(format!("+{}", entries.len() - shown));
        egui::Popup::from_toggle_button_response(&response)
            .width(310.)
            .show(|ui| {
                egui::ScrollArea::vertical()
                    .max_height(280.)
                    .show(ui, |ui| {
                        for (name, count) in &entries {
                            ui.horizontal(|ui| {
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(30., 22.), egui::Sense::hover());
                                if let Some(t) = name.and_then(|k| {
                                    icons.get(ui.ctx(), kind.art(), k.trim_start_matches("item_"))
                                }) {
                                    crate::icons::paint_fitted(ui.painter(), r, &t, Color32::WHITE);
                                }
                                ui.label(
                                    name.map(human_name)
                                        .unwrap_or_else(|| tr(ui, "Unknown action name").into()),
                                );
                                ui.monospace(format!("×{count}"));
                            });
                        }
                    });
            });
    }
}
fn casts(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) {
    section(
        ui,
        "Items & casts",
        "Counts of logged ability casts, item uses and purchases; not inferred from inventory changes.",
    );
    let id = ui.id().with("offline-cast-kind");
    let mut kind = ui.data(|d| d.get_temp::<CastKind>(id)).unwrap_or_else(|| {
        if s.evidence.ability_casts {
            CastKind::Abilities
        } else if s.evidence.item_uses {
            CastKind::Items
        } else {
            CastKind::Purchases
        }
    });
    ui.horizontal_wrapped(|ui| {
        for k in [CastKind::Abilities, CastKind::Items, CastKind::Purchases] {
            let total = s
                .players
                .iter()
                .map(|p| {
                    let (m, u) = k.counts(p);
                    count_sum(m).saturating_add(u)
                })
                .fold(0, u64::saturating_add);
            let label = format!(
                "{} {}",
                tr(ui, k.label()),
                if k.known(&s.evidence) {
                    total.to_string()
                } else {
                    "–".into()
                }
            );
            ui.selectable_value(&mut kind, k, label);
        }
    });
    ui.data_mut(|d| d.insert_temp(id, kind));
    if kind == CastKind::Purchases && s.advanced.purchases.iter().any(|v| !v.is_empty()) {
        let mode = submode(ui, "purchase-mode", &["Timeline", "Totals", "Skill build"]);
        if mode == 0 {
            advanced_ui::purchases(ui, s, icons, false);
            return;
        }
        if mode == 2 {
            advanced_ui::purchases(ui, s, icons, true);
            return;
        }
    }
    if kind == CastKind::Abilities
        && s.advanced.upgrades.iter().any(|v| !v.is_empty())
        && submode(ui, "ability-mode", &["Casts", "Skill build"]) == 1
    {
        advanced_ui::purchases(ui, s, icons, true);
        return;
    }
    let totals = std::array::from_fn(|j| {
        let (m, u) = kind.counts(&s.players[j]);
        kind.known(&s.evidence)
            .then_some(count_sum(m).saturating_add(u) as f64)
    });
    stats_surface().inner_margin(7.).show(ui, |ui| {
        data_table(
            ui,
            "offline_cast_grid",
            &["Hero", "Total", kind.label()],
            &[1.6, 0.65, 7.],
            700.,
            10,
            TableSort::new(1, true),
            |i, col| {
                if col == 0 {
                    hero_sort(s, i)
                } else {
                    sort_number(totals[i])
                }
            },
            |ui, i, col| match col {
                0 => hero_cell(ui, i, &s.players[i], icons),
                1 => ranked_label(ui, &totals, i, integer, RankCue::Descriptive),
                _ => {
                    let (m, u) = kind.counts(&s.players[i]);
                    counter_tiles(ui, m, u, kind, kind.known(&s.evidence), icons);
                }
            },
        );
    });
    unknown_note(ui);
}
fn movement(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) {
    section(
        ui,
        "Movement",
        "Travel distance excludes teleports and recording gaps.",
    );
    let mode = submode(ui, "movement", &["Summary", "Comparison"]);
    let distance = std::array::from_fn(|i| {
        let p = &s.players[i];
        (p.observed_alive_seconds > 0.).then_some(p.observed_distance.max(0.))
    });
    let alive = std::array::from_fn(|i| {
        let p = &s.players[i];
        (p.observed_alive_seconds > 0.).then_some(p.observed_alive_seconds)
    });
    let moving = std::array::from_fn(|i| {
        let p = &s.players[i];
        (p.observed_alive_seconds > 0.)
            .then(|| (p.walking_seconds / p.observed_alive_seconds).clamp(0., 1.) * 100.)
    });
    let jumps = numbers(s, |p| {
        (p.observed_alive_seconds > 0.).then_some(p.discontinuities)
    });
    if mode == 0 {
        stats_surface().inner_margin(7.).show(ui, |ui| {
            data_table(
                ui,
                "offline_movement_grid",
                &[
                    "Hero",
                    "Distance (map units)",
                    "Alive time",
                    "Moving share",
                    "Position jumps",
                ],
                &[1.6, 1.3, 1., 1.2, 0.9],
                565.,
                10,
                TableSort::new(1, true),
                |i, col| {
                    if col == 0 {
                        hero_sort(s, i)
                    } else {
                        sort_number([distance, alive, moving, jumps][col - 1][i])
                    }
                },
                |ui, i, col| match col {
                    0 => hero_cell(ui, i, &s.players[i], icons),
                    1 => ranked_label(ui, &distance, i, integer, RankCue::Descriptive),
                    2 => ranked_label(ui, &alive, i, crate::clock_label, RankCue::None),
                    3 => ranked_label(ui, &moving, i, |v| format!("{v:.0}%"), RankCue::Descriptive),
                    _ => ranked_label(ui, &jumps, i, integer, RankCue::None),
                },
            );
        });
        unknown_note(ui);
        return;
    }
    if ui.available_width() >= 1050. {
        ui.columns(3, |cols| {
            bar_compare(
                &mut cols[0],
                s,
                "Distance (map units)",
                distance,
                integer,
                icons,
            );
            bar_compare(
                &mut cols[1],
                s,
                "Moving share",
                moving,
                |v| format!("{v:.0}%"),
                icons,
            );
            bar_compare(
                &mut cols[2],
                s,
                "Alive time",
                alive,
                crate::clock_label,
                icons,
            );
        });
    } else {
        half_panels(ui, |ui, left| {
            if left {
                bar_compare(ui, s, "Distance (map units)", distance, integer, icons)
            } else {
                bar_compare(ui, s, "Moving share", moving, |v| format!("{v:.0}%"), icons)
            }
        });
        bar_compare(ui, s, "Alive time", alive, crate::clock_label, icons);
    }
    unknown_note(ui);
}
impl ObjectiveKind {
    fn label(self) -> &'static str {
        match self {
            Self::Building => "Building destroyed",
            Self::Roshan => "Roshan slain",
            Self::Aegis => "Aegis taken",
            Self::FirstBlood => "First blood",
            Self::Rune => "Rune picked up",
            Self::Buyback => "Buyback",
            Self::CampStack => "Camp stacked",
        }
    }
}
fn objectives(ui: &mut Ui, s: &OfflineStats, icons: &mut dyn Icons) -> Option<f64> {
    section(
        ui,
        "Objectives",
        "Recorded objective events. Select a timestamp to inspect that moment.",
    );
    let mode = submode(
        ui,
        "objectives",
        &["Timeline", "Players", "Building damage"],
    );
    if mode == 2 {
        advanced_ui::objective_damage(ui, s, icons);
        return None;
    }
    let labels = [
        "Observer wards",
        "Sentry wards",
        "Wards destroyed",
        "Camps stacked",
        "Creeps stacked",
        "Rune pickups",
        "Tower kills",
        "Roshan kills",
    ];
    let metrics = [
        numbers(s, |p| p.observer_wards),
        numbers(s, |p| p.sentry_wards),
        numbers(s, |p| p.wards_destroyed),
        numbers(s, |p| p.camps_stacked),
        numbers(s, |p| p.creeps_stacked),
        numbers(s, |p| p.rune_pickups),
        numbers(s, |p| p.tower_kills),
        numbers(s, |p| p.roshan_kills),
    ];
    let getters_valid = metrics.iter().flatten().any(Option::is_some);
    if getters_valid && mode == 1 {
        stats_surface().inner_margin(7.).show(ui, |ui| {
            data_table(
                ui,
                "offline_objective_players",
                &[
                    "Hero",
                    "Observer wards",
                    "Sentry wards",
                    "Wards destroyed",
                    "Camps stacked",
                    "Creeps stacked",
                    "Rune pickups",
                    "Tower kills",
                    "Roshan kills",
                ],
                &[1.7, 1., 1., 1., 1., 1., 1., 1., 0.9],
                775.,
                10,
                TableSort::new(1, true),
                |i, col| {
                    if col == 0 {
                        hero_sort(s, i)
                    } else {
                        sort_number(metrics[col - 1][i])
                    }
                },
                |ui, i, col| {
                    if col == 0 {
                        hero_cell(ui, i, &s.players[i], icons)
                    } else {
                        ranked_label(ui, &metrics[col - 1], i, integer, RankCue::Descriptive)
                    }
                },
            );
        });
    }
    if mode == 1 {
        unknown_note(ui);
        return None;
    }
    let mut seek = None;
    half_panels(ui, |ui, timeline| {
        if timeline {
            stats_surface().inner_margin(7.).show(ui, |ui| {
                ui.label(RichText::new(tr(ui, "Objective timeline")).strong());
                if !s.evidence.objectives {
                    ui.weak(tr(ui, "No such observations in replay"));
                    return;
                }
                let state_id = ui.id().with("objective-timeline-sort");
                let mut sort = ui
                    .data(|d| d.get_temp::<TableSort>(state_id))
                    .unwrap_or(TableSort::new(0, false));
                ui.horizontal(|ui| {
                    for (col, label) in ["Time", "Event", "Team / hero", "Target"]
                        .into_iter()
                        .enumerate()
                    {
                        let label = format!(
                            "{}{}",
                            tr(ui, label),
                            if sort.column == col {
                                if sort.descending { " ↓" } else { " ↑" }
                            } else {
                                ""
                            }
                        );
                        if ui.selectable_label(sort.column == col, label).clicked() {
                            sort = TableSort::new(col, sort.column == col && !sort.descending);
                        }
                    }
                });
                ui.data_mut(|d| d.insert_temp(state_id, sort));
                let rows = ordered_rows(s.objectives.len(), sort, &|i, col| {
                    let e = &s.objectives[i];
                    match col {
                        0 => sort_number(Some(e.clock)),
                        1 => sort_text(Some(e.kind.label())),
                        2 => e
                            .actor
                            .filter(|i| *i < 10)
                            .map(|i| hero_sort(s, i as usize))
                            .unwrap_or_else(|| sort_number(e.team.map(f64::from))),
                        _ => sort_text(e.target.as_deref()),
                    }
                });
                let row_height = 23.;
                let h = (page_height(ui) - 110.).max(90.);
                egui::ScrollArea::vertical()
                    .id_salt("objective-events")
                    .max_height(h)
                    .auto_shrink([false, false])
                    .show_rows(ui, row_height, rows.len(), |ui, range| {
                        for index in range {
                            let e = &s.objectives[rows[index]];
                            let color = match e.team {
                                Some(2) => RADIANT,
                                Some(3) => DIRE,
                                _ => theme::PAPER,
                            };
                            let (icon, short) = match e.kind {
                                ObjectiveKind::Building => ("castle-turret", "Building"),
                                ObjectiveKind::Roshan => ("skull", "Roshan"),
                                ObjectiveKind::Aegis => ("shield", "Aegis"),
                                ObjectiveKind::FirstBlood => ("drop", "First blood"),
                                ObjectiveKind::Rune => ("sparkle", "Rune"),
                                ObjectiveKind::Buyback => ("coins", "Buyback"),
                                ObjectiveKind::CampStack => ("target", "Stack"),
                            };
                            ui.push_id(rows[index], |ui| {
                                ui.horizontal(|ui| {
                                    if time_link(ui, e.clock)
                                        .on_hover_text(tr(ui, "Inspect this moment"))
                                        .clicked()
                                    {
                                        seek = Some(e.clock);
                                    }
                                    ui.colored_label(color, crate::phosphor::glyph(icon))
                                        .on_hover_text(tr(ui, e.kind.label()));
                                    ui.colored_label(color, tr(ui, short));
                                    if let Some(actor) = e.actor.filter(|i| *i < 10) {
                                        let hero =
                                            s.players[actor as usize].hero.as_deref().unwrap_or("");
                                        let (r, response) = ui.allocate_exact_size(
                                            vec2(28., 18.),
                                            egui::Sense::hover(),
                                        );
                                        if let Some(t) = icons.get(ui.ctx(), "heroes", hero) {
                                            crate::icons::paint_fitted(
                                                ui.painter(),
                                                r,
                                                &t,
                                                Color32::WHITE,
                                            );
                                        }
                                        response.on_hover_text(human_name(hero));
                                    } else if let Some(team) = e.team {
                                        ui.colored_label(
                                            color,
                                            tr(ui, if team == 2 { "Radiant" } else { "Dire" }),
                                        );
                                    }
                                    if let Some(target) = e.target.as_deref() {
                                        let title = human_name(target);
                                        ui.add(egui::Label::new(&title).truncate())
                                            .on_hover_text(title);
                                    }
                                });
                            });
                        }
                    });
            });
        } else {
            let height = (page_height(ui) - 80.).max(90.);
            egui::ScrollArea::vertical()
                .id_salt("objective-team-summary")
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    stats_surface().inner_margin(7.).show(ui, |ui| {
                        ui.label(RichText::new(tr(ui, "Team objective totals")).strong());
                        data_table(
                            ui,
                            "offline_objective_teams",
                            &["Metric", "Radiant", "Dire"],
                            &[1.6, 0.85, 0.85],
                            285.,
                            labels.len(),
                            TableSort::new(0, false),
                            |row, col| {
                                if col == 0 {
                                    sort_text(Some(labels[row]))
                                } else {
                                    let side = col - 1;
                                    sort_number(
                                        metrics[row][side * 5..side * 5 + 5]
                                            .iter()
                                            .try_fold(0., |sum, v| Some(sum + (*v)?)),
                                    )
                                }
                            },
                            |ui, row, col| {
                                if col == 0 {
                                    ui.label(tr(ui, labels[row]));
                                } else {
                                    let side = col - 1;
                                    let total = metrics[row][side * 5..side * 5 + 5]
                                        .iter()
                                        .try_fold(0., |sum, v| Some(sum + (*v)?));
                                    if let Some(total) = total {
                                        ui.colored_label(
                                            if side == 0 { RADIANT } else { DIRE },
                                            integer(total),
                                        );
                                    } else {
                                        ui.weak("–");
                                    }
                                }
                            },
                        );
                        if s.evidence.objectives {
                            ui.separator();
                            ui.label(RichText::new(tr(ui, "Logged team events")).strong());
                            let kinds = [
                                ObjectiveKind::Building,
                                ObjectiveKind::Roshan,
                                ObjectiveKind::Aegis,
                                ObjectiveKind::FirstBlood,
                                ObjectiveKind::Rune,
                                ObjectiveKind::Buyback,
                                ObjectiveKind::CampStack,
                            ];
                            data_table(
                                ui,
                                "offline_objective_events",
                                &["Event", "Radiant", "Dire", "Unknown"],
                                &[1.5, 0.7, 0.7, 0.7],
                                285.,
                                kinds.len(),
                                TableSort::new(0, false),
                                |row, col| {
                                    if col == 0 {
                                        sort_text(Some(kinds[row].label()))
                                    } else {
                                        let team = match col {
                                            1 => Some(2),
                                            2 => Some(3),
                                            _ => None,
                                        };
                                        sort_number(Some(
                                            s.objectives
                                                .iter()
                                                .filter(|e| e.kind == kinds[row] && e.team == team)
                                                .count()
                                                as f64,
                                        ))
                                    }
                                },
                                |ui, row, col| {
                                    if col == 0 {
                                        ui.label(tr(ui, kinds[row].label()));
                                    } else {
                                        let team = match col {
                                            1 => Some(2),
                                            2 => Some(3),
                                            _ => None,
                                        };
                                        let count = s
                                            .objectives
                                            .iter()
                                            .filter(|e| e.kind == kinds[row] && e.team == team)
                                            .count();
                                        ui.label(count.to_string());
                                    }
                                },
                            );
                        }
                    });
                });
        }
    });
    if s.evidence.truncated_objectives {
        ui.weak(tr(ui, "Objective list truncated"));
    }
    unknown_note(ui);
    seek
}
/// Actual match chat captured from the replay, distinct from Buddy's AI conversation.
pub fn show_chat(
    ui: &mut Ui,
    chat: &dk2b_report_types::ReplayChat,
    icons: &mut dyn Icons,
) -> Option<f64> {
    bounded_page(ui, "game-chat-page", |ui| show_chat_body(ui, chat, icons)).0
}
fn show_chat_body(
    ui: &mut Ui,
    chat: &dk2b_report_types::ReplayChat,
    icons: &mut dyn Icons,
) -> Option<f64> {
    use dk2b_report_types::ReplayChatChannel as Channel;
    section(ui, "Chat", "Player messages recorded in the replay.");
    let filter_id = ui.id().with("game-chat-filter");
    let mut filter = ui.data(|d| d.get_temp::<usize>(filter_id)).unwrap_or(0);
    ui.horizontal(|ui| {
        for (i, label) in ["All messages", "All chat", "Team chat", "Chat Wheel"]
            .into_iter()
            .enumerate()
        {
            ui.selectable_value(&mut filter, i, tr(ui, label));
        }
        ui.weak(format!("{}", chat.messages.len()));
    });
    ui.data_mut(|d| d.insert_temp(filter_id, filter));
    let rows: Vec<_> = chat
        .messages
        .iter()
        .filter(|m| match filter {
            1 => matches!(m.channel, Channel::All | Channel::PostGame),
            2 => m.channel == Channel::Allies,
            3 => m.channel == Channel::Wheel,
            _ => true,
        })
        .collect();
    let mut seek = None;
    if rows.is_empty() {
        ui.weak(tr(ui, "No messages in replay"));
        return None;
    }
    let height = (ui.available_height() - 32.).max(60.);
    stats_surface().inner_margin(7.).show(ui, |ui| {
        egui::ScrollArea::vertical()
            .id_salt("match-chat-list")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (i, m) in rows.iter().enumerate() {
                    ui.push_id(i, |ui| {
                        let color = match m.team {
                            Some(2) => RADIANT,
                            Some(3) => DIRE,
                            _ => theme::PAPER,
                        };
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(
                                vec2(53., 25.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    if let Some(clock) = m.clock {
                                        if time_link(ui, clock)
                                            .on_hover_text(tr(ui, "Inspect this moment"))
                                            .clicked()
                                        {
                                            seek = Some(clock);
                                        }
                                    } else {
                                        ui.weak("–");
                                    }
                                },
                            );
                            let (r, response) =
                                ui.allocate_exact_size(vec2(31., 23.), egui::Sense::hover());
                            if let Some(hero) = m.hero.as_deref() {
                                if let Some(t) = icons.get(ui.ctx(), "heroes", hero) {
                                    crate::icons::paint_fitted(ui.painter(), r, &t, Color32::WHITE);
                                }
                                response.on_hover_text(human_name(hero));
                            }
                            let channel = match m.channel {
                                Channel::All => "ALL",
                                Channel::Allies => "TEAM",
                                Channel::PostGame => "POST",
                                Channel::Wheel => "WHEEL",
                            };
                            ui.add_sized(
                                vec2(49., 23.),
                                egui::Label::new(
                                    RichText::new(channel)
                                        .small()
                                        .color(theme::PAPER.gamma_multiply(0.7)),
                                )
                                .halign(egui::Align::Min),
                            );
                            let name = m
                                .nickname
                                .clone()
                                .or_else(|| m.hero.as_deref().map(human_name))
                                .or_else(|| m.player_id.map(|i| format!("#{}", i + 1)))
                                .unwrap_or_else(|| "–".into());
                            let width = (ui.available_width() * 0.22).clamp(100., 235.);
                            ui.allocate_ui_with_layout(
                                vec2(width, 23.),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_width(width);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&name).color(color).strong(),
                                        )
                                        .truncate()
                                        .halign(egui::Align::Min),
                                    )
                                    .on_hover_text(&name);
                                },
                            );
                            let message = m.text.clone().unwrap_or_else(|| {
                                m.wheel_id
                                    .map(|id| format!("{} #{id}", tr(ui, "Chat Wheel")))
                                    .unwrap_or_else(|| tr(ui, "Chat Wheel").into())
                            });
                            ui.add(egui::Label::new(message).wrap());
                        });
                    });
                }
            });
    });
    if chat.truncated {
        ui.weak(tr(ui, "Chat list truncated"));
    }
    seek
}
pub fn show_teamfights_with_map(
    ui: &mut Ui,
    stats: &OfflineStats,
    icons: &mut dyn Icons,
    background: Option<&crate::review_map::MapBackground>,
) -> Option<f64> {
    bounded_page(ui, "teamfight-map-page", |ui| {
        advanced_ui::teamfights(ui, stats, icons, background)
    })
    .0
}
/// Shared responsive page body. The caller retains its usual timeline and review
/// metadata; this page is full-match analytics, not the current snapshot.
pub fn show(ui: &mut Ui, tab: Tab, stats: &OfflineStats, icons: &mut dyn Icons) -> Option<f64> {
    if tab == Tab::Overview {
        return None;
    }
    let mut seek = None;
    let (_, area, content) = bounded_page(ui, ("offline-page", tab), |ui| match tab {
        Tab::Combat => combat(ui, stats, icons),
        Tab::Control => control(ui, stats, icons),
        Tab::Economy => seek = economy(ui, stats, icons),
        Tab::Casts => casts(ui, stats, icons),
        Tab::Movement => movement(ui, stats, icons),
        Tab::Objectives => seek = objectives(ui, stats, icons),
        Tab::Laning => seek = advanced_ui::laning(ui, stats, icons),
        Tab::Teamfights => seek = advanced_ui::teamfights(ui, stats, icons, None),
        Tab::Vision => seek = crate::vision_actions::show(ui, &stats.vision_actions, icons),
        Tab::Overview | Tab::Chat => {}
    });
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::new(("offline-scroll-test", tab)),
            (
                egui::Id::new(("offline-page", tab)),
                egui::Vec2::ZERO,
                content,
                area,
            ),
        )
    });
    #[cfg(not(test))]
    let _ = (area, content);

    seek
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    struct NoIcons;
    impl Icons for NoIcons {
        fn get(&mut self, _: &egui::Context, _: &str, _: &str) -> Option<egui::TextureHandle> {
            None
        }
    }
    fn frame(x: f64, net_worth: u64) -> Value {
        json!({"player":{"team2":{"player0":{"team_slot":0,"net_worth":net_worth,"total_xp":150,"kills":1}}, "team3":{"player0":{"team_slot":0,"net_worth":1100,"kills":0}}},"hero":{"team2":{"player0":{"name":"npc_dota_hero_sniper","alive":true,"xpos":x,"ypos":0}}, "team3":{"player0":{"name":"npc_dota_hero_axe","alive":true,"xpos":50,"ypos":50}}}})
    }
    fn stats() -> OfflineStats {
        let mut c = OfflineStatsCollector::default();
        c.observe_frame(-5., &frame(0., 900));
        c.observe_event(
            -4.,
            CombatEvent {
                source: Some("npc_dota_hero_sniper"),
                name: Some("item_tango"),
                ..CombatEvent::new(EventKind::Purchase)
            },
        );
        c.observe_frame(0., &frame(0., 1000));
        c.observe_frame(1., &frame(300., 1200));
        c.observe_frame(2., &frame(3500., 1250));
        c.observe_frame(20., &frame(3600., 1500));
        c.observe_event(
            20.,
            CombatEvent {
                source: Some("npc_dota_hero_sniper"),
                target: Some("npc_dota_hero_axe"),
                amount: Some(350.),
                damage_type: Some(1),
                ..CombatEvent::new(EventKind::HeroDamage)
            },
        );
        c.observe_event(
            20.,
            CombatEvent {
                source: Some("npc_dota_hero_sniper"),
                target: Some("npc_dota_hero_axe"),
                amount: Some(1.5),
                name: Some("modifier_sniper_assassinate_stun"),
                ..CombatEvent::new(EventKind::Stun)
            },
        );
        c.observe_event(
            21.,
            CombatEvent {
                source: Some("npc_unknown_unit"),
                target: Some("npc_dota_hero_axe"),
                amount: Some(25.),
                ..CombatEvent::new(EventKind::HeroDamage)
            },
        );
        c.observe_event(
            22.,
            CombatEvent {
                source: Some("npc_dota_hero_sniper"),
                target: Some("npc_dota_hero_axe"),
                name: Some("sniper_assassinate"),
                ..CombatEvent::new(EventKind::AbilityCast)
            },
        );
        c.observe_event(
            23.,
            CombatEvent {
                source: Some("npc_dota_hero_sniper"),
                target: Some("npc_dota_roshan"),
                ..CombatEvent::new(EventKind::Objective(ObjectiveKind::Roshan))
            },
        );
        c.finish()
    }
    #[test]
    fn attributed_metrics_preserve_evidence_and_exclude_motion_gaps() {
        let s = stats();
        assert_eq!(s.players[0].hero_damage, 350);
        assert_eq!(s.players[0].physical, 350);
        assert_eq!(s.players[5].hero_damage_taken, 375);
        assert_eq!(s.players[0].logged_stun_seconds, 1.5);
        assert_eq!(s.players[0].stun_sources["sniper_assassinate"].hits, 1);
        assert_eq!(s.players[0].purchases["item_tango"], 1);
        assert_eq!(s.players[0].ability_casts["sniper_assassinate"], 1);
        assert!(!s.evidence.hero_healing && !s.evidence.slows);
        assert_eq!(s.players[0].observed_distance, 300.);
        assert_eq!(s.players[0].discontinuities, 1);
        assert_eq!(s.players[0].net_worth, Some(1500));
        assert_eq!(s.players[1].net_worth, None);
        assert_eq!(s.objectives[0].actor, Some(0));
        assert_eq!(s.economy.len(), 3);
        // Missing players must not be used to calculate a team total.
        assert_eq!(team_total(&s.economy[2].net_worth, 0), None);
        assert_eq!(
            serde_json::from_str::<OfflineStats>(&serde_json::to_string(&s).unwrap()).unwrap(),
            s
        );
    }
    #[test]
    fn duplicate_hero_requires_team_to_attribute() {
        let mut c = OfflineStatsCollector::default();
        let mut raw = frame(0., 1000);
        raw["hero"]["team3"]["player0"]["name"] = json!("npc_dota_hero_sniper");
        c.observe_frame(0., &raw);
        c.observe_event(
            1.,
            CombatEvent {
                source: Some("npc_dota_hero_sniper"),
                name: Some("sniper_shrapnel"),
                ..CombatEvent::new(EventKind::AbilityCast)
            },
        );
        c.observe_event(
            2.,
            CombatEvent {
                source: Some("npc_dota_hero_sniper"),
                source_team: Some(3),
                name: Some("sniper_shrapnel"),
                ..CombatEvent::new(EventKind::AbilityCast)
            },
        );
        let s = c.finish();
        assert!(s.players[0].ability_casts.is_empty());
        assert_eq!(s.players[5].ability_casts["sniper_shrapnel"], 1);
        assert_eq!(s.evidence.unassigned_events, 1);
    }
    #[test]
    fn all_shared_analysis_pages_render_on_wide_and_narrow_viewports() {
        let s = stats();
        let ctx = egui::Context::default();
        let mut icons = NoIcons;
        for width in [390., 1000.] {
            for tab in Tab::ALL.into_iter().skip(1) {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(width, 600.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            show(ui, tab, &s, &mut icons);
                        });
                    },
                );
                assert!(!output.shapes.is_empty());
            }
        }
    }
    #[test]
    fn numeric_sort_missing_last_and_stable_ties() {
        let values = [Some(1200.), None, Some(900.), Some(1200.)];
        let key = |i, _| sort_number(values[i]);
        assert_eq!(
            ordered_rows(4, TableSort::new(0, true), &key),
            vec![0, 3, 2, 1]
        );
        assert_eq!(
            ordered_rows(4, TableSort::new(0, false), &key),
            vec![2, 0, 3, 1]
        );
        let names = [Some("Zeus"), Some("axe"), None, Some("Axe")];
        let key = |i, _| sort_text(names[i]);
        assert_eq!(
            ordered_rows(4, TableSort::new(0, false), &key),
            vec![1, 3, 0, 2]
        );
    }
    fn input(width: f32, height: f32, events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(width, height),
            )),
            events,
            ..Default::default()
        }
    }
    #[test]
    fn clicking_numeric_header_toggles_the_visible_row_order() {
        let ctx = egui::Context::default();
        let values = [Some(20.), None, Some(5.), Some(12.)];
        let render = |events| {
            ctx.run(input(600., 300., events), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    data_table(
                        ui,
                        "sort-demo",
                        &["Hero", "Kills"],
                        &[1., 1.],
                        400.,
                        4,
                        TableSort::new(1, true),
                        |i, col| {
                            if col == 0 {
                                sort_text(Some(["Axe", "Bane", "Clinkz", "Drow"][i]))
                            } else {
                                sort_number(values[i])
                            }
                        },
                        |ui, i, col| {
                            if col == 0 {
                                ui.label(["Axe", "Bane", "Clinkz", "Drow"][i]);
                            } else {
                                ui.label(values[i].map(|n| n.to_string()).unwrap_or_default());
                            }
                        },
                    );
                });
            })
        };
        let _ = render(vec![]);
        let _ = render(vec![]);
        let get_row = |i| {
            ctx.data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::new(("table-cell-test", "sort-demo", i, 0usize)))
            })
            .unwrap()
        };
        assert!(get_row(0usize).center().y < get_row(2usize).center().y);
        let header = ctx
            .data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::new(("sort-header-test", "sort-demo", 1usize)))
            })
            .unwrap()
            .center();
        let press = |pressed| egui::Event::PointerButton {
            pos: header,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let _ = render(vec![egui::Event::PointerMoved(header), press(true)]);
        let _ = render(vec![press(false)]);
        let _ = render(vec![]);
        assert!(get_row(2usize).center().y < get_row(0usize).center().y);
        assert!(get_row(1usize).center().y > get_row(0usize).center().y);
    }
    #[test]
    fn casts_table_rows_align_regardless_of_cast_count() {
        let mut s = stats();
        for (i, p) in s.players.iter_mut().enumerate() {
            p.hero = Some("sniper".into());
            for k in 0..i * 4 {
                p.ability_casts.insert(format!("ability_{k}"), k as u64 + 1);
            }
        }
        let ctx = egui::Context::default();
        let mut icons = NoIcons;
        for _ in 0..3 {
            let _ = ctx.run(input(1400., 650., vec![]), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show(ui, Tab::Casts, &s, &mut icons);
                });
            });
        }
        let cards: Vec<egui::Rect> = (0usize..10)
            .map(|i| {
                ctx.data(|d| {
                    d.get_temp(egui::Id::new((
                        "table-cell-test",
                        "offline_cast_grid",
                        i,
                        0usize,
                    )))
                })
                .unwrap()
            })
            .collect();
        for card in &cards {
            assert!(
                (card.height() - cards[0].height()).abs() < 2.,
                "card height: {:?}",
                cards
            );
            assert!(
                (card.width() - cards[0].width()).abs() < 2.,
                "card width: {:?}",
                cards
            );
        }
        assert!((cards[4].left() - cards[0].left()).abs() < 1.);
        assert!(cards[4].top() < cards[0].top());
        assert!(cards[9].bottom() <= cards[0].top());
    }
    #[test]
    fn compact_tabs_measure_in_standard_viewport() {
        let mut s = stats();
        s.evidence.hero_healing = true;
        s.evidence.slows = true;
        s.evidence.silences = true;
        s.evidence.roots = true;
        for p in &mut s.players {
            p.hero = Some("sniper".into());
            p.observer_wards = Some(0);
            p.hero_healing = 100;
            p.logged_slow_seconds = 10.;
            p.observed_alive_seconds = 100.;
        }
        let mut icons = NoIcons;
        for tab in [
            Tab::Combat,
            Tab::Control,
            Tab::Casts,
            Tab::Movement,
            Tab::Objectives,
        ] {
            let ctx = egui::Context::default();
            for _ in 0..3 {
                let _ = ctx.run(input(1200., 440., vec![]), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(ui, tab, &s, &mut icons);
                    });
                });
            }
            let (_, _, content, area) = ctx
                .data(|d| {
                    d.get_temp::<(egui::Id, egui::Vec2, egui::Vec2, egui::Rect)>(egui::Id::new((
                        "offline-scroll-test",
                        tab,
                    )))
                })
                .unwrap();
            eprintln!("{tab:?}: content {} viewport {}", content.y, area.height());
            assert!(
                content.y <= area.height() + 1. && content.x <= area.width() + 1.,
                "{tab:?} overflow: {content:?} vs {area:?}"
            );
        }
    }
    #[test]
    fn detailed_modes_stay_inside_viewport() {
        let mut s = stats();
        s.evidence.objectives = true;
        s.evidence.hero_healing = true;
        s.evidence.slows = true;
        s.evidence.stuns = true;
        s.advanced.lane_known = true;
        s.advanced.lane_seconds = [[200, 100, 20, 20]; 10];
        for (i, p) in s.players.iter_mut().enumerate() {
            p.hero = Some(
                [
                    "keeper_of_the_light",
                    "witch_doctor",
                    "sniper",
                    "rubick",
                    "anti_mage",
                    "axe",
                    "pudge",
                    "pangolier",
                    "warlock",
                    "jakiro",
                ][i]
                    .into(),
            );
            p.observer_wards = Some(5);
            p.logged_stun_seconds = 20.;
            p.observed_alive_seconds = 100.;
            p.hero_damage = 1000;
            p.hero_healing = 100;
        }
        for i in 0..10 {
            s.players[i].total_gold = Some(30000);
            s.players[i].total_xp = Some(60000);
            for k in 0..30 {
                let name = format!("item_{k}");
                s.advanced.damage_sources[i].insert(
                    name.clone(),
                    crate::advanced_stats::DamageSource {
                        total: 2000,
                        hits: 15,
                        ..Default::default()
                    },
                );
                s.advanced.received_sources[i].insert(name.clone(), 1300);
                s.advanced.objective_damage[i].insert(format!("npc_dota_badguys_tower{k}"), 2000);
                s.advanced.purchases[i].push(crate::advanced_stats::TimedIcon {
                    clock: k as f64 * 50.,
                    name,
                    level: None,
                });
            }
            s.advanced.income[i].insert("Hero kills".into(), 14000);
            s.advanced.income[i].insert("Lane creeps".into(), 9000);
            s.advanced.experience[i].insert("Creeps".into(), 18000);
        }
        s.last_clock = Some(1593.);
        s.advanced.fights.push(crate::advanced_stats::Fight {
            start: 1.,
            end: 20.,
            positions: [Some([100., 200.]); 10],
            ..Default::default()
        });
        for (tab, id, n) in [
            (Tab::Combat, "combat", 5),
            (Tab::Control, "control", 2),
            (Tab::Economy, "economy", 4),
            (Tab::Movement, "movement", 2),
            (Tab::Objectives, "objectives", 3),
        ] {
            let ctx = egui::Context::default();
            let mut icons = NoIcons;
            let mut draw = |events| {
                ctx.run(input(1200., 440., events), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(ui, tab, &s, &mut icons);
                    });
                })
            };
            let _ = draw(vec![]);
            let _ = draw(vec![]);
            for mode in 0..n {
                let at = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("submode-test", id, mode))))
                    .unwrap()
                    .center();
                let press = |pressed| egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                };
                let _ = draw(vec![egui::Event::PointerMoved(at), press(true)]);
                let _ = draw(vec![press(false)]);
                let _ = draw(vec![]);
                let (_, offset, content, area) = ctx
                    .data(|d| {
                        d.get_temp::<(egui::Id, egui::Vec2, egui::Vec2, egui::Rect)>(egui::Id::new(
                            ("offline-scroll-test", tab),
                        ))
                    })
                    .unwrap();
                eprintln!("{tab:?}/{mode}: {content:?} in {:?}", area.size());
                assert_eq!(offset.y, 0.);
                assert!(
                    content.y <= area.height() + 2. && content.x <= area.width() + 2.,
                    "{tab:?}/{mode}: {content:?} vs {area:?}"
                );
            }
        }
        for tab in [Tab::Laning, Tab::Teamfights] {
            let ctx = egui::Context::default();
            let mut icons = NoIcons;
            for _ in 0..3 {
                let _ = ctx.run(input(1200., 440., vec![]), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show(ui, tab, &s, &mut icons);
                    });
                });
            }
            let (_, _, content, area) = ctx
                .data(|d| {
                    d.get_temp::<(egui::Id, egui::Vec2, egui::Vec2, egui::Rect)>(egui::Id::new((
                        "offline-scroll-test",
                        tab,
                    )))
                })
                .unwrap();
            eprintln!("{tab:?}: {content:?} in {:?}", area.size());
            assert!(content.y <= area.height() + 2. && content.x <= area.width() + 2.);
        }
        let ctx = egui::Context::default();
        let mut icons = NoIcons;
        for _ in 0..3 {
            let _ = ctx.run(input(1200., 440., vec![]), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (_, area, content) = bounded_page(ui, "purchase-test", |ui| {
                        advanced_ui::purchases(ui, &s, &mut icons, false)
                    });
                    assert!(
                        content.x <= area.width() + 2. && content.y <= area.height() + 2.,
                        "purchases: {content:?} vs {area:?}"
                    );
                });
            });
        }
    }
    #[test]
    fn economy_totals_ten_rows_fit_without_vertical_scroll() {
        let s = stats();
        let ctx = egui::Context::default();
        let mut icons = NoIcons;
        let mut render = |events| {
            ctx.run(input(1200., 440., events), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show(ui, Tab::Economy, &s, &mut icons);
                });
            })
        };
        let _ = render(vec![]);
        let _ = render(vec![]);
        let header = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("submode-test", "economy", 1usize))))
            .unwrap()
            .center();
        let press = |pressed| egui::Event::PointerButton {
            pos: header,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let _ = render(vec![egui::Event::PointerMoved(header), press(true)]);
        let _ = render(vec![press(false)]);
        let _ = render(vec![]);
        let (_, offset, content, area) = ctx
            .data(|d| {
                d.get_temp::<(egui::Id, egui::Vec2, egui::Vec2, egui::Rect)>(egui::Id::new((
                    "offline-scroll-test",
                    Tab::Economy,
                )))
            })
            .unwrap();
        assert_eq!(offset.y, 0.);
        assert!(content.y <= area.height() + 1., "{content:?} vs {area:?}");
        let bottom = ctx
            .data(|d| {
                d.get_temp::<egui::Rect>(egui::Id::new((
                    "table-cell-test",
                    "offline_economy_grid",
                    9usize,
                    0usize,
                )))
            })
            .unwrap();
        assert!(area.contains(bottom.center()));
    }
}
