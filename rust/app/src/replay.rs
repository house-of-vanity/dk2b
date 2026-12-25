//! As-of review of the observed overlay, with an independent sandbox for manual AI analysis.
use crate::{
    ai::AiService,
    model::{AiConfig, OverlayPlan, ReviewCursor},
    overlay_coach::{Coach, Work},
    overlay_metrics::{FarmPace, FarmTracker, PlayerMetrics, PlayerTracker},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{path::Path, sync::Mutex};

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ReplayData {
    pub farm: FarmPace,
    pub metrics: PlayerMetrics,
    pub recorded: Option<OverlayPlan>,
    pub simulated: Option<OverlayPlan>,
}

/// Actual recorded recommendation revisions, not replay simulations or regenerated advice.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecommendationHistory {
    pub entries: Vec<RecommendationRevision>,
    pub omitted: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecommendationRevision {
    pub id: i64,
    pub packet_id: i64,
    pub clock: Option<f64>,
    pub intent: String,
    pub purchases: Vec<crate::model::PurchaseOption>,
}

#[derive(Default)]
pub(crate) struct RecommendationCache(Option<(i64, i64, i64, RecommendationHistory)>);

impl RecommendationCache {
    pub(crate) fn read(&mut self, db: &Connection, match_id: i64) -> Result<RecommendationHistory> {
        let (count, latest): (i64, i64) = db
            .prepare_cached(
                "SELECT count(*),coalesce(max(id),0) FROM recorded_overlay_plans WHERE match_id=?1",
            )?
            .query_row([match_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        if let Some((id, old_count, last, value)) = &self.0
            && (*id, *old_count, *last) == (match_id, count, latest)
        {
            return Ok(value.clone());
        }
        let mut stmt = db.prepare_cached(
            "SELECT id,packet_id,game_clock,plan FROM recorded_overlay_plans WHERE match_id=?1 ORDER BY id"
        )?;
        let mut rows = stmt.query([match_id])?;
        let mut value = RecommendationHistory::default();
        let mut previous = (String::new(), Vec::<crate::model::PurchaseOption>::new());
        while let Some(row) = rows.next()? {
            let plan = row
                .get::<_, Option<String>>(3)?
                .map(|s| serde_json::from_str::<OverlayPlan>(&s))
                .transpose()?;
            let next = plan
                .map(|p| (p.selected_intent, p.purchases))
                .unwrap_or_default();
            if next == previous || (next.1.is_empty() && previous.1.is_empty()) {
                previous = next;
                continue;
            }
            let clock = row.get::<_, Option<f64>>(2)?.filter(|t| t.is_finite());
            value.entries.push(RecommendationRevision {
                id: row.get(0)?,
                packet_id: row.get(1)?,
                clock,
                intent: next.0.clone(),
                purchases: next.1.clone(),
            });
            previous = next;
        }
        const LIMIT: usize = 512;
        value.omitted = value.entries.len().saturating_sub(LIMIT);
        if value.omitted > 0 {
            value.entries.drain(..value.omitted);
        }
        self.0 = Some((match_id, count, latest, value.clone()));
        Ok(value)
    }
}
pub fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS recorded_overlay_plans (
        id INTEGER PRIMARY KEY, match_id INTEGER NOT NULL REFERENCES matches(id),
        packet_id INTEGER NOT NULL REFERENCES gsi_packets(id), game_clock REAL,
        applied_ms INTEGER NOT NULL, plan TEXT
    );
    CREATE INDEX IF NOT EXISTS recorded_plan_at ON recorded_overlay_plans(match_id,packet_id DESC,id DESC);
    CREATE TABLE IF NOT EXISTS replay_simulations (
        id INTEGER PRIMARY KEY, request_id TEXT UNIQUE NOT NULL, match_id INTEGER NOT NULL REFERENCES matches(id),
        packet_id INTEGER NOT NULL REFERENCES gsi_packets(id), game_clock REAL, requested_clock REAL,
        created_ms INTEGER NOT NULL, plan TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS simulations_at ON replay_simulations(match_id,packet_id,game_clock,id DESC);
    UPDATE replay_simulations SET plan=json_set(plan,'$.generating',json('false'),'$.error','The agent stopped before the simulation finished. Try again.')
        WHERE json_extract(plan,'$.generating')=1;")?;
    Ok(())
}

/// The live model may take minutes. Anchor its response to the latest packet at
/// application time, rather than backdating it to the question that started the job.
pub fn record_visible(db: &Connection, match_id: i64, plan: Option<&OverlayPlan>) -> Result<()> {
    let plan = plan.map(serde_json::to_string).transpose()?;
    db.prepare_cached(
        "INSERT INTO recorded_overlay_plans(match_id,packet_id,game_clock,applied_ms,plan)
        SELECT match_id,id,game_clock,?2,?3 FROM (SELECT match_id,id,game_clock FROM gsi_packets
        WHERE match_id=?1 ORDER BY id DESC LIMIT 1) WHERE (SELECT plan FROM recorded_overlay_plans
        WHERE match_id=?1 ORDER BY packet_id DESC,id DESC LIMIT 1) IS NOT ?3",
    )?
    .execute(params![match_id, crate::model::now_ms(), plan])?;
    Ok(())
}

fn recorded_at(
    db: &Connection,
    id: i64,
    packet: i64,
    clock: Option<f64>,
) -> Result<Option<OverlayPlan>> {
    let value: Option<String> = db
        .prepare_cached(
            "SELECT plan FROM recorded_overlay_plans WHERE
        match_id=?1 AND packet_id<=?2 AND (?3 IS NULL OR game_clock IS NULL OR game_clock<=?3)
        ORDER BY packet_id DESC,id DESC LIMIT 1",
        )?
        .query_row(params![id, packet, clock], |r| r.get(0))
        .optional()?
        .flatten();
    Ok(value.map(|s| serde_json::from_str(&s)).transpose()?)
}

fn simulated_at(
    db: &Connection,
    id: i64,
    packet: i64,
    clock: Option<f64>,
) -> Result<Option<OverlayPlan>> {
    let value = db
        .prepare_cached(
            "SELECT plan FROM replay_simulations WHERE match_id=?1
        AND packet_id=?2 AND game_clock IS ?3 ORDER BY id DESC LIMIT 1",
        )?
        .query_row(params![id, packet, clock], |r| r.get::<_, String>(0))
        .optional()?;
    Ok(value.map(|s| serde_json::from_str(&s)).transpose()?)
}

pub fn run_status(db: &Connection, request_id: &str) -> Result<Option<crate::model::ReplayRun>> {
    let row=db.prepare_cached("SELECT match_id,packet_id,requested_clock,plan FROM replay_simulations WHERE request_id=?1")?
        .query_row([request_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get::<_,String>(3)?))).optional()?;
    row.map(|(match_id, packet_id, requested_clock, raw)| {
        let plan: OverlayPlan = serde_json::from_str(&raw)?;
        Ok(crate::model::ReplayRun {
            request_id: request_id.into(),
            match_id,
            cursor: ReviewCursor {
                packet_id,
                requested_clock,
            },
            pending: plan.generating,
            error: plan.error.clone(),
            plan: Some(plan),
        })
    })
    .transpose()
}

type Trail = (FarmPace, PlayerMetrics);
#[derive(Default)]
pub struct TimelineCache(Option<(i64, Trail)>);

impl TimelineCache {
    pub fn review(
        &mut self,
        db: &Connection,
        id: i64,
        packet: i64,
        observed: Option<f64>,
        cursor: Option<f64>,
    ) -> Result<ReplayData> {
        let (farm, metrics) = match self.0.as_ref().filter(|(key, _)| *key == packet) {
            Some((_, trail)) => trail.clone(),
            None => {
                let trail = trail(db, id, packet, observed)?;
                self.0 = Some((packet, trail.clone()));
                trail
            }
        };
        Ok(ReplayData {
            farm,
            metrics,
            recorded: recorded_at(db, id, packet, cursor)?,
            simulated: simulated_at(db, id, packet, cursor)?,
        })
    }
}

pub(crate) fn trail(db: &Connection, id: i64, packet: i64, clock: Option<f64>) -> Result<Trail> {
    // Feed the same ordered observations as the live tracker, including casts
    // or heals between two packets in the same game second and missing-clock
    // resets. Only intervals observed up to the selected packet contribute.
    let mut q = db.prepare_cached(
        "WITH anchor AS (SELECT session_id FROM gsi_packets WHERE id=?2)
         SELECT json_object('map',json_object('clock_time',p.game_clock),
                            'hero',json_extract(p.raw_json,'$.hero'),'player',json_extract(p.raw_json,'$.player'))
         FROM gsi_packets p WHERE p.match_id=?1 AND p.session_id=(SELECT session_id FROM anchor)
             AND p.id BETWEEN COALESCE((SELECT MIN(id) FROM gsi_packets WHERE match_id=?1
                AND session_id=(SELECT session_id FROM anchor) AND id<=?2
                AND game_clock BETWEEN ?3 AND ?4),?2) AND ?2 ORDER BY p.id",
    )?;
    let mut rows = q.query(params![id, packet, clock.map(|c| c.floor() - 180.), clock])?;
    let mut farm = FarmTracker::default();
    let mut tracker = PlayerTracker::default();
    let mut metrics = PlayerMetrics::default();
    while let Some(row) = rows.next()? {
        let raw: Value = serde_json::from_str(row.get_ref(0)?.as_str()?)?;
        farm.observe(id, &raw);
        metrics = tracker.observe(id, &raw);
    }
    Ok((farm.pace(), metrics))
}

pub struct Simulation {
    request: String,
    packet: Value,
    work: Work,
    // The same planner used live sees only this run's private database.
    // No disk connection or recording lock is held during the AI call.
    scratch: Mutex<(Connection, Coach)>,
}

impl Simulation {
    pub fn prepare(
        db: &Connection,
        id: i64,
        cursor: ReviewCursor,
        knowledge: &Path,
        config: &AiConfig,
        request_id: &str,
    ) -> Result<Option<Self>> {
        ensure!(
            uuid::Uuid::parse_str(request_id).is_ok(),
            "Invalid simulation request ID"
        );
        ensure!(
            cursor.requested_clock.is_none_or(f64::is_finite),
            "Invalid simulation game clock"
        );
        let (raw, observed, received): (String, Option<f64>, i64) = db
            .query_row(
                "SELECT raw_json,game_clock,received_at FROM gsi_packets
            WHERE match_id=?1 AND id=?2",
                params![id, cursor.packet_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
            .context("Selected packet does not belong to this match")?;
        let clock = cursor.requested_clock.or(observed);
        ensure!(
            cursor
                .requested_clock
                .zip(observed)
                .is_none_or(|(wanted, actual)| actual <= wanted),
            "Selected snapshot falls after the requested time"
        );
        if let Some(previous) = db
            .query_row(
                "SELECT match_id,packet_id,game_clock FROM replay_simulations WHERE request_id=?1",
                [request_id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<f64>>(2)?,
                    ))
                },
            )
            .optional()?
        {
            ensure!(
                previous == (id, cursor.packet_id, clock),
                "Simulation request ID already belongs to another cursor"
            );
            return Ok(None);
        }
        ensure!(config.enabled, "Enable AI in Settings first");
        let packet = serde_json::from_str(&raw)?;
        let scratch = Connection::open_in_memory()?;
        scratch.execute_batch(
            "PRAGMA foreign_keys=ON;CREATE TABLE matches(id INTEGER PRIMARY KEY);",
        )?;
        scratch.execute("INSERT INTO matches VALUES(?1)", [id])?;
        crate::observed_enemies::initialize(&scratch)?;
        crate::overlay_coach::initialize(&scratch)?;
        if let Some(reference) = crate::game_reference::read(db, id)? {
            crate::game_reference::save(&scratch, id, &reference)?;
        }
        crate::observed_enemies::seed_prefix(db, &scratch, id, cursor.packet_id, clock)?;
        if let Some(plan) = recorded_at(db, id, cursor.packet_id, clock)? {
            // A manual analysis starts fresh every time. The recorded direction
            // and combo are the player's known choices. Historical suggestions
            // and prior simulations are not observations of the player's build.
            let direction: Vec<_> = plan
                .intents
                .into_iter()
                .filter(|branch| branch.id == plan.selected_intent && branch.purpose.is_some())
                .map(|mut branch| {
                    branch.purchases.clear();
                    branch
                })
                .collect();
            scratch.execute(
                "INSERT INTO overlay_plans(match_id,hero,combo,intents,selected_intent)
                VALUES(?1,?2,?3,?4,?5)",
                params![
                    id,
                    plan.hero,
                    (!plan.combo.is_empty())
                        .then(|| serde_json::to_string(&plan.combo))
                        .transpose()?,
                    serde_json::to_string(&direction)?,
                    plan.selected_intent
                ],
            )?;
        }
        let mut coach = Coach::new(knowledge);
        coach.set_metrics(trail(db, id, cursor.packet_id, observed)?.1);
        if let Some(at) = observed {
            coach.set_teammates(crate::team_state::history_known_at(
                db,
                id,
                Some(at),
                received,
            )?);
        }
        let work = coach.prepare_replay(&scratch, id, &packet, config)?;
        let pending = coach.plan.as_ref().context("No replay plan")?;
        let rows=db.execute("INSERT INTO replay_simulations(request_id,match_id,packet_id,game_clock,created_ms,plan,requested_clock)
            VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(request_id) DO NOTHING",params![request_id,id,cursor.packet_id,
                clock,crate::model::now_ms(),serde_json::to_string(pending)?,cursor.requested_clock])?;
        Ok((rows > 0).then(|| Self {
            request: request_id.into(),
            packet,
            work,
            scratch: Mutex::new((scratch, coach)),
        }))
    }

    pub async fn generate(&self, ai: &AiService, knowledge: &Path) -> Result<OverlayPlan> {
        let result = self.work.generate(ai, knowledge).await;
        let mut scratch = self
            .scratch
            .lock()
            .map_err(|_| anyhow::anyhow!("Replay worker lock poisoned"))?;
        let (db, coach) = &mut *scratch;
        coach.complete(db, &self.work, &self.packet, result)?;
        coach.plan.clone().context("Simulation produced no overlay")
    }

    pub fn finish(&self, db: &Connection, result: Result<OverlayPlan>) -> Result<()> {
        match result {
            Ok(plan) => {
                db.execute(
                    "UPDATE replay_simulations SET plan=?1 WHERE request_id=?2",
                    params![serde_json::to_string(&plan)?, self.request],
                )?;
            }
            Err(e) => {
                db.execute("UPDATE replay_simulations SET plan=json_set(plan,'$.generating',json('false'),'$.error',?1)
                WHERE request_id=?2",params![format!("{e:#}").chars().take(450).collect::<String>(),self.request])?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
