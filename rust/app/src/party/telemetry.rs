//! Party membership negotiates a short-lived match scope. Only the compact local
//! player frame is published. A slow peer coalesces independently to the newest
//! observation; each delta is made against that peer's acknowledged baseline.
use super::{Answer, Book, Call, Transport};
use crate::team_state::{TeamDelta, TeamFrame};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;

const SOURCE_TTL: Duration = Duration::from_millis(crate::team_state::STALE_AFTER_MS as u64);
const PEER_TTL: Duration = Duration::from_secs(10);
const HEARTBEAT: Duration = Duration::from_secs(6);

#[derive(Clone, Debug)]
pub struct TeamEvent {
    pub peer: String,
    pub nickname: String,
    pub state: Option<TeamFrame>,
}

#[derive(Clone, Default)]
pub(super) struct Observation(Option<(Arc<TeamFrame>, Instant)>);
impl Observation {
    pub fn new(frame: Option<TeamFrame>, age: Duration) -> Self {
        let observed = Instant::now() - age.min(SOURCE_TTL);
        Self(
            frame
                .filter(|_| age < SOURCE_TTL)
                .map(|f| (Arc::new(f), observed)),
        )
    }
}

#[derive(Clone, Eq, PartialEq, Debug, Serialize, Deserialize)]
pub(super) struct Scope {
    epoch: [u8; 16],
    game: String,
    account: String,
    team: String,
    #[serde(default)]
    cooldown_lengths: bool,
    #[serde(default)]
    teleport_cooldown_length: bool,
}
impl Scope {
    fn for_player(frame: &TeamFrame) -> Self {
        Self {
            epoch: uuid::Uuid::new_v4().into_bytes(),
            game: frame.dota_match_id.clone(),
            account: frame.account_id.clone(),
            team: frame.team.clone(),
            cooldown_lengths: true,
            teleport_cooldown_length: true,
        }
    }
    fn describes(&self, frame: &TeamFrame) -> bool {
        self.game == frame.dota_match_id
            && self.account == frame.account_id
            && self.team == frame.team
    }
    fn allies(&self, other: &Self) -> bool {
        self.game == other.game && self.team == other.team && self.account != other.account
    }

    // Older recorders validate all incoming keys against their local projection.
    // Keep their acknowledged delta baseline in the format they actually received.
    fn outbound(&self, frame: &Arc<TeamFrame>) -> Arc<TeamFrame> {
        if self.cooldown_lengths && self.teleport_cooldown_length {
            return frame.clone();
        }
        let mut legacy = frame.as_ref().clone();
        for (field, supported) in [
            ("abilities", self.cooldown_lengths),
            ("items", self.teleport_cooldown_length),
        ] {
            if !supported
                && let Some(slots) = legacy
                    .state
                    .get_mut(field)
                    .and_then(serde_json::Value::as_object_mut)
            {
                for slot in slots
                    .values_mut()
                    .filter_map(serde_json::Value::as_object_mut)
                {
                    slot.remove("max_cooldown");
                }
            }
        }
        Arc::new(legacy)
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Update {
    group: String,
    sender: [u8; 16],
    recipient: [u8; 16],
    seq: u64,
    body: Body,
}
#[derive(Serialize, Deserialize)]
enum Body {
    Snapshot(TeamFrame),
    Delta { base: u64, changes: TeamDelta },
}
#[derive(Serialize, Deserialize)]
pub(super) enum Receipt {
    Applied,
    NeedSnapshot,
    Unavailable,
}

struct Peer {
    group: String,
    scope: Scope,
    nickname: String,
    // Remember the watermark even when a drop/timeout clears the merge baseline.
    seen_seq: u64,
    received: Option<(u64, TeamFrame, Instant)>,
    sent: Option<(u64, Arc<TeamFrame>)>,
    pending: Option<uuid::Uuid>,
    retry: Option<Instant>,
}
impl Peer {
    fn invalidate(&mut self, id: &str, events: &mut VecDeque<TeamEvent>) {
        if self.received.take().is_some() {
            events.push_back(TeamEvent {
                peer: id.into(),
                nickname: self.nickname.clone(),
                state: None,
            });
        }
        self.sent = None;
        self.pending = None;
        self.retry = None;
    }
}

pub(super) struct Delivered {
    peer: String,
    token: uuid::Uuid,
    sequence: u64,
    frame: Arc<TeamFrame>,
    reply: Option<Receipt>,
}
pub(super) struct TeamSync {
    pub source: watch::Receiver<Observation>,
    pub events: mpsc::Sender<TeamEvent>,
    pub pending: VecDeque<TeamEvent>,
    pub calls: JoinSet<Delivered>,
    local: Observation,
    own_scope: Option<Scope>,
    revision: u64,
    advanced: Instant,
    peers: HashMap<String, Peer>,
    links: HashMap<String, usize>,
}
impl TeamSync {
    pub fn new(source: watch::Receiver<Observation>, events: mpsc::Sender<TeamEvent>) -> Self {
        Self {
            source,
            events,
            pending: Default::default(),
            calls: JoinSet::new(),
            local: Default::default(),
            own_scope: None,
            revision: 0,
            advanced: Instant::now(),
            peers: HashMap::new(),
            links: HashMap::new(),
        }
    }
    pub fn scope(&self) -> Option<&Scope> {
        self.own_scope.as_ref()
    }
    pub async fn stop(&mut self) {
        self.clear_local();
        while let Some(event) = self.pending.pop_front() {
            if self.events.send(event).await.is_err() {
                break;
            }
        }
    }
    pub fn observe(&mut self) -> bool {
        let Observation(next) = self.source.borrow_and_update().clone();
        let Some((next, observed)) = next.filter(|(f, at)| f.valid() && at.elapsed() < SOURCE_TTL)
        else {
            return self.clear_local();
        };
        let new_scope = self.own_scope.as_ref().is_none_or(|s| !s.describes(&next));
        if new_scope {
            self.clear_local();
            self.own_scope = Some(Scope::for_player(&next));
        }
        if self.local.0.as_ref().is_none_or(|(f, _)| f != &next)
            || self.advanced.elapsed() >= HEARTBEAT
        {
            self.revision += 1;
            self.advanced = Instant::now();
        }
        self.local = Observation(Some((next, observed)));
        new_scope
    }
    fn clear_local(&mut self) -> bool {
        self.local = Observation::default();
        if self.own_scope.take().is_none() {
            return false;
        }
        for (id, peer) in &mut self.peers {
            peer.invalidate(id, &mut self.pending);
        }
        true
    }
    pub fn expire(&mut self) -> bool {
        for (id, peer) in &mut self.peers {
            if peer
                .received
                .as_ref()
                .is_some_and(|(_, _, at)| at.elapsed() >= PEER_TTL)
            {
                peer.invalidate(id, &mut self.pending);
            }
        }
        self.local
            .0
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= SOURCE_TTL)
            && self.clear_local()
    }
    pub fn connections(&mut self, current: &HashMap<String, usize>) {
        self.peers.retain(|id, peer| {
            if !current.contains_key(id)
                || self
                    .links
                    .get(id)
                    .is_some_and(|old| current.get(id) != Some(old))
            {
                peer.invalidate(id, &mut self.pending);
            }
            current.contains_key(id)
        });
        self.links.clone_from(current);
    }
    pub fn negotiate(&mut self, book: &Book, id: &str, scope: Option<Scope>) {
        let group = book.member_group(id);
        if self
            .peers
            .get(id)
            .is_some_and(|p| Some(&p.scope) != scope.as_ref() || Some(p.group.as_str()) != group)
            && let Some(mut old) = self.peers.remove(id)
        {
            old.invalidate(id, &mut self.pending);
        }
        if let (Some(scope), Some(group)) = (scope, group) {
            self.peers
                .entry(id.into())
                .or_insert_with(|| Peer {
                    group: group.into(),
                    scope,
                    nickname: String::new(),
                    seen_seq: 0,
                    received: None,
                    sent: None,
                    pending: None,
                    retry: None,
                })
                .nickname = book.nickname(id);
        }
    }
    pub fn receive(&mut self, book: &Book, id: String, update: Update) -> Receipt {
        let Some((local, own_time)) = self.local.0.as_ref() else {
            return Receipt::Unavailable;
        };
        let Some(peer) = self.peers.get_mut(&id) else {
            return Receipt::Unavailable;
        };
        if own_time.elapsed() >= SOURCE_TTL
            || book.member_group(&id) != Some(&update.group)
            || peer.group != update.group
            || peer.scope.epoch != update.sender
            || update.seq == 0
            || !self
                .own_scope
                .as_ref()
                .is_some_and(|s| s.epoch == update.recipient && s.allies(&peer.scope))
        {
            return Receipt::Unavailable;
        }
        if update.seq < peer.seen_seq || (update.seq == peer.seen_seq && peer.received.is_some()) {
            return Receipt::Applied;
        }
        let frame = match update.body {
            Body::Snapshot(frame) => frame,
            Body::Delta { base, changes } => {
                let Some((_, frame, _)) = peer.received.as_ref().filter(|(seq, _, _)| *seq == base)
                else {
                    return Receipt::NeedSnapshot;
                };
                let Some(next) = changes.apply(frame) else {
                    return Receipt::NeedSnapshot;
                };
                next
            }
        };
        if !frame.valid() || !local.is_teammate(&frame) || !peer.scope.describes(&frame) {
            return Receipt::Unavailable;
        }
        self.pending.push_back(TeamEvent {
            peer: id,
            nickname: peer.nickname.clone(),
            state: Some(frame.clone()),
        });
        peer.seen_seq = update.seq;
        peer.received = Some((update.seq, frame, Instant::now()));
        Receipt::Applied
    }
    pub fn pump(&mut self, book: &Book, transport: &Transport) {
        self.peers.retain(|id, peer| {
            if book.member_group(id) == Some(&peer.group) {
                return true;
            }
            peer.invalidate(id, &mut self.pending);
            false
        });
        let (Some(own), Some((frame, observed))) = (&self.own_scope, &self.local.0) else {
            return;
        };
        if observed.elapsed() >= SOURCE_TTL {
            return;
        }
        for (id, peer) in &mut self.peers {
            if peer.pending.is_some()
                || peer.retry.is_some_and(|at| at > Instant::now())
                || !own.allies(&peer.scope)
                || peer
                    .sent
                    .as_ref()
                    .is_some_and(|(rev, _)| *rev == self.revision)
            {
                continue;
            }
            let frame = peer.scope.outbound(frame);
            let body = peer
                .sent
                .as_ref()
                .and_then(|(base, previous)| {
                    TeamDelta::between(previous, &frame).map(|changes| Body::Delta {
                        base: *base,
                        changes,
                    })
                })
                .unwrap_or_else(|| Body::Snapshot(frame.as_ref().clone()));
            let sequence = self.revision;
            let call = Call::Team(Update {
                group: peer.group.clone(),
                sender: own.epoch,
                recipient: peer.scope.epoch,
                seq: sequence,
                body,
            });
            let token = uuid::Uuid::new_v4();
            peer.pending = Some(token);
            let (transport, peer) = (transport.clone(), id.clone());
            self.calls.spawn(async move {
                let send = async {
                    let response = transport.request(&peer, serde_json::to_vec(&call)?).await?;
                    Ok::<Answer, anyhow::Error>(serde_json::from_slice(&response)?)
                };
                let reply = match send.await {
                    Ok(Answer::Team(r)) => Some(r),
                    _ => None,
                };
                Delivered {
                    peer,
                    token,
                    sequence,
                    frame,
                    reply,
                }
            });
        }
    }
    pub fn complete(&mut self, result: Delivered) {
        let Some(peer) = self
            .peers
            .get_mut(&result.peer)
            .filter(|p| p.pending == Some(result.token))
        else {
            return;
        };
        peer.pending = None;
        match result.reply {
            Some(Receipt::Applied) => peer.sent = Some((result.sequence, result.frame)),
            Some(Receipt::NeedSnapshot) => peer.sent = None,
            _ => {
                peer.sent = None;
                peer.retry = Some(Instant::now() + Duration::from_millis(500));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PartyCommand, now_ms};
    use serde_json::json;

    fn frame(player: &str) -> TeamFrame {
        TeamFrame::from_gsi(&json!({"player":{"steamid":player,"team_name":"radiant"},
            "hero":{"name":"npc_dota_hero_enigma","mana":360},
            "map":{"matchid":"1001","clock_time":123.0}}))
        .unwrap()
    }

    #[test]
    fn cooldown_length_is_negotiated_without_breaking_older_peers() {
        let mut source = frame("42");
        source.state["abilities"] =
            json!({"ability0":{"name":"enigma_black_hole","cooldown":60,"max_cooldown":180}});
        source.state["items"] =
            json!({"teleport0":{"name":"item_tpscroll","cooldown":20,"max_cooldown":40}});
        let source = Arc::new(source);
        assert!(source.valid());
        let current = Scope::for_player(&source);
        let mut old_wire = serde_json::to_value(&current).unwrap();
        old_wire
            .as_object_mut()
            .unwrap()
            .remove("teleport_cooldown_length");
        let spell_only: Scope = serde_json::from_value(old_wire.clone()).unwrap();
        let spell_only = spell_only.outbound(&source);
        assert!(spell_only.valid());
        assert_eq!(
            spell_only.state["abilities"]["ability0"]["max_cooldown"],
            180
        );
        assert!(
            spell_only
                .state
                .pointer("/items/teleport0/max_cooldown")
                .is_none()
        );
        assert_eq!(spell_only.state["items"]["teleport0"]["cooldown"], 20);
        assert_eq!(
            current.outbound(&source).state["items"]["teleport0"]["max_cooldown"],
            40
        );
        old_wire.as_object_mut().unwrap().remove("cooldown_lengths");
        let old: Scope = serde_json::from_value(old_wire).unwrap();
        let baseline = old.outbound(&source);
        assert!(baseline.valid());
        assert!(
            baseline
                .state
                .pointer("/abilities/ability0/max_cooldown")
                .is_none()
        );
        assert_eq!(
            current.outbound(&source).state["abilities"]["ability0"]["max_cooldown"],
            180
        );
        let mut next = (*source).clone();
        next.state["abilities"]["ability0"]["cooldown"] = 59.into();
        next.state["items"]["teleport0"]["cooldown"] = 19.into();
        let next = old.outbound(&Arc::new(next));
        assert_eq!(
            TeamDelta::between(&baseline, &next)
                .unwrap()
                .apply(&baseline)
                .as_ref(),
            Some(next.as_ref())
        );
        assert!(old.outbound(&Arc::new(frame("42"))).valid());
    }

    #[test]
    fn missing_delta_baseline_stale_gsi_and_duplicate_frames_cannot_restore_old_state() {
        let (a_id, b_id) = (
            iroh::SecretKey::generate().public().to_string(),
            iroh::SecretKey::generate().public().to_string(),
        );
        let (mut a, mut b) = (
            Book::new(a_id.clone(), "A".into()),
            Book::new(b_id.clone(), "B".into()),
        );
        let now = now_ms();
        a.command(PartyCommand::Invite(b_id.clone()), now).unwrap();
        b.receive(&a_id, a.frame(&b_id, now), now).unwrap();
        b.command(PartyCommand::Accept(a_id), now).unwrap();
        a.receive(&b_id, b.frame(&a.id, now), now).unwrap();
        let local = frame("20");
        let remote = frame("30");
        let (source, watch) = watch::channel(Observation::new(Some(local), Duration::ZERO));
        let mut sync = TeamSync::new(watch, mpsc::channel(16).0);
        assert!(sync.observe());
        let remote_scope = Scope::for_player(&remote);
        let recipient = sync.scope().unwrap().epoch;
        let sender = remote_scope.epoch;
        sync.negotiate(&a, &b_id, Some(remote_scope));
        let packet = |seq, body| Update {
            group: a.member_group(&b_id).unwrap().into(),
            sender,
            recipient,
            seq,
            body,
        };
        let patch = || Body::Delta {
            base: 1,
            changes: TeamDelta::between(&remote, &remote).unwrap(),
        };
        assert!(matches!(
            sync.receive(&a, b_id.clone(), packet(2, patch())),
            Receipt::NeedSnapshot
        ));
        assert!(sync.pending.is_empty());
        let full = || Body::Snapshot(remote.clone());
        assert!(matches!(
            sync.receive(&a, b_id.clone(), packet(3, full())),
            Receipt::Applied
        ));
        assert!(sync.pending.pop_front().unwrap().state.is_some());
        assert!(matches!(
            sync.receive(&a, b_id.clone(), packet(3, full())),
            Receipt::Applied
        ));
        assert!(sync.pending.is_empty());
        sync.peers
            .get_mut(&b_id)
            .unwrap()
            .received
            .as_mut()
            .unwrap()
            .2 = Instant::now() - PEER_TTL;
        assert!(!sync.expire());
        assert!(sync.pending.pop_front().unwrap().state.is_none());
        assert!(matches!(
            sync.receive(&a, b_id.clone(), packet(2, full())),
            Receipt::Applied
        ));
        assert!(sync.pending.is_empty());
        let expired = Observation(Some((Arc::new(frame("20")), Instant::now() - SOURCE_TTL)));
        source.send_replace(expired);
        assert!(sync.observe());
        assert!(matches!(
            sync.receive(&a, b_id.clone(), packet(4, full())),
            Receipt::Unavailable
        ));
    }
}
