mod reports;
mod simulation;
mod socket_push;
mod team;

use crate::{
    config::{self, Config},
    model::*,
    platform,
    store::{self, Store},
};
use anyhow::{Context, Result};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, Path, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

struct Inner {
    shop_visible: bool,
    reference_match: Option<i64>,
    game_version: dk2b_dota_assets::reference::GameVersion,
    team: team::LiveTeam,
    live_updates: tokio::sync::watch::Sender<Option<Arc<LiveUpdate>>>,
    metrics: crate::overlay_metrics::PlayerMetrics,
    tracker: crate::overlay_metrics::PlayerTracker,
    round: crate::overlay_metrics::round::Tracker,
    last_recorded_plan: Option<(i64, Option<OverlayPlan>)>,
    store: Store,
    coach: crate::overlay_coach::Coach,
    farm: crate::overlay_metrics::FarmTracker,
    config: Config,
    health: Health,
    live: Option<Value>,
    item_prices: Arc<Value>,
    live_match_id: Option<i64>,
}

impl Inner {
    fn pause_stats(&self) -> Option<crate::overlay_metrics::round::Summary> {
        self.live
            .as_ref()
            .filter(|raw| raw["map"]["paused"] == true)
            .map(|_| self.round.summary.clone())
    }

    fn record_plan(&mut self) {
        let Some(id) = self.live_match_id else {
            self.last_recorded_plan = None;
            return;
        };
        let current = &self.coach.plan;
        if self
            .last_recorded_plan
            .as_ref()
            .is_some_and(|(old_id, old)| *old_id == id && old == current)
        {
            return;
        }
        match crate::replay::record_visible(self.store.connection(), id, current.as_ref()) {
            Ok(()) => self.last_recorded_plan = Some((id, current.clone())),
            Err(error) => {
                self.health.message = format!("Overlay history write failed: {error:#}");
                eprintln!("{}", self.health.message);
            }
        }
    }

    fn share_local(&self, party: &crate::party::Party) {
        let frame = self
            .live
            .as_ref()
            .and_then(crate::team_state::TeamFrame::from_gsi)
            .filter(|_| self.live_match_id.is_some())
            .map(|mut f| {
                if let Some(plan) = &self.coach.plan {
                    f.set_build_intent(&plan.selected_intent);
                }
                let combo = self
                    .coach
                    .plan
                    .as_ref()
                    .map_or(&[][..], |p| p.combo.as_slice());
                f.set_readiness(combo, &self.metrics);
                f
            });
        self.team.set_local(self.live_match_id.zip(frame.clone()));
        let age_ms = now_ms()
            .saturating_sub(self.health.last_received.unwrap_or_default())
            .max(0);
        let mut game = frame.as_ref().map(crate::model::NetworkGame::from_frame);
        if let Some(game) = &mut game {
            game.mode = self
                .live
                .as_ref()
                .and_then(|v| v["map"]["game_mode"].as_i64())
                .map(|mode| match mode {
                    1 => "All Pick".into(),
                    2 => "Captains Mode".into(),
                    3 => "Random Draft".into(),
                    4 => "Single Draft".into(),
                    22 => "Ranked All Pick".into(),
                    23 => "Turbo".into(),
                    other => format!("Mode {other}"),
                })
                .unwrap_or_default();
        }
        party.set_local_game(frame, std::time::Duration::from_millis(age_ms as u64), game);
        if self.live_updates.receiver_count() > 0 {
            self.live_updates.send_replace(Some(Arc::new(LiveUpdate {
                pause_stats: self.pause_stats(),
                match_id: self.live_match_id,
                last_received: self.health.last_received,
                live: self
                    .live
                    .clone()
                    .map(|v| crate::presentation::enrich(v, &self.item_prices)),
                metrics: self.metrics.clone(),
                farm: self.farm.pace(),
                plan: self.coach.plan.clone(),
            })));
        }
    }

    fn plan_work(&mut self, manual: bool) -> Result<Option<crate::overlay_coach::Work>> {
        if !self.shop_visible && !manual {
            return Ok(None);
        }
        let (Some(id), Some(packet)) = (self.live_match_id, self.live.as_ref()) else {
            anyhow::ensure!(!manual, "No current recorded match");
            return Ok(None);
        };
        self.coach.set_teammates(self.team.members(Some(id)));
        self.coach.set_metrics(self.metrics.clone());
        self.coach.set_language(self.config.language);
        self.coach
            .prepare(self.store.connection(), id, packet, &self.config.ai, manual)
    }
}

#[derive(Clone)]
struct AppState {
    reports: reports::Reports,
    inner: Arc<Mutex<Inner>>,
    archive: Arc<tokio::sync::Mutex<Store>>,
    queue: Arc<Semaphore>,
    stop: CancellationToken,
    dir: PathBuf,
    own_account: Option<String>,
    assets: Arc<crate::assets::Assets>,
    ai: Arc<crate::ai::AiService>,
    party: crate::party::Party,
    team: team::LiveTeam,
    live_updates: tokio::sync::watch::Sender<Option<Arc<LiveUpdate>>>,
    simulations: simulation::Simulations,
    review_requested: Arc<Mutex<Option<i64>>>,
    review_wake: Arc<tokio::sync::Notify>,
    review_updates: tokio::sync::watch::Sender<u64>,
}

async fn icon(
    State(state): State<AppState>,
    Path((kind, name)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let token = match state.token().await {
        Ok(t) => t,
        Err(e) => return failure(e),
    };
    if !authorized(&headers, &token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if !crate::assets::valid(&kind, &name) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match state.assets.get(&kind, &name).await {
        Ok(bytes) => (
            [
                ("content-type", "image/png"),
                ("cache-control", "private, max-age=86400"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "Icon unavailable").into_response(),
    }
}

impl AppState {
    async fn ensure_reference(&self) {
        let capture = self
            .blocking(|s| {
                let Some(id) = s.live_match_id else {
                    return Ok(None);
                };
                if s.reference_match == Some(id) {
                    return Ok(None);
                }
                let Some(raw) = s.live.as_ref() else {
                    return Ok(None);
                };
                let version = crate::game_reference::version(raw);
                let hero = raw["hero"]["name"]
                    .as_str()
                    .unwrap_or("")
                    .trim_start_matches("npc_dota_hero_")
                    .to_owned();
                let existing = crate::game_reference::read(s.store.connection(), id)?;
                s.reference_match = Some(id);
                Ok(Some((id, version, hero, existing)))
            })
            .await;
        let Ok(Some((id, version, hero, existing))) = capture else {
            return;
        };
        let state = self.clone();
        tokio::spawn(async move {
            let result = async {
                let bundle = match existing {
                    Some(bundle) => bundle,
                    None => {
                        let bundle = dk2b_dota_assets::reference::resolve(
                            &state.dir.join("knowledge"),
                            version,
                        )
                        .await?;
                        dk2b_dota_assets::reference::with_heroes(bundle, &[hero]).await?
                    }
                };
                state
                    .blocking(move |s| {
                        crate::game_reference::save(s.store.connection(), id, &bundle)?;
                        if s.live_match_id == Some(id) {
                            s.coach.set_reference(&bundle);
                            s.record_plan();
                        }
                        Ok(())
                    })
                    .await
            }
            .await;
            if let Err(error) = result {
                eprintln!("Game reference: {error:#}");
                // Retry on the next heartbeat after a bounded backoff.
                tokio::select! {_=state.stop.cancelled()=>return,_=tokio::time::sleep(std::time::Duration::from_secs(60))=>{}}
                let _ = state
                    .blocking(move |s| {
                        if s.reference_match == Some(id) {
                            s.reference_match = None;
                        }
                        Ok(())
                    })
                    .await;
            }
            state.ai.notify();
        });
    }
    fn launch_plan(&self, work: crate::overlay_coach::Work) {
        let state = self.clone();
        tokio::spawn(async move {
            let mut work = work;
            loop {
                let directory = state.dir.join("knowledge");
                let task = std::panic::AssertUnwindSafe(work.generate(&state.ai, &directory));
                use futures_util::FutureExt;
                let result = tokio::select! {
                    _=state.stop.cancelled()=>return,
                    _=work.cancel.cancelled()=>return,
                    result=tokio::time::timeout(std::time::Duration::from_secs(600),task.catch_unwind())=>match result {
                        Ok(Ok(result))=>result,
                        Ok(Err(_))=>Err(anyhow::anyhow!("The plan worker stopped unexpectedly. Retry is available.")),
                        Err(_)=>Err(anyhow::anyhow!("AI plan timed out after 10 minutes.")),
                    }
                };
                let party = state.party.clone();
                let next = state
                    .blocking(move |s| {
                        if let Some(raw) = s.live.as_ref() {
                            s.coach.set_teammates(s.team.members(s.live_match_id));
                            s.coach.complete(s.store.connection(), &work, raw, result)?;
                            s.record_plan();
                            s.share_local(&party);
                        }
                        // Coalesce all refresh/task changes received during this turn.
                        // Prepare from the latest snapshot, never a queued old packet.
                        let pending = s.coach.take_pending_refresh();
                        let tasks_changed = s.coach.take_pending_tasks();
                        if pending || tasks_changed {
                            s.plan_work(pending)
                        } else {
                            Ok(None)
                        }
                    })
                    .await;
                state.ai.notify();
                match next {
                    Ok(Some(next)) => work = next,
                    Ok(None) => break,
                    Err(error) => {
                        eprintln!("Overlay plan: {error:#}");
                        break;
                    }
                }
            }
        });
    }

    async fn refresh_plan(&self, match_id: Option<i64>, settings_changed: bool) -> Result<()> {
        let party = self.party.clone();
        let work = self
            .blocking(move |s| {
                if let Some(id) = match_id {
                    anyhow::ensure!(s.live_match_id == Some(id), "The active match changed");
                }
                if settings_changed {
                    s.coach.cancel_generation();
                }
                let work = s.plan_work(match_id.is_some())?;
                s.record_plan();
                s.share_local(&party);
                Ok(work)
            })
            .await?;
        if let Some(work) = work {
            self.launch_plan(work);
        }
        self.ai.notify();
        Ok(())
    }
    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Inner) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        // Bound queued disk work; an HTTP failure never claims that a packet was saved.
        let permit = self.queue.clone().acquire_owned().await?;
        let state = self.inner.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let mut inner = state
                .lock()
                .map_err(|_| anyhow::anyhow!("Storage worker lock poisoned"))?;
            work(&mut inner)
        })
        .await?
    }

    async fn token(&self) -> Result<String> {
        self.blocking(|s| Ok(s.config.token.clone())).await
    }

    async fn select_history(
        &self,
        selected: &mut Option<MatchSelection>,
        next: MatchSelection,
    ) -> Result<()> {
        self.team.flush(None).await?;
        if selected.is_none_or(|old| old.id != next.id) {
            let archive = self.archive.lock().await;
            let closed = crate::store::blocks::closed(archive.connection(), next.id)?;
            let ready = if closed {
                crate::store::blocks::ready(archive.connection(), next.id)?
            } else {
                false
            };
            drop(archive);
            if closed {
                if !ready {
                    *self
                        .review_requested
                        .lock()
                        .map_err(|_| anyhow::anyhow!("Review queue unavailable"))? = Some(next.id);
                    self.review_wake.notify_one();
                }
                *selected = Some(next);
                return Ok(());
            }
            // Legacy recordings may have thousands of snapshots to index. Keep
            // parsing them off the recorder lock and reuse the index while seeking.
            let path = self.dir.join("matches.sqlite3");
            let permit = self.queue.clone().acquire_owned().await?;
            tokio::task::spawn_blocking(move || -> Result<()> {
                let _permit = permit;
                let mut db = rusqlite::Connection::open_with_flags(
                    path,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
                )?;
                db.busy_timeout(std::time::Duration::from_secs(5))?;
                db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
                crate::store::blocks::install_reader(&db)?;
                crate::kill_events::ensure_indexed(&mut db, next.id)
            })
            .await?
            .context("Could not prepare the recorded match timeline")?;
        }
        *selected = Some(next);
        Ok(())
    }

    async fn snapshot(&self, selected: Option<MatchSelection>) -> Result<UiSnapshot> {
        let party = self.party.snapshot();
        let delivery = self.reports.latest();
        let (mut snapshot, prices) = self
            .blocking(move |s| {
                let mut health = s.health.clone();
                if let Some(err) = s.team.error.lock().unwrap().as_ref() {
                    health.message = err.clone();
                }
                Ok((
                    UiSnapshot {
                        live_recommendations: s
                            .live_match_id
                            .map(|id| s.store.recommendations(id))
                            .transpose()?
                            .unwrap_or_default(),
                        live_activity: s
                            .live_match_id
                            .map(|id| s.store.activity(id))
                            .transpose()?
                            .unwrap_or_default(),
                        live_death_analytics: s
                            .live_match_id
                            .map(|id| s.store.deaths(id))
                            .transpose()?
                            .unwrap_or_default(),
                        live_combat: s
                            .live_match_id
                            .map(|id| crate::kill_events::history(s.store.connection(), id))
                            .transpose()?,
                        live_timeline: s
                            .live_match_id
                            .map(|id| s.store.timeline(id))
                            .transpose()?
                            .unwrap_or_default(),
                        live_graphs: s
                            .live_match_id
                            .map(|id| s.store.graphs(id))
                            .transpose()?
                            .unwrap_or_default(),
                        dev_mode: s.config.dev_mode,
                        history_limit_mb: s.config.history_mb(),
                        history_confirmation: None,
                        report_uploads: crate::dev_notes::uploads(s.store.connection())?,
                        report_endpoint: s.config.report_endpoint.clone(),
                        report_delivery: delivery,
                        ai_settings_saved: false,
                        metrics: s.metrics.clone(),
                        pause_stats: s.pause_stats(),
                        replay_run: None,
                        teammates: s.team.members(s.live_match_id),
                        party,
                        language: s.config.language,
                        health,
                        live: s
                            .live
                            .clone()
                            .map(|v| crate::presentation::enrich(v, &s.item_prices)),
                        matches: s.store.list()?,
                        selected: None,
                        ai_reply: None,
                        error: None,
                        ai_requests: Vec::new(),
                        live_match_id: s.live_match_id,
                        protocol_version: PROTOCOL_VERSION,
                        overlay_plan: s.coach.plan.clone(),
                        overlay_ai_enabled: s.config.ai.enabled,
                        farm: s.farm.pace(),
                    },
                    s.item_prices.clone(),
                ))
            })
            .await?;
        if let Some(point) = selected {
            let reader = self.archive.clone().lock_owned().await;
            snapshot.selected =
                tokio::task::spawn_blocking(move || -> Result<Option<MatchDetail>> {
                    let mut detail = match reader.detail_for_ui(point.id, point.clock) {
                        Ok(d) => d,
                        Err(e)
                            if matches!(
                                e.downcast_ref::<rusqlite::Error>(),
                                Some(rusqlite::Error::QueryReturnedNoRows)
                            ) =>
                        {
                            return Ok(None);
                        }
                        Err(e) => return Err(e),
                    };
                    detail.latest = crate::presentation::enrich(detail.latest, &prices);
                    Ok(Some(detail))
                })
                .await??;
        }
        snapshot.ai_requests = self
            .ai
            .list(snapshot.live_match_id, selected.map(|s| s.id))
            .await?;
        Ok(snapshot)
    }
}

fn failure(error: impl std::fmt::Display) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({"error":error.to_string()})),
    )
        .into_response()
}

async fn ingest(State(state): State<AppState>, bytes: Bytes) -> Response {
    let packet: Value = match serde_json::from_slice(&bytes) {
        Ok(Value::Object(obj)) => Value::Object(obj),
        _ => return (StatusCode::BAD_REQUEST, "Expected JSON object").into_response(),
    };
    let token = match state.token().await {
        Ok(t) => t,
        Err(e) => return failure(e),
    };
    if packet.pointer("/auth/token").and_then(Value::as_str) != Some(token.as_str()) {
        return (StatusCode::FORBIDDEN, "Invalid GSI token").into_response();
    }
    let own = state.own_account.clone();
    let party = state.party.clone();
    match state.blocking(move |s| {
        let received = now_ms();
        s.health.received += 1;
        s.health.last_received = Some(received);
        let candidate = store::classify(&packet, own.as_deref());
        if let Err(reason) = candidate {
            s.health.ignored += 1;
            s.health.message = reason.clone();
            // Do not leave a previous match looking live when back in the menu.
            s.live = None;
            s.live_match_id=None;
            s.tracker.reset();
            s.round=Default::default();
            s.metrics=Default::default();
            s.last_recorded_plan=None;
            s.coach.reset();
            s.farm.reset();
            s.share_local(&party);
            s.store.close_sessions("left eligible match")?;
            return Ok((json!({"saved":false,"reason":reason}),None));
        }
        // Game heartbeats advance party expiry even when local recording is paused.
        if matches!(packet.pointer("/map/game_state").and_then(Value::as_str),
            Some("DOTA_GAMERULES_STATE_HERO_SELECTION" | "DOTA_GAMERULES_STATE_STRATEGY_TIME"
                | "DOTA_GAMERULES_STATE_TEAM_SHOWCASE" | "DOTA_GAMERULES_STATE_PRE_GAME"
                | "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS")) {
            party.activity();
        }
        let mut clean = store::sanitize(packet);
        if let Some(old) = s.live.as_ref().filter(|p| p["map"]["matchid"] == clean["map"]["matchid"]
            && p["player"]["steamid"] == clean["player"]["steamid"] && p["hero"]["name"] == clean["hero"]["name"]
            && p["map"]["clock_time"].as_f64().zip(clean["map"]["clock_time"].as_f64()).is_some_and(|(a,b)| b >= a)) {
            crate::readiness::death::observe_life(old, &mut clean);
        }
        // A running match retains its captured build even if Steam updates on disk.
        let mut version = s.live.as_ref().filter(|raw|raw["map"]["matchid"] == clean["map"]["matchid"])
            .and_then(|raw| raw.get("dk2b_game_version"))
            .cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_else(||s.game_version.clone());
        version.gsi_api = clean["provider"]["version"].as_u64();
        clean["dk2b_game_version"] = serde_json::to_value(version)?;
        if !s.health.recording {
            if s.live.as_ref().is_some_and(|old| old["map"]["matchid"] != clean["map"]["matchid"]) {
                s.round=Default::default();
            }
            s.round.observe(0,&clean,received);
            s.live = Some(clean);
            s.live_match_id=None;
            s.coach.reset();
            s.farm.reset();
            s.tracker.reset();
            s.metrics=Default::default();
            s.last_recorded_plan=None;
            s.share_local(&party);
            return Ok((json!({"saved":false,"reason":"Recording paused"}),None));
        }
        // append inherits the committed roster after resolving the capture. Two
        // unrelated bot games can both report zero in map.matchid.
        match s.store.append(&clean, received) {
            Ok(id) => {
                s.farm.observe(id,&clean);
                s.round.observe(id,&clean,received);
                s.metrics=s.tracker.observe(id,&clean);
                s.live_match_id=Some(id);
                s.health.saved += 1;
                s.health.message = if store::is_local_test(&clean) {
                    "Recording local bot/test game (synthetic local match ID)."
                } else {"Recording. Native GSI may not report lobby type/mode; public classification is heuristic."}.into();
                crate::draft::inherit(s.store.connection(), id, &mut clean)?;
                s.live = Some(clean);
                let work = s.plan_work(false).unwrap_or_else(|e| {
                    eprintln!("Overlay planning unavailable: {e:#}");
                    None
                });
                s.record_plan();
                s.share_local(&party);
                Ok((json!({"saved":true,"match_id":id}),work))
            },
            Err(e) => {
                s.health.message = format!("STORAGE ERROR: {e}. Packet was NOT acknowledged as saved.");
                Err(e)
            }
        }
    }).await {
        Ok((result,work)) => {
            state.ensure_reference().await;
            if let Some(work) = work {state.launch_plan(work);state.ai.notify();}
            Json(result).into_response()
        },
        Err(e) => failure(e),
    }
}

fn authorized(headers: &HeaderMap, token: &str) -> bool {
    headers.get("authorization").and_then(|v| v.to_str().ok())
        == Some(format!("Bearer {token}").as_str())
}

async fn health(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let token = match state.token().await {
        Ok(t) => t,
        Err(e) => return failure(e),
    };
    if !authorized(&headers, &token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match state.snapshot(None).await {
        Ok(s) => Json(s).into_response(),
        Err(e) => failure(e),
    }
}

async fn websocket(
    State(state): State<AppState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let token = match state.token().await {
        Ok(t) => t,
        Err(e) => return failure(e),
    };
    if !authorized(&headers, &token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    // Browsers cannot open authenticated sockets from an unrelated website.
    if headers.contains_key("origin") {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.max_message_size(64 * 1024)
        .on_upgrade(move |socket| serve_socket(socket, state))
}

async fn serve_socket(socket: WebSocket, state: AppState) {
    use futures_util::StreamExt;
    let (sink, input) = socket.split();
    let (send, replies) = tokio::sync::mpsc::channel(2);
    let refresh = tokio::sync::Notify::new();
    let writer = socket_push::write(
        sink,
        replies,
        &refresh,
        state.live_updates.subscribe(),
        state.team.subscribe(),
        state.party.subscribe(),
    );
    // Dropping either side closes this socket without cancelling daemon-owned AI work.
    tokio::select! {
        _=state.stop.cancelled()=>{},
        _=writer=>{},
        _=socket_commands(input, &state, send, &refresh)=>{},
    }
}

async fn socket_commands(
    mut input: futures_util::stream::SplitStream<WebSocket>,
    state: &AppState,
    replies: tokio::sync::mpsc::Sender<socket_push::Full>,
    refresh: &tokio::sync::Notify,
) {
    use futures_util::StreamExt;
    let mut selected = None;
    let mut changes = state.ai.subscribe();
    let mut review_changes = state.review_updates.subscribe();
    let mut report_changes = state.reports.subscribe();
    let mut party_changes = state.party.subscribe();
    let mut replay: Option<tokio::sync::watch::Receiver<ReplayRun>> = None;
    let mut wait_replay = false;
    let mut fast_team = false;
    party_changes.borrow_and_update();
    let mut watch_party = true;
    loop {
        let mut error = None;
        let mut ai_settings_saved = false;
        tokio::select! {
            biased;
            _=state.stop.cancelled()=>break,
            incoming=input.next()=>{
                let Some(Ok(message))=incoming else{break;};
                let Message::Text(text)=message else{if matches!(message,Message::Close(_)){break;}continue;};
                let command:ClientCommand=match serde_json::from_str(&text){Ok(c)=>c,Err(_)=>{error=Some("Invalid command".into());ClientCommand::Refresh}};
                let action:Result<()>=match command {
                    ClientCommand::SetOverlayTasks(tasks)=>{
                        let party=state.party.clone();
                        let result=state.blocking(move|s|{
                            s.shop_visible=!tasks.is_empty();
                            s.coach.set_tasks(tasks)?;
                            let work=s.plan_work(false)?;
                            s.record_plan();s.share_local(&party);Ok(work)
                        }).await;
                        result.map(|work|{if let Some(work)=work{state.launch_plan(work);}state.ai.notify();})
                    },
                    ClientCommand::SetRecommendationsVisible(visible)=>{
                        let party=state.party.clone();
                        let work=state.blocking(move|s|{
                            s.shop_visible=visible;
                            if !visible {s.coach.cancel_generation();}
                            else {s.coach.invalidate_review();}
                            let work=if visible {s.plan_work(false)?} else {None};
                            s.record_plan();s.share_local(&party);Ok(work)
                        }).await;
                        work.map(|work|{if let Some(work)=work {state.launch_plan(work);}state.ai.notify();})
                    },
                    ClientCommand::Refresh=>Ok(()),
                    ClientCommand::RetryOfflineReplay(id)=>state.blocking(move |s| crate::store::offline_replay::reset(s.store.connection(),id)).await,
                    // Old confirmations have no effect on recording or retention.
                    ClientCommand::CancelDevExit | ClientCommand::ConfirmDevExit(_)=>Ok(()),
                    ClientCommand::SetDevMode(enabled)=>{
                        let dir=state.dir.clone();
                        state.blocking(move|s| {
                            let mut next=s.config.clone(); next.dev_mode=enabled;
                            config::save(&dir,&next)?; s.config=next;
                            Ok(())
                        }).await
                    },
                    ClientCommand::SetHistoryLimitMb(mb)=>{
                        let dir=state.dir.clone();
                        state.blocking(move|s| {
                            anyhow::ensure!((config::default_history_mb()..=config::MAX_HISTORY_MB).contains(&mb),"Invalid history size");
                            let mut next=s.config.clone(); next.history_limit_mb=mb;
                            config::save(&dir,&next)?; s.config=next; Ok(())
                        }).await
                    },
                    ClientCommand::SaveDevNote{id,match_id,clock,comment}=>state.blocking(move|s| {
                        anyhow::ensure!(s.config.dev_mode,"Enable developer mode first");
                        crate::dev_notes::save(s.store.connection(),&id,match_id,clock,&comment)
                    }).await,
                    ClientCommand::DeleteDevNote(id)=>state.blocking(move|s|crate::dev_notes::delete(s.store.connection(),&id)).await,
                    ClientCommand::FinishDevNote(id)=>state.blocking(move|s|crate::dev_notes::finish(s.store.connection(),&id)).await,
                    ClientCommand::SetReportEndpoint(value)=>{
                        let dir = state.dir.clone();
                        state.blocking(move|s| {
                            let mut next=s.config.clone();
                            next.report_endpoint=if value.trim().is_empty() {String::new()}
                                else {dk2b_report_wire::ReportTarget::parse(&value)?.id()};
                            config::save(&dir,&next)?;
                            s.config=next;
                            Ok(())
                        }).await
                    },
                    ClientCommand::SendReport(draft)=>{
                        let destination = state.blocking(|s| {anyhow::ensure!(!s.config.report_endpoint.is_empty(),"Configure a report server in Settings.");Ok(s.config.report_endpoint.clone())}).await;
                        destination.and_then(|destination| state.reports.start(state.clone(), draft, destination))
                    },
                    ClientCommand::SubscribeTeamUpdates=>{fast_team=true;Ok(())},
                    ClientCommand::SimulateOverlay{request_id,match_id,cursor}=>{
                        replay=Some(state.simulations.start(state,request_id,match_id,cursor));Ok(())
                    },
                    ClientCommand::Party(command)=>state.party.command(command).await,
                    ClientCommand::SetLanguage(language)=>{
                        let dir = state.dir.clone();
                        let result = state.blocking(move |s| {
                            let mut next = s.config.clone();
                            next.language = language;
                            config::save(&dir, &next)?;
                            s.config = next;
                            Ok(())
                        }).await;
                        if result.is_ok() {state.ai.notify();}
                        result
                    },
                    ClientCommand::SelectMatch(id)=>state.select_history(&mut selected,MatchSelection{id,clock:None}).await,
                    ClientCommand::SeekMatch{match_id,clock_seconds}=>state.select_history(&mut selected,MatchSelection{id:match_id,clock:Some(clock_seconds)}).await,
                    ClientCommand::SetRecording(enabled)=>{let party=state.party.clone(); let dir=state.dir.clone(); state.blocking(move|s|{
                        let mut next=s.config.clone();next.record_matches=enabled;config::save(&dir,&next)?;s.config=next;
                        if !enabled{s.store.close_sessions("recording paused")?;s.coach.reset();s.farm.reset();s.tracker.reset();s.metrics=Default::default();s.last_recorded_plan=None;s.live_match_id=None;s.share_local(&party);}
                        s.health.recording=enabled;s.health.message=if enabled{"Waiting for GSI"}else{"Recording paused"}.into();Ok(())
                    }).await},
                    ClientCommand::SaveAi(ai)=>{
                        let dir=state.dir.clone();
                        match state.blocking(move|s|{let mut next=s.config.clone();next.ai=ai;config::save(&dir,&next)?;s.config=next;Ok(())}).await {
                            Ok(())=>{ai_settings_saved=true;state.refresh_plan(None,true).await},Err(e)=>Err(e)
                        }
                    },
                    ClientCommand::SetDraftHero{match_id,slot,hero}=>{
                        let party = state.party.clone();
                        state.blocking(move |s| {
                            anyhow::ensure!(s.live_match_id == Some(match_id), "The active match changed");
                            let mut raw = s.live.clone().context("No current match")?;
                            crate::draft::assign(&mut raw, slot, hero.as_deref())?;
                            s.store.append(&raw, now_ms())?;
                            s.live = Some(raw);
                            s.health.saved += 1;
                            s.share_local(&party);
                            Ok(())
                        }).await
                    },
                    ClientCommand::RefreshOverlayPlan{match_id}=>state.refresh_plan(Some(match_id),false).await,
                    ClientCommand::SelectBuildIntent{match_id,intent_id}=>{
                        let party = state.party.clone();
                        let result = state.blocking(move |s| {
                            anyhow::ensure!(s.live_match_id == Some(match_id), "The active match changed");
                            s.coach.select(s.store.connection(), match_id, &intent_id)?;
                            s.record_plan();
                            s.share_local(&party);
                            Ok(())
                        }).await;
                        state.ai.notify();
                        result
                    },
                    ClientCommand::InstallGsi=>state.blocking(|s|{
                        let path=platform::install_gsi(s.config.port,&s.config.token)?;
                        s.health.message=format!("GSI config installed: {}. Enable -gamestateintegration and restart Dota yourself.",path.display());Ok(())
                    }).await,
                    ClientCommand::AskAi{question,match_id,request_id,cursor}=>{
                        let ready = if cursor.is_some(){state.team.flush(match_id).await}else{Ok(())};
                        if let Err(e) = ready {Err(e)} else {match state.blocking(move|s|{
                            let target=match_id.or(s.live_match_id);
                            let teammates=s.team.members(target);
                            Ok((s.config.chat_settings(),target,crate::ai_db::QuestionPoint::new(cursor,teammates)))
                        }).await {
                            Ok((config,target,point))=>state.ai.submit(target,question,config,None,request_id,point).await.map(|_|()),Err(e)=>Err(e)
                        }}
                    },
                    ClientCommand::RetryAi{request_id}=>{
                        match state.blocking(|s|Ok(s.config.chat_settings())).await {
                            Ok(config)=>state.ai.retry(request_id,config).await.map(|_|()),Err(e)=>Err(e)
                        }
                    },
                    ClientCommand::CancelAi{request_id}=>state.ai.cancel(&request_id),
                    ClientCommand::Shutdown=>{state.stop.cancel();break;},
                };
                if let Err(e)=action{error=Some(format!("{e:#}"));}
            },
            _=refresh.notified(), if fast_team => {},
            _=async { if let Some(r)=&mut replay {let _=r.changed().await;} }, if wait_replay => {},
            _=changes.changed()=>{},
            _=review_changes.changed()=>{},
            _=report_changes.changed()=>{},
            result=party_changes.changed(), if watch_party => {watch_party = result.is_ok();},
        }
        let before = state.live_updates.borrow().clone();
        let snapshot = match state.snapshot(selected).await {
            Ok(mut snapshot) => {
                snapshot.replay_run = replay.as_mut().map(|r| r.borrow_and_update().clone());
                wait_replay = snapshot.replay_run.as_ref().is_some_and(|r| r.pending);
                snapshot.error = error;
                snapshot.ai_settings_saved = ai_settings_saved;
                snapshot
            }
            Err(e) => UiSnapshot {
                error: Some(format!("{e:#}")),
                ..Default::default()
            },
        };
        if replies
            .send(socket_push::Full {
                snapshot,
                before,
                fast: fast_team,
            })
            .await
            .is_err()
        {
            break;
        }
    }
    // Generations belong to the daemon and are deliberately not cancelled here.
}

async fn maintain_history(state: AppState, path: PathBuf) {
    let mut delay = std::time::Duration::ZERO;
    loop {
        tokio::select! { _=state.stop.cancelled()=>break, _=tokio::time::sleep(delay)=>{} }
        let Ok(limit) = state
            .blocking(|s| Ok(u64::from(s.config.history_mb()) * 1_000_000))
            .await
        else {
            break;
        };
        let path = path.clone();
        let result = tokio::task::spawn_blocking(move || -> Result<bool> {
            let mut db = rusqlite::Connection::open_with_flags(
                path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
            )?;
            db.busy_timeout(std::time::Duration::from_secs(2))?;
            db.execute_batch("PRAGMA foreign_keys=ON")?;
            crate::store::retention::step(&mut db, limit)
        })
        .await;
        delay = match result {
            Ok(Ok(true)) => std::time::Duration::from_millis(25),
            Ok(Ok(false)) => std::time::Duration::from_secs(2),
            failure => {
                eprintln!("History retention: {failure:?}");
                std::time::Duration::from_secs(5)
            }
        };
    }
}

async fn compact_history(state: AppState, path: PathBuf) {
    let mut delay = std::time::Duration::ZERO;
    loop {
        tokio::select! {_=state.stop.cancelled()=>break,_=tokio::time::sleep(delay)=>{},_=state.review_wake.notified()=>{}}
        delay = std::time::Duration::from_secs(15);
        let path = path.clone();
        let priority = state
            .review_requested
            .lock()
            .ok()
            .and_then(|mut request| request.take());
        let result = tokio::task::spawn_blocking(move || -> Result<bool> {
            let mut db = rusqlite::Connection::open_with_flags(
                &path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
            )?;
            db.busy_timeout(std::time::Duration::from_secs(2))?;
            db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
            // A selected cold archive takes precedence over scheduled compaction.
            let mut updated = false;
            if priority.is_some() {
                return crate::store::blocks::materialize_priority(&mut db, &path, priority);
            }
            for _ in 0..32 {
                if !crate::store::blocks::pack_one(&mut db, now_ms())? {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            for _ in 0..2 {
                if !crate::store::blocks::materialize_priority(&mut db, &path, None)? {
                    break;
                }
                updated = true;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Ok(updated)
        })
        .await;
        match result {
            Ok(Ok(true)) => {
                state.review_updates.send_modify(|n| *n = n.wrapping_add(1));
                if priority.is_some() {
                    delay = std::time::Duration::ZERO;
                }
            }
            Ok(Ok(false)) => {}
            failure => eprintln!("History compaction: {failure:?}"),
        }
    }
}

pub async fn run(dir: PathBuf, config: Config) -> Result<()> {
    eprintln!("Starting daemon in {}", dir.display());
    std::fs::create_dir_all(&dir)?;
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("daemon.lock"))?;
    fs2::FileExt::try_lock_exclusive(&lock)
        .context("Daemon already running for this data directory")?;
    // Bind before database recovery; a second daemon cannot mutate the active writer's sessions.
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, config.port))
        .await
        .context("Cannot bind daemon port; another program may already use it")?;
    let db_path = dir.join("matches.sqlite3");
    let store = Store::open(&db_path)?;
    let ai = crate::ai::AiService::new(crate::ai_db::AiDb::new(db_path.clone())?, dir.clone());
    let message = if std::env::args().any(|a| a == "--defer-dota") {
        "Buddy services ready".into()
    } else {
        match platform::install_gsi(config.port, &config.token) {
            Ok(p) => format!(
                "GSI config: {}. Enable -gamestateintegration in Steam and restart Dota yourself. Waiting for packets.",
                p.display()
            ),
            Err(e) => format!(
                "Waiting for GSI. Config not installed: {e}. Use Install GSI after setting DOKA_DOTA_DIR if needed."
            ),
        }
    };
    let item_prices = match std::fs::read(dir.join("item-prices.json")) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
            .context("Invalid optional item-prices.json; expected a name-to-price object")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e.into()),
    };
    anyhow::ensure!(
        item_prices.is_object(),
        "item-prices.json must contain a name-to-price object"
    );
    let assets = Arc::new(crate::assets::Assets::new(dir.join("icons"))?);
    let party_stop = tokio_util::sync::CancellationToken::new();
    let (team, team_writer) = team::LiveTeam::open(&db_path)?;
    let live_updates = tokio::sync::watch::channel(None).0;
    let (party, mut team_events) = crate::party::Party::start(dir.clone(), party_stop.clone());
    let saved_ui: Value = std::fs::read(dir.join("ui.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let stored_tasks = saved_ui.get("layouts").map(|value| {
        serde_json::from_value::<crate::ui::overlay_document::Workspace>(value.clone())
            .ok()
            .and_then(|mut layouts| {
                layouts.upgrade_legacy();
                layouts.validate().ok()?;
                Some(layouts.ai_tasks())
            })
            .unwrap_or_default()
    });
    let mut coach = crate::overlay_coach::Coach::new(&dir.join("knowledge"));
    if let Some(tasks) = &stored_tasks {
        coach.set_tasks(tasks.clone())?;
    }
    let record_matches = config.record_matches;
    let state = AppState {
        reports: reports::Reports::new(&dir),
        review_requested: Arc::new(Mutex::new(None)),
        review_wake: Arc::new(tokio::sync::Notify::new()),
        review_updates: tokio::sync::watch::channel(0).0,
        archive: Arc::new(tokio::sync::Mutex::new(Store::read_only(&db_path)?)),
        inner: Arc::new(Mutex::new(Inner {
            shop_visible: stored_tasks
                .as_ref()
                .map(|tasks| !tasks.is_empty())
                .unwrap_or_else(|| saved_ui["shop_expanded"].as_bool().unwrap_or(true)),
            reference_match: None,
            game_version: crate::game_reference::installed(),
            team: team.clone(),
            live_updates: live_updates.clone(),
            tracker: Default::default(),
            round: Default::default(),
            metrics: Default::default(),
            last_recorded_plan: None,
            store,
            coach,
            farm: Default::default(),
            config,
            live: None,
            item_prices: Arc::new(item_prices),
            live_match_id: None,
            health: Health {
                recording: record_matches,
                db_path: db_path.display().to_string(),
                message: if record_matches {
                    message
                } else {
                    "Recording paused".into()
                },
                ..Default::default()
            },
        })),
        queue: Arc::new(Semaphore::new(128)),
        stop: CancellationToken::new(),
        dir,
        own_account: platform::local_account_id(),
        assets,
        ai,
        party,
        team,
        live_updates,
        simulations: Default::default(),
    };
    let receiver_state = state.clone();
    let team_receiver = tokio::task::spawn_blocking(move || {
        while let Some(event) = team_events.blocking_recv() {
            let Some(id) = receiver_state.team.apply(event) else {
                continue;
            };
            let mut s = receiver_state
                .inner
                .lock()
                .expect("Storage worker lock poisoned");
            if s.live_match_id != Some(id) {
                continue;
            }
            let Some(current) = &s.live else { continue };
            let mut raw = current.clone();
            crate::draft::observe_peers(&mut raw, &s.team.members(Some(id)));
            if raw[crate::draft::EDITS] == current[crate::draft::EDITS]
                && raw["dk2b_draft"] == current["dk2b_draft"]
            {
                continue;
            }
            match s.store.append(&raw, now_ms()) {
                Ok(_) => {
                    s.live = Some(raw);
                    s.health.saved += 1;
                    s.share_local(&receiver_state.party);
                }
                Err(err) => s.health.message = format!("Draft sync: {err:#}"),
            }
        }
    });
    let version_state = state.clone();
    let retention = tokio::spawn(maintain_history(state.clone(), db_path.clone()));
    let compaction = tokio::spawn(compact_history(state.clone(), db_path.clone()));
    let offline_state=state.clone(); let offline_path=db_path.clone();
    let offline_worker=tokio::spawn(async move {
        let mut watcher=crate::store::offline_replay::Watcher::default();
        loop {
            tokio::select! { _=offline_state.stop.cancelled()=>break, _=tokio::time::sleep(std::time::Duration::from_secs(3))=>{} }
            let path=offline_path.clone(); let updates=offline_state.review_updates.clone();
            match tokio::task::spawn_blocking(move || { let result=watcher.scan(&path,||updates.send_modify(|n|*n=n.wrapping_add(1))); (watcher,result) }).await {
                Ok((next,result))=> { watcher=next; if let Err(e)=result { eprintln!("Offline replay scan: {e:#}"); } },
                Err(e)=> {eprintln!("Offline replay worker: {e}"); watcher=Default::default();}
            }
        }
    });
    let auto_reports = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! { _=auto_reports.stop.cancelled()=>break,
            _=tokio::time::sleep(std::time::Duration::from_secs(5))=>{} }
            let next = auto_reports
                .blocking(|s| {
                    if !s.config.dev_mode || s.config.report_endpoint.is_empty() {
                        return Ok(None);
                    }
                    Ok(crate::dev_notes::next_auto(s.store.connection(), now_ms())?
                        .map(|draft| (draft, s.config.report_endpoint.clone())))
                })
                .await;
            if let Ok(Some((draft, endpoint))) = next {
                let _ = auto_reports
                    .reports
                    .start(auto_reports.clone(), draft, endpoint);
            }
        }
    });
    tokio::spawn(async move {
        loop {
            tokio::select! { _=version_state.stop.cancelled()=>break,
            _=tokio::time::sleep(std::time::Duration::from_secs(60))=>{} }
            let _ = version_state
                .blocking(|s| {
                    s.game_version = crate::game_reference::installed();
                    Ok(())
                })
                .await;
        }
    });
    eprintln!(
        "Listening on 127.0.0.1:{}",
        state
            .inner
            .lock()
            .map_err(|_| anyhow::anyhow!("Storage lock"))?
            .config
            .port
    );
    let router = Router::new()
        .route("/gsi", post(ingest))
        .route("/health", get(health))
        .route("/api/ws", get(websocket))
        .route("/assets/{kind}/{name}", get(icon))
        .layer(DefaultBodyLimit::max(10 * 1024 * 1024))
        .with_state(state.clone());
    let shutdown = state.stop.clone();
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            // A Windows GUI-subsystem executable may have no console and cannot register
            // Ctrl+C. That is not a shutdown request; the socket/tray remains authoritative.
            let console_signal = async {
                if tokio::signal::ctrl_c().await.is_err() {
                    std::future::pending::<()>().await;
                }
            };
            tokio::select! { _=shutdown.cancelled()=>{}, _=console_signal=>shutdown.cancel() }
        })
        .await?;
    state
        .blocking(|s| {
            s.coach.reset();
            Ok(())
        })
        .await?;
    party_stop.cancel();
    retention.await?;
    compaction.await?;
    offline_worker.await?;
    state.party.shutdown().await;
    state.simulations.join().await;
    team_receiver.await?;
    state.team.finish()?;
    team_writer.await??;
    state.ai.shutdown().await;
    state
        .blocking(|s| {
            s.store.close_sessions("agent stopped")?;
            s.store.checkpoint()
        })
        .await?;
    Ok(())
}
