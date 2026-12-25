//! A socket writer with no database dependencies. Native UI telemetry can be
//! delivered while the command loop is awaiting history, chat, or an AI reply.
use crate::model::{LivePush, LiveUpdate, PartySnapshot, TeamPush, TeamUpdate, UiSnapshot};
use axum::extract::ws::Message;
use futures_util::{Sink, SinkExt};
use std::sync::Arc;
use tokio::sync::{Notify, mpsc, watch};

pub(super) struct Full {
    pub snapshot: UiSnapshot,
    // Captured before starting the full snapshot. A different allocation at
    // send time means that GSI advanced while the snapshot was being prepared.
    pub before: Option<Arc<LiveUpdate>>,
    pub fast: bool,
}

fn same_update(a: &Option<Arc<LiveUpdate>>, b: &Option<Arc<LiveUpdate>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

impl Full {
    fn rebase(&mut self, live: &Option<Arc<LiveUpdate>>, team: TeamUpdate, party: PartySnapshot) {
        let snapshot = &mut self.snapshot;
        if !same_update(&self.before, live)
            && let Some(update) = live
        {
            if snapshot.live_match_id != update.match_id {
                // A fast GSI push can supersede an in-flight full snapshot.
                // Never associate the previous game's analytics with the new game.
                snapshot.live_graphs.clear();
                snapshot.live_recommendations = Default::default();
                snapshot.live_activity = Default::default();
                snapshot.live_death_analytics = Default::default();
                snapshot.live_combat = None;
                snapshot.live_timeline = Default::default();
            }
            snapshot.live_match_id = update.match_id;
            snapshot.health.last_received = update.last_received;
            snapshot.live.clone_from(&update.live);
            snapshot.pause_stats.clone_from(&update.pause_stats);
            snapshot.metrics.clone_from(&update.metrics);
            snapshot.farm = update.farm;
            snapshot.overlay_plan.clone_from(&update.plan);
        }
        if team.match_id == snapshot.live_match_id {
            snapshot.teammates = team.teammates;
        } else {
            snapshot.teammates.clear();
        }
        snapshot.party = party;
    }
}

pub(super) async fn write<S: Sink<Message>>(
    sink: S,
    mut full: mpsc::Receiver<Full>,
    refresh: &Notify,
    mut live: watch::Receiver<Option<Arc<LiveUpdate>>>,
    mut team: watch::Receiver<TeamUpdate>,
    party: watch::Receiver<PartySnapshot>,
) {
    futures_util::pin_mut!(sink);
    let mut fast = false;
    let mut displayed = None;
    let mut requested = None;
    loop {
        let json = tokio::select! {
            next = full.recv() => {
                let Some(mut reply) = next else { break };
                fast = reply.fast;
                requested = None;
                if reply.snapshot.protocol_version > 0 {
                    let captured = reply.snapshot.live_match_id;
                    if fast {
                        let latest = live.borrow_and_update().clone();
                        let teammates = team.borrow_and_update().clone();
                        let roster = party.borrow().clone();
                        reply.rebase(&latest, teammates, roster);
                    }
                    displayed = reply.snapshot.live_match_id;
                    if captured != displayed {
                        requested = Some(displayed);
                        refresh.notify_one();
                    }
                }
                serde_json::to_string(&reply.snapshot)
            }
            Ok(()) = live.changed(), if fast => {
                let Some(update) = live.borrow_and_update().clone() else { continue };
                if update.match_id != displayed {
                    if requested != Some(update.match_id) {
                        requested = Some(update.match_id);
                        refresh.notify_one();
                    }
                    continue;
                }
                serde_json::to_string(&LivePush { live_update: &update })
            }
            Ok(()) = team.changed(), if fast => {
                let update = team.borrow_and_update().clone();
                // A local bot match can have no shared match key. The live GSI
                // feed alone determines when a different full baseline is needed.
                if update.match_id != displayed { continue; }
                serde_json::to_string(&TeamPush { team_update: update })
            }
        };
        let Ok(json) = json else {
            break;
        };
        if sink.send(Message::Text(json.into())).await.is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::time::Duration;

    #[tokio::test]
    async fn telemetry_advances_while_full_reply_is_pending_and_never_rolls_back() {
        let (full, outgoing) = mpsc::channel(2);
        let (frames, mut wire) = mpsc::channel(8);
        let (live, local) = watch::channel(None);
        let (team, teammates) = watch::channel(TeamUpdate::default());
        let (_party, party) = watch::channel(PartySnapshot::default());
        let sink = futures_util::sink::unfold(frames, |tx, packet| async move {
            tx.send(packet).await.map(|_| tx)
        });
        let refresh = Arc::new(Notify::new());
        let notify = refresh.clone();
        let writer =
            tokio::spawn(
                async move { write(sink, outgoing, &notify, local, teammates, party).await },
            );
        let snapshot = || UiSnapshot {
            protocol_version: crate::model::PROTOCOL_VERSION,
            live_match_id: Some(1),
            ..Default::default()
        };
        fn payload(msg: Message) -> Value {
            serde_json::from_str(msg.to_text().unwrap()).unwrap()
        }
        let update = |id: i64, cd: i64| {
            Arc::new(LiveUpdate {
                pause_stats: None,
                match_id: Some(id),
                last_received: Some(1_000 + cd),
                live: Some(json!({"cd":cd})),
                metrics: Default::default(),
                farm: Default::default(),
                plan: None,
            })
        };
        let old = update(1, 0);
        full.send(Full {
            snapshot: snapshot(),
            before: None,
            fast: false,
        })
        .await
        .ok()
        .unwrap();
        assert_eq!(payload(wire.recv().await.unwrap())["live_match_id"], 1);
        live.send_replace(Some(old.clone()));
        assert!(
            tokio::time::timeout(Duration::from_millis(20), wire.recv())
                .await
                .is_err(),
            "A legacy request/reply client received unsolicited telemetry"
        );
        full.send(Full {
            snapshot: snapshot(),
            before: Some(old.clone()),
            fast: true,
        })
        .await
        .ok()
        .unwrap();
        assert_eq!(payload(wire.recv().await.unwrap())["live_match_id"], 1);
        tokio::time::timeout(Duration::from_secs(1), async {
            // Withhold the command result to model a blocked archive query.
            live.send_replace(Some(update(1, 120)));
            let push = payload(wire.recv().await.unwrap());
            assert_eq!(push["live_update"]["live"]["cd"], 120);
            assert_eq!(push["live_update"]["last_received"], 1_120);
            team.send_replace(TeamUpdate {
                match_id: Some(1),
                teammates: vec![],
            });
            assert_eq!(
                payload(wire.recv().await.unwrap())["team_update"]["match_id"],
                1
            );
            full.send(Full {
                snapshot: snapshot(),
                before: Some(old),
                fast: true,
            })
            .await
            .ok()
            .unwrap();
            let rebased = payload(wire.recv().await.unwrap());
            assert_eq!(rebased["live"]["cd"], 120);
            assert_eq!(rebased["health"]["last_received"], 1_120);
            live.send_replace(Some(update(2, 99)));
            refresh.notified().await;
            assert!(
                wire.try_recv().is_err(),
                "Sent new match before its full baseline"
            );
        })
        .await
        .expect("pushes were blocked behind a full reply");
        drop(full);
        writer.await.unwrap();
    }
}
