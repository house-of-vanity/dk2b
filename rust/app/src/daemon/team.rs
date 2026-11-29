use crate::{
    model::{TeamUpdate, now_ms},
    party::TeamEvent,
    team_state::{self, TeamFrame, TeamMember},
};
use anyhow::{Context, Result};
use rusqlite::{Connection, ErrorCode};
use std::{
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use tokio::sync::watch;

enum ArchiveWrite {
    Observation(i64, TeamMember, i64),
    Stale(i64, String, f64, i64),
    Flush(Option<i64>, tokio::sync::oneshot::Sender<Option<String>>),
    Finish,
}

/// The UI reads this watch value directly. The dedicated writer preserves receive
/// order without forcing a disk commit into the path from a QUIC packet to a repaint.
#[derive(Clone)]
pub(super) struct LiveTeam {
    local: Arc<Mutex<Option<(i64, TeamFrame)>>>,
    view: watch::Sender<TeamUpdate>,
    writes: mpsc::SyncSender<ArchiveWrite>,
    pub error: Arc<Mutex<Option<String>>>,
}

impl LiveTeam {
    pub fn open(path: &Path) -> Result<(Self, tokio::task::JoinHandle<Result<()>>)> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
        let (writes, rx) = mpsc::sync_channel(256);
        let error = Arc::new(Mutex::new(None));
        let report = error.clone();
        let writer = tokio::task::spawn_blocking(move || -> Result<()> {
            let mut failures = std::collections::HashMap::new();
            while let Ok(write) = rx.recv() {
                match write {
                    ArchiveWrite::Finish => break,
                    ArchiveWrite::Flush(id, reply) => {
                        let _ = reply.send(id.and_then(|id| failures.get(&id).cloned()));
                        continue;
                    }
                    _ => {}
                }
                loop {
                    let result = match &write {
                        ArchiveWrite::Observation(id, member, time) => {
                            team_state::record(&db, *id, member, *time)
                        }
                        ArchiveWrite::Stale(id, peer, clock, time) => {
                            team_state::record_stale(&db, *id, peer, *clock, *time)
                        }
                        ArchiveWrite::Finish | ArchiveWrite::Flush(..) => unreachable!(),
                    };
                    let Err(err) = result else { break };
                    let busy = err
                        .downcast_ref::<rusqlite::Error>()
                        .and_then(|e| e.sqlite_error_code())
                        .is_some_and(|e| {
                            matches!(e, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
                        });
                    if !busy {
                        let id = match write {
                            ArchiveWrite::Observation(id, ..) | ArchiveWrite::Stale(id, ..) => id,
                            _ => unreachable!(),
                        };
                        let message = format!("Incomplete team history for match #{id}: {err:#}");
                        failures.insert(id, message.clone());
                        *report.lock().unwrap() = Some(message);
                        eprintln!("Team history write failed: {err:#}");
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            Ok(())
        });
        Ok((
            Self {
                local: Default::default(),
                view: watch::channel(TeamUpdate::default()).0,
                writes,
                error,
            },
            writer,
        ))
    }

    pub fn subscribe(&self) -> watch::Receiver<TeamUpdate> {
        self.view.subscribe()
    }

    pub fn members(&self, match_id: Option<i64>) -> Vec<TeamMember> {
        let view = self.view.borrow();
        if view.match_id == match_id {
            view.teammates
                .iter()
                .filter(|m| !m.stale)
                .cloned()
                .collect()
        } else {
            Vec::new()
        }
    }

    pub fn set_local(&self, next: Option<(i64, TeamFrame)>) {
        let mut local = self.local.lock().unwrap();
        let same = match (&*local, &next) {
            (Some((id, old)), Some((new_id, new))) => id == new_id && old.same_player(new),
            (None, None) => true,
            _ => false,
        };
        if !same {
            let previous = self.view.send_replace(TeamUpdate {
                match_id: next.as_ref().map(|(id, _)| *id),
                teammates: Vec::new(),
            });
            if let Some((id, frame)) = &*local {
                for member in previous.teammates.into_iter().filter(|m| !m.stale) {
                    let _ = self.writes.send(ArchiveWrite::Stale(
                        *id,
                        member.endpoint_id,
                        frame.clock.max(member.frame.clock),
                        now_ms(),
                    ));
                }
            }
        }
        *local = next;
    }

    pub fn apply(&self, event: TeamEvent) {
        let local = self.local.lock().unwrap();
        let Some((id, own)) = &*local else { return };
        let mut next = self.view.borrow().clone();
        let received = now_ms();
        let write = if let Some(frame) = event.state {
            if !frame.valid() || !own.is_teammate(&frame) {
                return;
            }
            let slot = next.teammates.iter().position(|m| {
                m.endpoint_id == event.peer || m.frame.account_id == frame.account_id
            });
            let member = TeamMember {
                endpoint_id: event.peer,
                nickname: event.nickname,
                frame,
                stale: false,
            };
            if let Some(index) = slot {
                next.teammates[index] = member.clone();
            } else {
                next.teammates.push(member.clone());
                next.teammates
                    .sort_by(|a, b| a.endpoint_id.cmp(&b.endpoint_id));
            }
            ArchiveWrite::Observation(*id, member, received)
        } else {
            let Some(member) = next
                .teammates
                .iter_mut()
                .find(|m| m.endpoint_id == event.peer)
            else {
                return;
            };
            if member.stale {
                return;
            }
            let clock = own.clock.max(member.frame.clock);
            next.teammates.retain(|m| m.endpoint_id != event.peer);
            ArchiveWrite::Stale(*id, event.peer, clock, received)
        };
        next.teammates
            .sort_by(|a, b| a.endpoint_id.cmp(&b.endpoint_id));
        self.view.send_replace(next);
        let _ = self.writes.send(write);
    }

    /// A user can seek or ask about the archive on the very frame a peer update
    /// is shown. Only readers of that archive await already-accepted writes.
    pub async fn flush(&self, required_match: Option<i64>) -> Result<()> {
        let team = self.clone();
        let (reply, done) = tokio::sync::oneshot::channel();
        tokio::task::spawn_blocking(move || {
            let _guard = team.local.lock().unwrap();
            team.writes
                .send(ArchiveWrite::Flush(required_match, reply))
                .context("Team history writer stopped")
        })
        .await??;
        if let Some(message) = done.await.context("Team history flush interrupted")? {
            anyhow::bail!("{message}");
        }
        Ok(())
    }

    pub fn finish(&self) -> Result<()> {
        self.set_local(None);
        self.writes
            .send(ArchiveWrite::Finish)
            .context("Team history writer stopped")
    }
}
