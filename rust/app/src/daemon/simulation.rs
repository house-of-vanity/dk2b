use super::AppState;
use crate::model::{ReplayRun, ReviewCursor};
use anyhow::{Context, Result, ensure};
use futures_util::FutureExt;
use rusqlite::Connection;
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{Semaphore, watch};

#[derive(Clone)]
pub(super) struct Simulations {
    active: Arc<Mutex<HashMap<String, watch::Receiver<ReplayRun>>>>,
    slots: Arc<Semaphore>,
}

const MAX_SIMULATIONS: u32 = 2;

impl Default for Simulations {
    fn default() -> Self {
        Self {
            active: Default::default(),
            slots: Arc::new(Semaphore::new(MAX_SIMULATIONS as usize)),
        }
    }
}

impl Simulations {
    pub fn start(
        &self,
        state: &AppState,
        request_id: String,
        match_id: i64,
        cursor: ReviewCursor,
    ) -> watch::Receiver<ReplayRun> {
        let mut status = ReplayRun {
            request_id: request_id.clone(),
            match_id,
            cursor,
            pending: true,
            plan: None,
            error: None,
        };
        let failed = |mut status: ReplayRun, message: &str| {
            status.pending = false;
            status.error = Some(message.to_owned());
            watch::channel(status).1
        };
        let mut active = self.active.lock().unwrap();
        if let Some(existing) = active.get(&request_id) {
            if existing.borrow().match_id != match_id || existing.borrow().cursor != cursor {
                return failed(status, "That simulation belongs to another snapshot");
            }
            return existing.clone();
        }
        let Ok(permit) = self.slots.clone().try_acquire_owned() else {
            return failed(
                status,
                "Other simulations are running. Retry when one finishes.",
            );
        };
        let (publish, updates) = watch::channel(status.clone());
        active.insert(request_id.clone(), updates.clone());
        let running = self.active.clone();
        let state = state.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let result = std::panic::AssertUnwindSafe(simulate(&state, &status))
                .catch_unwind()
                .await;
            match result {
                Ok(Ok(done)) => status = done,
                Ok(Err(e)) => status.error = Some(format!("{e:#}")),
                Err(_) => status.error = Some("The simulation stopped unexpectedly".into()),
            }
            status.pending = false;
            publish.send_replace(status);
            running.lock().unwrap().remove(&request_id);
        });
        updates
    }

    pub async fn join(&self) {
        let _ = self.slots.clone().acquire_many_owned(MAX_SIMULATIONS).await;
    }
}

fn database(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
    crate::store::blocks::install_reader(&db)?;
    Ok(db)
}

async fn simulate(state: &AppState, status: &ReplayRun) -> Result<ReplayRun> {
    state.team.flush(Some(status.match_id)).await?;
    let config = state.blocking(|s| Ok(s.config.ai.clone())).await?;
    let path = state.dir.join("matches.sqlite3");
    let knowledge = state.dir.join("knowledge");
    let id = status.request_id.clone();
    let (cursor, match_id) = (status.cursor, status.match_id);
    let source = path.clone();
    let directory = knowledge.clone();
    let stage = tokio::task::spawn_blocking(move || -> Result<_> {
        let db = database(&source)?;
        if let Some(saved) = crate::replay::run_status(&db, &id)? {
            ensure!(
                saved.cursor == cursor && saved.match_id == match_id,
                "Simulation request was used for another snapshot"
            );
            return Ok((Some(saved), None));
        }
        let sim =
            crate::replay::Simulation::prepare(&db, match_id, cursor, &directory, &config, &id)?;
        Ok((None, sim))
    })
    .await??;
    let (record, simulation) = stage;
    if let Some(record) = record {
        return Ok(record);
    }
    let simulation = simulation.context("The simulation could not be claimed")?;
    let result = tokio::select! {
        _=state.stop.cancelled()=> Err(anyhow::anyhow!("Agent stopped during simulation")),
        result=tokio::time::timeout(Duration::from_secs(600),
            std::panic::AssertUnwindSafe(simulation.generate(&state.ai,&knowledge)).catch_unwind())=>match result {
            Ok(Ok(result))=>result,
            Ok(Err(_))=>Err(anyhow::anyhow!("The archived planner stopped unexpectedly")),
            Err(_)=>Err(anyhow::anyhow!("The archived planner timed out after 10 minutes")),
        }
    };
    let id = status.request_id.clone();
    tokio::task::spawn_blocking(move || {
        let db = database(&path)?;
        simulation.finish(&db, result)?;
        crate::replay::run_status(&db, &id)?.context("Saved simulation is missing")
    })
    .await?
}
