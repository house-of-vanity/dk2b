//! Import server replays without changing the original GSI recording.
use crate::model::{MatchDetail, OfflineReplayProgress, OfflineReplayStage, OfflineReplayStatus};
use anyhow::{Context as _, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use source2_demo::{prelude::*, proto::DotaCombatlogTypes};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::BufReader,
    path::{Path, PathBuf},
    time::SystemTime,
};
const VERSION: i64 = 6;
const MAX_SECONDS: i64 = 6 * 3600;

// Exactly one importer runs per daemon. Intermediate progress never writes to
// SQLite; normal one-second UI refreshes pick up this tiny in-memory value.
static PROGRESS: std::sync::Mutex<Option<(i64, OfflineReplayProgress)>> =
    std::sync::Mutex::new(None);
fn publish(id: i64, stage: OfflineReplayStage, percent: Option<u8>) {
    let mut current = PROGRESS.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((active_id, old)) = *current {
        if active_id != id {
            return;
        }
        if old.percent.zip(percent).is_some_and(|(a, b)| a > b) {
            return;
        }
    }
    *current = Some((id, OfflineReplayProgress { stage, percent }));
}
pub(crate) fn progress(id: i64, status: OfflineReplayStatus) -> Option<OfflineReplayProgress> {
    if status != OfflineReplayStatus::Processing {
        return None;
    }
    PROGRESS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .filter(|(active_id, _)| *active_id == id)
        .map(|(_, p)| *p)
}
struct ProgressSession(i64);
impl ProgressSession {
    fn begin(id: i64) -> Self {
        *PROGRESS.lock().unwrap_or_else(|p| p.into_inner()) = Some((
            id,
            OfflineReplayProgress {
                stage: OfflineReplayStage::Opening,
                percent: None,
            },
        ));
        Self(id)
    }
}
impl Drop for ProgressSession {
    fn drop(&mut self) {
        let mut current = PROGRESS.lock().unwrap_or_else(|p| p.into_inner());
        if current.as_ref().is_some_and(|(id, _)| *id == self.0) {
            *current = None;
        }
    }
}
fn tick_percentage(tick: u32, total: u32) -> Option<u8> {
    (total > 0).then(|| ((u64::from(tick.min(total)) * 90) / u64::from(total)).min(89) as u8)
}
struct ParseProgress {
    match_id: i64,
    total: u32,
    last_tick: u32,
    last_update: std::time::Instant,
    last_percent: Option<u8>,
}
impl ParseProgress {
    fn new(match_id: i64, total: u32) -> Self {
        let percent = tick_percentage(0, total);
        publish(match_id, OfflineReplayStage::Parsing, percent);
        Self {
            match_id,
            total,
            last_tick: 0,
            last_update: std::time::Instant::now(),
            last_percent: percent,
        }
    }
    fn tick(&mut self, tick: u32) {
        if tick.saturating_sub(self.last_tick) < 128 {
            return;
        }
        self.last_tick = tick;
        let next = tick_percentage(tick, self.total);
        if next == self.last_percent
            || self.last_update.elapsed() < std::time::Duration::from_millis(350)
        {
            return;
        }
        self.last_update = std::time::Instant::now();
        self.last_percent = next;
        publish(self.match_id, OfflineReplayStage::Parsing, next);
    }
}

pub(crate) fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS match_offline_replay(match_id INTEGER PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE, version INTEGER NOT NULL, file_size INTEGER NOT NULL, modified_ms INTEGER NOT NULL, status TEXT NOT NULL, error TEXT, body TEXT);
    CREATE TABLE IF NOT EXISTS match_offline_replay_blocks(match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE, first_clock INTEGER NOT NULL, last_clock INTEGER NOT NULL, body BLOB NOT NULL, PRIMARY KEY(match_id,first_clock));
    UPDATE match_offline_replay SET status='queued' WHERE status='processing';")?;
    Ok(())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Frame {
    clock: i64,
    raw: Value,
}
#[derive(Debug, Default, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    tracks: dota_review::replay_tracks::Tracks,
    #[serde(default)]
    offline_stats: Option<dota_review::offline_stats::OfflineStats>,
    #[serde(default)]
    offline_chat: Option<dk2b_report_types::ReplayChat>,
    activity: dota_review::activity::ActivityAnalytics,
    graphs: Vec<dota_review::GraphSample>,
    heroes: [Option<String>; 10],
    final_stats: [dota_review::scoreboard::FinalPlayerStats; 10],
    kills: Vec<dota_review::scoreboard::HeroKill>,
    deaths: dota_review::deaths::DeathAnalytics,
    first: i64,
    last: i64,
}
fn n(e: &Entity, k: &str) -> Option<f64> {
    let v = match e.get_property(k).ok()? {
        source2_demo::FieldValue::Float(x) => *x as f64,
        source2_demo::FieldValue::Signed8(x) => *x as f64,
        source2_demo::FieldValue::Signed16(x) => *x as f64,
        source2_demo::FieldValue::Signed32(x) => *x as f64,
        source2_demo::FieldValue::Signed64(x) => *x as f64,
        source2_demo::FieldValue::Unsigned8(x) => *x as f64,
        source2_demo::FieldValue::Unsigned16(x) => *x as f64,
        source2_demo::FieldValue::Unsigned32(x) => *x as f64,
        source2_demo::FieldValue::Unsigned64(x) => *x as f64,
        _ => return None,
    };
    v.is_finite().then_some(v)
}
fn integer(e: &Entity, k: &str) -> Option<i64> {
    let v = n(e, k)?;
    (v >= 0. && v <= i64::MAX as f64).then_some(v as i64)
}
fn handle(e: &Entity, k: &str) -> Option<usize> {
    let v: usize = e.get_property(k).ok()?.try_into().ok()?;
    (v < 0xffffff).then_some(v)
}
fn put_num(v: &mut Value, key: &str, value: Option<f64>) {
    if let Some(x) = value {
        v[key] = json!(x)
    }
}
fn put_int(v: &mut Value, key: &str, value: Option<i64>) {
    if let Some(x) = value {
        v[key] = json!(x)
    }
}
fn pos(e: &Entity, axis: &str) -> Option<f64> {
    let prefix = "CBodyComponent.m_skeletonInstance.m_vecOrigin";
    let cell = n(e, &format!("{prefix}.m_cell{axis}"))?;
    let offset = n(e, &format!("{prefix}.m_vec{axis}"))?;
    Some((cell - 128.) * 128. + offset)
}
fn normalize_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
fn ability_name(hero: &str, class: &str) -> Option<String> {
    let class = class.strip_prefix("CDOTA_Ability_")?;
    let key = normalize_key(class);
    let mut names = include_str!("../../assets/hero_abilities.txt")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            (fields.next()? == hero).then_some(fields)
        })
        .flatten()
        .filter(|a| normalize_key(a) == key);
    let name = names.next()?;
    names.next().is_none().then(|| name.to_owned())
}
fn ability_state(e: &Entity, name: String) -> Value {
    let mut v = json!({"name":name});
    put_int(&mut v, "level", integer(e, "m_iLevel"));
    put_num(&mut v, "cooldown", n(e, "m_fCooldown").map(|n| n.max(0.)));
    put_num(
        &mut v,
        "max_cooldown",
        n(e, "m_flCooldownLength").filter(|n| *n > 0.),
    );
    if let Some(charges) = integer(e, "m_nAbilityCurrentCharges")
        .filter(|c| *c > 0 || n(e, "m_fAbilityChargeRestoreTimeRemaining").is_some_and(|t| t >= 0.))
    {
        v["charges"] = json!(charges);
    }
    v
}
fn frame(ctx: &Context, clock: i64) -> Option<Frame> {
    let pr = ctx
        .entities()
        .get_by_class_name("CDOTA_PlayerResource")
        .ok()?;
    let mut raw = json!({"map":{"clock_time":clock},"player":{"team2":{},"team3":{}},"hero":{"team2":{},"team3":{}},"dk2b_draft":{}});
    let mut seen = [false; 10];
    let mut team_kills = [0i64; 2];
    let mut complete = [true; 2];
    for id in 0..24 {
        let prdata = |k: &str| format!("m_vecPlayerData.{id:04}.{k}");
        let pdata = |k: &str| format!("m_vecPlayerTeamData.{id:04}.{k}");
        let Some(team) = integer(pr, &prdata("m_iPlayerTeam")).filter(|t| *t == 2 || *t == 3)
        else {
            continue;
        };
        let Some(slot) = integer(pr, &pdata("m_iTeamSlot")).filter(|n| *n < 5) else {
            continue;
        };
        let Some(hero_id) = integer(pr, &pdata("m_nSelectedHeroID")).filter(|n| *n > 0) else {
            continue;
        };
        let Some(short) = dota_review::hero_identity::hero_by_id(&json!(hero_id)) else {
            continue;
        };
        let global = ((team - 2) * 5 + slot) as usize;
        if seen[global] {
            return None;
        };
        seen[global] = true;
        let key = format!("team{team}");
        let player = format!("player{slot}");
        let side = if team == 2 { "radiant" } else { "dire" };
        let mut p = json!({"team_slot":slot,"team_name":side});
        for (k, f) in [
            ("kills", "m_iKills"),
            ("deaths", "m_iDeaths"),
            ("assists", "m_iAssists"),
        ] {
            put_int(&mut p, k, integer(pr, &pdata(f)));
        }
        if let Some(k) = p["kills"].as_i64() {
            team_kills[(team - 2) as usize] += k
        } else {
            complete[(team - 2) as usize] = false;
        }
        if let Ok(data) = ctx.entities().get_by_class_name(if team == 2 {
            "CDOTA_DataRadiant"
        } else {
            "CDOTA_DataDire"
        }) {
            let field = |k: &str| format!("m_vecDataTeam.{slot:04}.{k}");
            for (k, f) in [
                ("net_worth", "m_iNetWorth"),
                ("total_gold", "m_iTotalEarnedGold"),
                ("total_xp", "m_iTotalEarnedXP"),
                ("last_hits", "m_iLastHitCount"),
                ("denies", "m_iDenyCount"),
                ("gold_reliable", "m_iReliableGold"),
                ("gold_unreliable", "m_iUnreliableGold"),
                ("observer_wards", "m_iObserverWardsPlaced"),
                ("sentry_wards", "m_iSentryWardsPlaced"),
                ("wards_destroyed", "m_iWardsDestroyed"),
                ("camps_stacked", "m_iCampsStacked"),
                ("creeps_stacked", "m_iCreepsStacked"),
                ("rune_pickups", "m_iRunePickups"),
                ("tower_kills", "m_iTowerKills"),
                ("roshan_kills", "m_iRoshanKills"),
            ] {
                put_int(&mut p, k, integer(data, &field(f)));
            }
            if let Some((a, b)) = p["gold_reliable"]
                .as_i64()
                .zip(p["gold_unreliable"].as_i64())
            {
                p["gold"] = json!(a + b);
            }
            if clock >= 30 {
                for (rate, total) in [("gpm", "total_gold"), ("xpm", "total_xp")] {
                    if let Some(t) = p[total].as_f64() {
                        p[rate] = json!((t * 60. / clock as f64).round() as u64);
                    }
                }
            }
        }
        let mut h = json!({"name":format!("npc_dota_hero_{short}"),"id":hero_id});
        put_int(&mut h, "level", integer(pr, &pdata("m_iLevel")));
        if let Some(entity) =
            handle(pr, &pdata("m_hSelectedHero")).and_then(|i| ctx.entities().get_by_handle(i).ok())
        {
            if entity.class().name().starts_with("CDOTA_Unit_Hero_") {
                for (k, f) in [
                    ("health", "m_iHealth"),
                    ("max_health", "m_iMaxHealth"),
                    ("mana", "m_flMana"),
                    ("max_mana", "m_flMaxMana"),
                    ("attack_range", "m_iAttackRange"),
                    ("move_speed", "m_iMoveSpeed"),
                ] {
                    put_int(&mut h, k, integer(entity, f));
                }
                for (k, f) in [
                    ("strength", "m_flStrengthTotal"),
                    ("agility", "m_flAgilityTotal"),
                    ("intelligence", "m_flIntellectTotal"),
                    ("base_attack_time", "m_flBaseAttackTime"),
                ] {
                    put_num(&mut h, k, n(entity, f));
                }
                if let Some(life) = integer(entity, "m_lifeState") {
                    h["alive"] = json!(life == 0);
                }
                if let Some((x, y)) = pos(entity, "X").zip(pos(entity, "Y")) {
                    h["xpos"] = json!(x);
                    h["ypos"] = json!(y);
                }
                let mut abilities = json!({});
                for i in 0..24 {
                    if let Some(ab) = handle(entity, &format!("m_vecAbilities.{i:04}"))
                        .and_then(|x| ctx.entities().get_by_handle(x).ok())
                    {
                        if let Some(name) = ability_name(short, ab.class().name()) {
                            abilities[format!("ability{i}")] = ability_state(ab, name);
                        }
                    }
                }
                if abilities.as_object().is_some_and(|o| !o.is_empty()) {
                    h["dk2b_abilities"] = abilities;
                }
            }
        }
        raw["player"][&key][&player] = p;
        raw["hero"][&key][&player] = h;
        raw["dk2b_draft"][global.to_string()] = json!({"hero":short});
    }
    if !seen.iter().all(|x| *x) {
        return None;
    }
    for (i, key) in ["radiant_score", "dire_score"].iter().enumerate() {
        if complete[i] {
            raw["map"][key] = json!(team_kills[i]);
        }
    }
    Some(Frame { clock, raw })
}
#[derive(Default)]
struct Capture {
    progress: Option<ParseProgress>,
    metrics: dota_review::offline_stats::OfflineStatsCollector,
    chat: crate::replay_chat_capture::Capture,
    vision: crate::replay_vision_actions::Capture,
    frames: Vec<Frame>,
    kills: Vec<(f64, String, Option<String>)>,
    last: Option<i64>,
    start: Option<f64>,
    finished: bool,
}
fn game_clock(ctx: &Context) -> Option<(f64, f64, i64)> {
    let rules = ctx
        .entities()
        .get_by_class_name("CDOTAGamerulesProxy")
        .ok()?;
    let number = |k: &str| n(rules, &format!("m_pGameRules.{k}"));
    let state = number("m_nGameState")? as i64;
    if !(4..=6).contains(&state) {
        return None;
    }
    let start = number("m_flGameStartTime")
        .filter(|v| *v > 0.)
        .or_else(|| {
            (state == 4)
                .then(|| number("m_flStateTransitionTime"))
                .flatten()
        })?;
    let net = ctx.net_tick() as f64 / 30. - number("m_nTotalPausedTicks").unwrap_or(0.) / 30.;
    let end = number("m_flGameEndTime").filter(|v| *v > 0.);
    let time = end.filter(|_| state == 6).unwrap_or(net) - start;
    (-600. ..=MAX_SECONDS as f64)
        .contains(&time)
        .then_some((time, start, state))
}
impl Observer for Capture {
    fn interests(&self) -> Interests {
        Interests::ENTITY_STATE
            | Interests::TICK_END
            | Interests::COMBAT_LOG_ENTRIES
            | Interests::STRING_TABLE_STATE
            | Interests::DOTA_USER_MESSAGE
            | Interests::ENTITY_EVENTS
    }
    fn on_tick_end(&mut self, ctx: &Context) -> ObserverResult {
        if let Some(progress) = &mut self.progress {
            progress.tick(ctx.tick());
        }
        if self.finished || ctx.tick() % 15 != 0 {
            return Ok(());
        }
        let Some((clock, start, state)) = game_clock(ctx) else {
            return Ok(());
        };
        self.start = Some(start);
        self.chat.refresh(ctx);
        self.vision.refresh(ctx, clock);
        let clock = clock.floor() as i64;
        if self.last.is_some_and(|last| last >= clock) {
            if state == 6 {
                self.finished = true;
            }
            return Ok(());
        };
        if let Some(f) = frame(ctx, clock) {
            self.metrics.observe_frame(clock as f64, &f.raw);
            self.frames.push(f);
            self.last = Some(clock);
        }
        if state == 6 {
            self.finished = true;
        }
        Ok(())
    }
    fn on_dota_user_message(
        &mut self,
        ctx: &Context,
        kind: EDotaUserMessages,
        payload: &[u8],
    ) -> ObserverResult {
        self.chat.observe(ctx, kind, payload);
        if let Some((clock, _, state)) = game_clock(ctx) {
            if state != 6 {
                self.vision.order(ctx, kind, payload, clock);
            }
        }
        Ok(())
    }
    fn on_entity(&mut self, ctx: &Context, event: EntityEvents, entity: &Entity) -> ObserverResult {
        if entity.class().name().contains("Ward") {
            if let Some((clock, _, state)) = game_clock(ctx) {
                if state != 6 {
                    self.vision.entity(ctx, event, entity, clock);
                }
            }
        }
        Ok(())
    }
    fn on_combat_log(&mut self, ctx: &Context, entry: &CombatLogEntry) -> ObserverResult {
        if let Some((clock, _, _)) = game_clock(ctx) {
            crate::offline_metrics::observe(&mut self.metrics, clock, entry);
            self.vision.death(clock, entry);
        }
        if entry.r#type() != DotaCombatlogTypes::DotaCombatlogDeath
            || entry.is_target_illusion().unwrap_or(false)
            || !entry.is_target_hero().unwrap_or(false)
        {
            return Ok(());
        }
        let Some((clock, _, _)) = game_clock(ctx) else {
            return Ok(());
        };
        let Some(victim) = entry
            .target_name()
            .ok()
            .and_then(dota_review::hero_identity::hero)
        else {
            return Ok(());
        };
        let killer = entry
            .attacker_name()
            .ok()
            .and_then(dota_review::hero_identity::hero)
            .map(str::to_owned);
        self.kills.push((clock, victim.into(), killer));
        Ok(())
    }
}
fn hero_slot(raw: &Value, hero: &str, team: Option<&str>) -> Option<(String, String, usize)> {
    let short = hero.trim_start_matches("npc_dota_hero_");
    let mut found = None;
    for (t, name) in [(2, "radiant"), (3, "dire")] {
        if team.is_some_and(|x| x != name) {
            continue;
        }
        let key = format!("team{t}");
        for slot in 0..5 {
            let index = format!("player{slot}");
            if raw["hero"][&key][&index]["name"]
                .as_str()
                .is_some_and(|x| x.trim_start_matches("npc_dota_hero_") == short)
            {
                if found.is_some() {
                    return None;
                }
                found = Some((key.clone(), index, (t - 2) * 5 + slot));
            }
        }
    }
    found
}
fn focus(mut raw: Value, hero: &str, team: Option<&str>) -> Option<Value> {
    let (key, slot, _) = hero_slot(&raw, hero, team)?;
    let player = raw["player"][&key][&slot].clone();
    let h = raw["hero"][&key][&slot].clone();
    for (k, v) in player.as_object()? {
        raw["player"][k] = v.clone();
    }
    for (k, v) in h.as_object()? {
        if k != "dk2b_abilities" {
            raw["hero"][k] = v.clone();
        }
    }
    if let Some(abilities) = h["dk2b_abilities"].as_object() {
        raw["abilities"] = json!(abilities);
    }
    Some(raw)
}
fn merge(target: &mut Value, source: &Value) {
    if let Some(obj) = source.as_object() {
        if !target.is_object() {
            *target = json!({});
        }
        for (k, v) in obj {
            merge(&mut target[k], v)
        }
    } else if !source.is_null() {
        *target = source.clone();
    }
}
// Existing GSI ability slot order differs from demo entity slot order: merge by exact name.
fn enrich(target: &mut Value, mut overlay: Value) {
    overlay["dk2b_offline_replay"] = json!(true);
    let abilities = overlay.as_object_mut().and_then(|o| o.remove("abilities"));
    merge(target, &overlay);
    if let Some(abilities) = abilities.and_then(|v| v.as_object().cloned()) {
        if let Some(current) = target["abilities"].as_object_mut() {
            for v in current.values_mut() {
                let name = v["name"].as_str();
                if let Some(src) = abilities.values().find(|a| a["name"].as_str() == name) {
                    merge(v, src)
                }
            }
        }
    }
}
fn build_index(
    frames: &[Frame],
    hero: &str,
    team: Option<&str>,
    events: Vec<(f64, String, Option<String>)>,
    map_version: Option<&Value>,
) -> Result<Index> {
    let first = frames
        .first()
        .context("No complete ten-player snapshots")?
        .clock;
    let last = frames.last().unwrap().clock;
    ensure!(last > 30, "Replay does not contain a completed game");
    let mut index = Index {
        first,
        last,
        ..Default::default()
    };
    let mut activity = dota_review::activity::ActivityState::default();
    let mut deaths = dota_review::deaths::Scan::default();
    let mut buckets = BTreeMap::new();
    let step = ((last - first) / 180).max(15);
    let mut local_deaths = vec![];
    let mut prev_alive = None;
    for f in frames {
        dota_review::replay_tracks::append(&mut index.tracks, f.clock as f64, &f.raw);
        let Some(mut raw) = focus(f.raw.clone(), hero, team) else {
            continue;
        };
        if let Some(version) = map_version {
            raw["dk2b_game_version"] = version.clone();
        }
        let t = f.clock as f64;
        activity.observe(1, t, &raw);
        deaths.observe(1, f.clock * 1000, Some(t), &raw);
        let alive = raw["hero"]["alive"].as_bool();
        if prev_alive == Some(true) && alive == Some(false) {
            local_deaths.push(t)
        }
        if alive.is_some() {
            prev_alive = alive;
        }
        buckets.insert((f.clock - first) / step, dota_review::graph_sample(t, &raw));
    }
    ensure!(
        !buckets.is_empty(),
        "Replay hero does not match the recorded player"
    );
    let last_raw = &frames.last().unwrap().raw;
    let hero_positions: HashMap<_, _> = (0..10)
        .filter_map(|i| {
            let name = last_raw["dk2b_draft"][i.to_string()]["hero"]
                .as_str()?
                .to_owned();
            index.heroes[i] = Some(name.clone());
            Some((name, i as u8))
        })
        .collect();
    for i in 0..10 {
        let p = &last_raw["player"][format!("team{}", i / 5 + 2)][format!("player{}", i % 5)];
        let n = |k: &str| p[k].as_u64();
        index.final_stats[i] = dota_review::scoreboard::FinalPlayerStats {
            kills: n("kills"),
            deaths: n("deaths"),
            assists: n("assists"),
            gpm: n("gpm"),
            xpm: n("xpm"),
            total_gold: n("total_gold"),
            gold_balance: n("gold"),
            observed_clock: Some(last as f64),
            ..Default::default()
        };
    }
    for (clock, victim, killer) in events {
        if let Some(&v) = hero_positions.get(&victim) {
            index.kills.push(dota_review::scoreboard::HeroKill {
                clock,
                killer: killer.as_ref().and_then(|k| hero_positions.get(k)).copied(),
                victim: Some(v),
            });
        }
    }
    index.graphs = buckets.into_values().collect();
    activity.compact_route();
    index.activity = activity.data;
    index.deaths = deaths.result(local_deaths);
    Ok(index)
}
fn parse(
    path: &Path,
    id: u64,
    hero: &str,
    team: Option<&str>,
    map_version: Option<&Value>,
    progress_match: Option<i64>,
) -> Result<(Vec<Frame>, Index)> {
    let mut parser = Parser::from_reader(BufReader::new(fs::File::open(path)?))?;
    let match_id = parser
        .replay_info()
        .game_info
        .as_ref()
        .and_then(|g| g.dota.as_ref())
        .and_then(|g| g.match_id);
    ensure!(
        match_id == Some(id),
        "Replay header match ID does not match filename"
    );
    let participants: Vec<crate::replay_chat_capture::Participant> = parser
        .replay_info()
        .game_info
        .as_ref()
        .and_then(|g| g.dota.as_ref())
        .map(|d| {
            d.player_info
                .iter()
                .map(|p| crate::replay_chat_capture::Participant {
                    hero: p
                        .hero_name
                        .as_deref()
                        .and_then(dota_review::hero_identity::hero)
                        .map(str::to_owned),
                    nickname: p
                        .player_name
                        .as_ref()
                        .and_then(|s| std::str::from_utf8(s).ok())
                        .filter(|s| {
                            !s.trim().is_empty()
                                && s.len() <= dk2b_report_types::ReplayChat::MAX_NAME_BYTES
                        })
                        .map(str::to_owned),
                    team: p
                        .game_team
                        .and_then(|t| u8::try_from(t).ok())
                        .filter(|t| *t == 2 || *t == 3),
                })
                .collect()
        })
        .unwrap_or_default();
    let total = u32::try_from(parser.replay_info().playback_ticks()).unwrap_or_default();
    let observer = parser.register_observer::<Capture>();
    observer.borrow_mut().progress = progress_match.map(|id| ParseProgress::new(id, total));
    observer.borrow_mut().metrics.set_map_version(map_version);
    parser.run_to_end()?;
    if let Some(id) = progress_match {
        publish(id, OfflineReplayStage::Indexing, Some(90));
    }
    let mut capture = observer.borrow_mut();
    let frames = std::mem::take(&mut capture.frames);
    ensure!(
        frames.len() > 30,
        "Replay does not contain sufficient snapshots"
    );
    let mut index = build_index(
        &frames,
        hero,
        team,
        std::mem::take(&mut capture.kills),
        map_version,
    )?;
    if let Some(id) = progress_match {
        publish(id, OfflineReplayStage::Indexing, Some(94));
    }
    let mut stats = std::mem::take(&mut capture.metrics).finish();
    stats.vision_actions = std::mem::take(&mut capture.vision).finish();
    index.offline_stats = Some(stats);
    index.offline_chat =
        Some(std::mem::take(&mut capture.chat).finish(capture.start, &participants));
    ensure!(capture.finished, "Replay did not reach post-game");
    if let Some(id) = progress_match {
        publish(id, OfflineReplayStage::Persisting, Some(96));
    }
    Ok((frames, index))
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: i64,
    modified: i64,
}
fn stamp(path: &Path) -> Result<FileStamp> {
    let m = fs::metadata(path)?;
    Ok(FileStamp {
        len: m.len() as i64,
        modified: m
            .modified()?
            .duration_since(SystemTime::UNIX_EPOCH)?
            .as_millis() as i64,
    })
}
#[derive(Default)]
pub(crate) struct Watcher {
    seen: HashMap<PathBuf, FileStamp>,
}
impl Watcher {
    pub fn scan(&mut self, path: &Path, notify: impl Fn()) -> Result<()> {
        let Some(dota) = crate::platform::dota_dir() else {
            return Ok(());
        };
        let dir = dota.join("game/dota/replays");
        let Ok(entries) = fs::read_dir(dir) else {
            return Ok(());
        };
        let mut db =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.execute_batch("PRAGMA foreign_keys=ON")?;
        super::blocks::install_reader(&db)?;
        let mut present = HashMap::new();
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) != Some("dem") {
                continue;
            }
            let Some(id) = p
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<u64>().ok())
                .filter(|n| *n > 0)
            else {
                continue;
            };
            let Ok(s) = stamp(&p) else { continue };
            if s.len < 1024 {
                continue;
            };
            present.insert(p.clone(), s);
            if self.seen.get(&p) != Some(&s) {
                continue;
            }
            let matches=db.prepare("SELECT id,hero FROM matches WHERE dota_match_id=?1 AND (result IN ('Win','Loss') OR NOT EXISTS(SELECT 1 FROM capture_sessions WHERE match_id=matches.id AND ended_at IS NULL))")?.query_map([id.to_string()],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            for (mid, hero) in matches {
                let status:Option<(i64,i64,i64,String)>=db.query_row("SELECT version,file_size,modified_ms,status FROM match_offline_replay WHERE match_id=?1",[mid],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
                if status.as_ref().is_some_and(|(v, len, mtime, status)| {
                    *v == VERSION
                        && *len == s.len
                        && *mtime == s.modified
                        && (status == "ready" || status == "failed")
                }) {
                    continue;
                }
                let (team,version):(Option<String>,Option<String>)=db.query_row("SELECT json_extract(raw_json,'$.player.team_name'),json_extract(raw_json,'$.dk2b_game_version') FROM gsi_packets_read WHERE match_id=?1 ORDER BY id DESC LIMIT 1",[mid],|r|Ok((r.get(0)?,r.get(1)?))).optional()?.unwrap_or_default();
                let version: Option<Value> = version.and_then(|s| serde_json::from_str(&s).ok());
                db.execute("INSERT INTO match_offline_replay(match_id,version,file_size,modified_ms,status) VALUES(?1,?2,?3,?4,'processing') ON CONFLICT(match_id) DO UPDATE SET version=excluded.version,file_size=excluded.file_size,modified_ms=excluded.modified_ms,status='processing',error=NULL",params![mid,VERSION,s.len,s.modified])?;
                let _progress = ProgressSession::begin(mid);
                notify();
                let result=std::panic::catch_unwind(||parse(&p,id,&hero,team.as_deref(),version.as_ref(),Some(mid))).map_err(|_|anyhow::anyhow!("Replay parser panicked" )).and_then(|r|r).and_then(|(frames,index)|{ensure!(stamp(&p)?==s,"Replay changed during parsing");let mut blocks=Vec::new();for chunk in frames.chunks(buddy_report_blocks::MAX_PACKETS){let rows=chunk.iter().map(serde_json::to_string).collect::<serde_json::Result<Vec<_>>>()?;blocks.push((chunk.first().unwrap().clock,chunk.last().unwrap().clock,buddy_report_blocks::encode(rows.iter().map(String::as_str))?));}publish(mid,OfflineReplayStage::Persisting,Some(98));let tx=db.transaction()?;tx.execute("DELETE FROM match_offline_replay_blocks WHERE match_id=?1",[mid])?;for (first,last,body) in blocks {tx.execute("INSERT INTO match_offline_replay_blocks VALUES(?1,?2,?3,?4)",params![mid,first,last,body])?;}tx.execute("UPDATE match_offline_replay SET status='ready',error=NULL,body=?2 WHERE match_id=?1",params![mid,serde_json::to_string(&index)?])?;publish(mid,OfflineReplayStage::Persisting,Some(99));tx.commit()?;eprintln!("Offline replay {id}: {} snapshots, {}..{}s",frames.len(),index.first,index.last);Ok(())});
                if let Err(e) = result {
                    eprintln!("Offline replay {id}: {e:#}");
                    db.execute("UPDATE match_offline_replay SET status='failed',error=?2 WHERE match_id=?1",params![mid,format!("{e:#}")])?;
                }
                notify();
            }
        }
        self.seen = present;
        Ok(())
    }
}
pub(crate) fn status(db: &Connection, id: i64) -> Result<OfflineReplayStatus> {
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='match_offline_replay')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        return Ok(Default::default());
    }
    let s: Option<String> = db
        .query_row(
            "SELECT status FROM match_offline_replay WHERE match_id=?1 AND version=?2",
            params![id, VERSION],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match s.as_deref() {
        Some("processing" | "queued") => OfflineReplayStatus::Processing,
        Some("ready") => OfflineReplayStatus::Ready,
        Some("failed") => OfflineReplayStatus::Failed,
        _ => Default::default(),
    })
}
pub(crate) fn reset(db: &Connection, id: i64) -> Result<()> {
    db.execute(
        "DELETE FROM match_offline_replay WHERE match_id=?1 AND status='failed'",
        [id],
    )?;
    Ok(())
}
pub(crate) fn apply(db: &Connection, detail: &mut MatchDetail) -> Result<()> {
    let id = detail.summary.id;
    detail.summary.offline_replay = status(db, id)?;
    detail.summary.offline_replay_progress = progress(id, detail.summary.offline_replay);
    if detail.summary.offline_replay != OfflineReplayStatus::Ready {
        return Ok(());
    }
    let body: String = db.query_row(
        "SELECT body FROM match_offline_replay WHERE match_id=?1",
        [id],
        |r| r.get(0),
    )?;
    let index: Index = serde_json::from_str(&body)?;
    detail.offline_stats = index.offline_stats.clone();
    detail.offline_chat = index.offline_chat.clone();
    let time = detail
        .requested_clock
        .or(detail.clock)
        .unwrap_or(index.last as f64);
    if time >= index.first as f64 && time <= index.last as f64 + 2. {
        let blob:Option<Vec<u8>>=db.query_row("SELECT body FROM match_offline_replay_blocks WHERE match_id=?1 AND first_clock<=?2 ORDER BY first_clock DESC LIMIT 1",params![id,time],|r|r.get(0)).optional()?;
        if let Some(blob) = blob {
            let frames = buddy_report_blocks::decode(&blob)?;
            let selected = frames
                .iter()
                .filter_map(|s| serde_json::from_str::<Frame>(s).ok())
                .filter(|f| f.clock as f64 <= time)
                .last();
            if let Some(frame) = selected.filter(|f| time - f.clock as f64 <= 3.) {
                let team = detail.latest["player"]["team_name"].as_str();
                if let Some(patch) = focus(frame.raw, &detail.summary.hero, team) {
                    enrich(&mut detail.latest, patch)
                }
            }
        }
    }
    dota_review::replay_tracks::apply_recent(&mut detail.latest, &index.tracks, Some(time));
    // Retain original recommendations, item sightings and mobility where replay inventory was not decoded.
    let activity = &mut detail.activity;
    if !index.activity.route.is_empty() {
        activity.route = index.activity.route;
        if index
            .activity
            .zones
            .iter()
            .any(|z| z.zone != "unclassified")
            || !activity.zones.iter().any(|z| z.zone != "unclassified")
        {
            activity.zones = index.activity.zones;
            activity.zone_history = index.activity.zone_history;
        }
        activity.presence = index.activity.presence;
        activity.presence_truncated = index.activity.presence_truncated;
    }
    // Fill/override only actual replay fields; preserve GSI-only observations.
    let mut g: Vec<_> = detail
        .graphs
        .iter()
        .filter(|p| p.clock < index.first as f64 || p.clock > index.last as f64)
        .cloned()
        .collect();
    for p in index.graphs {
        let mut v = detail
            .graphs
            .iter()
            .min_by(|a, b| {
                (a.clock - p.clock)
                    .abs()
                    .total_cmp(&(b.clock - p.clock).abs())
            })
            .filter(|x| (x.clock - p.clock).abs() < 4.)
            .map(serde_json::to_value)
            .transpose()?
            .unwrap_or_else(|| json!({}));
        merge(&mut v, &serde_json::to_value(&p)?);
        g.push(serde_json::from_value(v)?);
    }
    g.sort_by(|a, b| a.clock.total_cmp(&b.clock));
    detail.graphs = g;
    for old in &mut detail.death_analytics.deaths {
        if let Some(new) = index
            .deaths
            .deaths
            .iter()
            .min_by(|a, b| {
                (a.clock - old.clock)
                    .abs()
                    .total_cmp(&(b.clock - old.clock).abs())
            })
            .filter(|d| (d.clock - old.clock).abs() <= 3.)
        {
            if new.gold.is_some() {
                old.gold = new.gold;
            }
            if new.x.is_some() && new.y.is_some() {
                old.x = new.x;
                old.y = new.y;
            }
            for spell in &mut old.spells {
                if let Some(source) = new
                    .spells
                    .iter()
                    .find(|s| s.name == spell.name)
                    .filter(|s| s.status != dota_review::deaths::DeathSpellStatus::Unknown)
                {
                    *spell = source.clone();
                }
            }
        }
    }
    for i in 0..10 {
        if detail.combat.heroes[i]
            .as_ref()
            .is_none_or(|a| index.heroes[i].as_ref() == Some(a))
        {
            detail.combat.heroes[i] = index.heroes[i]
                .clone()
                .or_else(|| detail.combat.heroes[i].clone());
            let mut v = serde_json::to_value(&detail.combat.final_stats[i])?;
            merge(&mut v, &serde_json::to_value(&index.final_stats[i])?);
            detail.combat.final_stats[i] = serde_json::from_value(v)?;
        }
    }
    if index.kills.len() >= detail.combat.kills.len() {
        detail.combat.kills = index.kills;
    }
    Ok(())
}

pub(crate) struct ExportReplay {
    frames: Vec<Frame>,
    index: Index,
}
impl ExportReplay {
    pub(crate) fn tracks(&self) -> &dota_review::replay_tracks::Tracks {
        &self.index.tracks
    }
    pub(crate) fn chat(&self) -> Option<&dk2b_report_types::ReplayChat> {
        self.index.offline_chat.as_ref()
    }
    pub(crate) fn stats(&self) -> Option<&dota_review::offline_stats::OfflineStats> {
        self.index.offline_stats.as_ref()
    }
    pub(crate) fn load(db: &Connection, id: i64) -> Result<Option<Self>> {
        if status(db, id)? != OfflineReplayStatus::Ready {
            return Ok(None);
        }
        let index = serde_json::from_str(&db.query_row(
            "SELECT body FROM match_offline_replay WHERE match_id=?1",
            [id],
            |r| r.get::<_, String>(0),
        )?)?;
        let mut frames = Vec::new();
        let mut q = db.prepare(
            "SELECT body FROM match_offline_replay_blocks WHERE match_id=?1 ORDER BY first_clock",
        )?;
        for blob in q.query_map([id], |r| r.get::<_, Vec<u8>>(0))? {
            for row in buddy_report_blocks::decode(&blob?)? {
                frames.push(serde_json::from_str(&row)?);
            }
        }
        Ok(Some(Self { frames, index }))
    }
    pub(crate) fn enrich(&self, raw: &mut Value, clock: Option<f64>, hero: &str) {
        let Some(t) = clock.filter(|t| t.is_finite()) else {
            return;
        };
        let idx = self.frames.partition_point(|f| f.clock as f64 <= t);
        if let Some(f) = idx
            .checked_sub(1)
            .and_then(|i| self.frames.get(i))
            .filter(|f| t - f.clock as f64 <= 3.)
        {
            let team = raw["player"]["team_name"].as_str();
            if let Some(patch) = focus(f.raw.clone(), hero, team) {
                enrich(raw, patch)
            }
        }
    }
    pub(crate) fn combat(&self, c: &mut crate::model::CombatHistory) {
        for i in 0..10 {
            if c.heroes[i]
                .as_ref()
                .is_none_or(|h| self.index.heroes[i].as_ref() == Some(h))
            {
                c.heroes[i] = self.index.heroes[i].clone().or_else(|| c.heroes[i].clone());
                c.final_stats[i] = self.index.final_stats[i].clone();
            }
        }
        if self.index.kills.len() >= c.kills.len() {
            c.kills = self.index.kills.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_progress_is_monotonic_and_never_reaches_ready_early() {
        assert_eq!(tick_percentage(0, 1000), Some(0));
        assert_eq!(tick_percentage(500, 1000), Some(45));
        assert_eq!(tick_percentage(1001, 1000), Some(89));
        assert_eq!(tick_percentage(12, 0), None);
        let id = 987654321;
        {
            let _session = ProgressSession::begin(id);
            publish(id, OfflineReplayStage::Parsing, Some(25));
            publish(id, OfflineReplayStage::Parsing, Some(5));
            assert_eq!(
                progress(id, OfflineReplayStatus::Processing)
                    .unwrap()
                    .percent,
                Some(25)
            );
            assert!(progress(id + 1, OfflineReplayStatus::Processing).is_none());
            publish(id, OfflineReplayStage::Indexing, Some(90));
            publish(id, OfflineReplayStage::Persisting, Some(99));
            assert_eq!(
                progress(id, OfflineReplayStatus::Processing)
                    .unwrap()
                    .percent,
                Some(99)
            );
            assert!(progress(id, OfflineReplayStatus::Ready).is_none());
        }
        assert!(progress(id, OfflineReplayStatus::Processing).is_none());
    }
    #[test]
    #[ignore = "requires a locally downloaded Dota replay"]
    fn offline_replay_real() -> Result<()> {
        let path = PathBuf::from(std::env::var("DOKA_TEST_REPLAY")?);
        let id = path.file_stem().unwrap().to_str().unwrap().parse()?;
        let (frames, index) = parse(
            &path,
            id,
            "witch_doctor",
            Some("radiant"),
            Some(&json!({"client":"7052","server":"7052","revision":"11365878"})),
            None,
        )?;
        eprintln!(
            "Parsed {} frames, clock {}..{}, {} kills, {} route points, stats {:?}",
            frames.len(),
            index.first,
            index.last,
            index.kills.len(),
            index.activity.route.len(),
            index
                .final_stats
                .iter()
                .map(|p| (p.kills, p.deaths, p.assists))
                .collect::<Vec<_>>()
        );
        assert!(
            index
                .final_stats
                .iter()
                .all(|p| p.kills.is_some() && p.deaths.is_some() && p.assists.is_some())
        );
        assert!(index.graphs.iter().any(|g| g.team_gold_lead.is_some()));
        assert!(!index.activity.route.is_empty());
        assert!(
            index
                .activity
                .zones
                .iter()
                .any(|z| z.zone != "unclassified")
        );
        let stats = index.offline_stats.as_ref().unwrap();
        eprintln!(
            "Vision wards {:?}, orders {:?}",
            stats
                .vision_actions
                .wards
                .iter()
                .take(3)
                .collect::<Vec<_>>(),
            stats
                .vision_actions
                .players
                .iter()
                .map(|(id, p)| (id, p.orders.values().sum::<u64>()))
                .collect::<Vec<_>>()
        );
        eprintln!(
            "Vision totals {} observer {} sentry, owners {}; advanced gold {:?}, XP {:?}, purchases {}, kills {}, fights {}",
            stats
                .vision_actions
                .wards
                .iter()
                .filter(|w| !w.sentry)
                .count(),
            stats
                .vision_actions
                .wards
                .iter()
                .filter(|w| w.sentry)
                .count(),
            stats
                .vision_actions
                .wards
                .iter()
                .filter(|w| w.owner.is_some())
                .count(),
            stats.advanced.income,
            stats.advanced.experience,
            stats.advanced.purchases.iter().map(Vec::len).sum::<usize>(),
            stats.advanced.kills.iter().flatten().sum::<u32>(),
            stats.advanced.fights.len()
        );
        eprintln!(
            "Offline metrics evidence: {:?}; hero damage, heal, stun, item/purchase counts: {:?}",
            stats.evidence,
            stats
                .players
                .iter()
                .map(|p| (
                    p.hero_damage,
                    p.hero_healing,
                    p.logged_stun_seconds,
                    p.ability_casts.values().sum::<u64>(),
                    p.purchases.values().sum::<u64>()
                ))
                .collect::<Vec<_>>()
        );
        let chat = index
            .offline_chat
            .as_ref()
            .expect("replay chat was captured");
        assert!(chat.validate());
        let wheel = chat
            .messages
            .iter()
            .filter(|m| m.channel == dk2b_report_types::ReplayChatChannel::Wheel)
            .count();
        eprintln!(
            "Replay chat: {} total; {} wheels; wheel IDs {:?}",
            chat.messages.len(),
            wheel,
            chat.messages
                .iter()
                .filter_map(|m| m.wheel_id)
                .collect::<Vec<_>>()
        );
        eprintln!(
            "Witch Doctor stun_sources: {:?}",
            stats
                .players
                .iter()
                .find(|p| p.hero.as_deref() == Some("witch_doctor"))
                .map(|p| &p.stun_sources)
        );
        if id == 9167541067 {
            for (phrase, expected) in [("ez sniper", 26 * 60 + 36), ("gg", 26 * 60 + 38)] {
                let candidates = chat
                    .messages
                    .iter()
                    .filter(|m| m.text.as_deref().is_some_and(|s| s.trim() == phrase))
                    .collect::<Vec<_>>();
                eprintln!(
                    "Exact user-provided phrase {phrase:?}: time/hero/team/name-present/channel {:?}",
                    candidates
                        .iter()
                        .map(|m| (
                            m.clock,
                            m.hero.as_deref(),
                            m.team,
                            m.nickname.is_some(),
                            m.channel
                        ))
                        .collect::<Vec<_>>()
                );
                assert!(
                    candidates.iter().any(|m| m
                        .clock
                        .is_some_and(|t| (t.floor() as i32 - expected).abs() <= 1)
                        && m.hero.is_some()
                        && m.nickname.is_some()),
                    "Missing expected replay chat phrase {phrase}"
                );
            }
            assert!(wheel > 0, "No Chat Wheel records decoded");
        }
        assert!(stats.has_data());
        assert!(stats.evidence.hero_damage);
        assert!(stats.players.iter().any(|p| !p.ability_casts.is_empty()));
        assert!(index.tracks.iter().all(|track| !track.is_empty()));
        Ok(())
    }
    #[test]
    fn replay_chat_report_export_respects_existing_privacy_switch() -> Result<()> {
        use dk2b_report_types::{ReplayChat, ReplayChatChannel, ReplayChatMessage};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("matches.sqlite3");
        let mut store = crate::store::Store::open(&path)?;
        let id=store.append(&json!({"map":{"matchid":"42","clock_time":80,"name":"start","game_state":"DOTA_GAMERULES_STATE_GAME_IN_PROGRESS"},"hero":{"name":"sniper","alive":true},"player":{"steamid":"100","team_name":"radiant","gold":10}}),1000)?;
        let anchor = store.detail(id)?.packet_id;
        let chat = ReplayChat {
            messages: vec![ReplayChatMessage {
                clock: Some(83.),
                player_id: Some(1),
                nickname: Some("Fixture player".into()),
                hero: Some("sniper".into()),
                team: Some(2),
                channel: ReplayChatChannel::All,
                text: Some("fixture-match-chat-secret".into()),
                wheel_id: None,
                wheel_hero: None,
                emoticon_id: None,
            }],
            truncated: false,
        };
        let index = Index {
            offline_chat: Some(chat),
            ..Default::default()
        };
        store.connection().execute("INSERT INTO match_offline_replay(match_id,version,file_size,modified_ms,status,body) VALUES(?1,?2,1,0,'ready',?3)",params![id,VERSION,serde_json::to_string(&index)?])?;
        let cursor = crate::model::ReviewCursor {
            packet_id: anchor,
            requested_clock: Some(80.),
        };
        let report_id = uuid::Uuid::new_v4().to_string();
        let included =
            crate::report_export::export(&path, id, cursor, &report_id, "fixture", true)?;
        assert!(serde_json::to_string(&included)?.contains("fixture-match-chat-secret"));
        let omitted =
            crate::report_export::export(&path, id, cursor, &report_id, "fixture", false)?;
        assert!(omitted.timeline["offline_chat"].is_null());
        assert!(!serde_json::to_string(&omitted)?.contains("fixture-match-chat-secret"));
        let mut invalid = omitted;
        invalid.timeline["offline_chat"] = included.timeline["offline_chat"].clone();
        assert!(invalid.validate().is_err());
        Ok(())
    }
}
