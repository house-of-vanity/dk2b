#[cfg(test)]
mod network_tests;
#[cfg(test)]
mod service_tests;
mod state;
mod telemetry;
pub use telemetry::TeamEvent;

use self::state::{Book, Frame, default_nickname};
use crate::model::{PartyCommand, PartyProbe, PartySnapshot, now_ms};
use crate::party_avatar::{AvatarStore, watch_local};
use crate::party_transport::{IncomingRequest, Transport, canonical_id, invites, rotate_identity};
use crate::team_state::TeamFrame;
use anyhow::{Context, Result, anyhow, ensure};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

const MAX_CALLS: usize = 12;
const PRESENT_FOR: Duration = Duration::from_secs(18);
const PING_TIMEOUT: Duration = Duration::from_secs(12);
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " / party-1");

#[derive(Serialize, Deserialize)]
enum Call {
    Sync(Frame),
    Ping { nonce: String },
    Avatar { hash: String },
    Team(telemetry::Update),
}
#[derive(Serialize, Deserialize)]
enum Answer {
    Sync(Frame),
    Pong { nonce: String, version: String },
    Denied,
    Team(telemetry::Receipt),
}

type Work = (PartyCommand, oneshot::Sender<Result<()>>);

#[derive(Clone)]
pub struct Party {
    endpoint: watch::Receiver<Option<iroh::Endpoint>>,
    control: mpsc::Sender<Work>,
    state: watch::Receiver<PartySnapshot>,
    local_team: watch::Sender<telemetry::Observation>,
    activity: Arc<AtomicI64>,
    stop: CancellationToken,
    stopped: watch::Receiver<bool>,
}
impl Party {
    pub fn start(dir: PathBuf, quit: CancellationToken) -> (Self, mpsc::Receiver<TeamEvent>) {
        let (control, mut commands) = mpsc::channel(32);
        let (view, state) = watch::channel(PartySnapshot::default());
        let (finished, stopped) = watch::channel(false);
        let (endpoint_tx, endpoint) = watch::channel(None);
        let (local_team, local_observations) = watch::channel(telemetry::Observation::default());
        let (team_events, events) = mpsc::channel(128);
        let stop = quit.child_token();
        let cancel = stop.clone();
        let activity = Arc::new(AtomicI64::new(0));
        let game = activity.clone();
        tokio::spawn(async move {
            let mut own_avatar = watch_local(dir.clone(), cancel.clone());
            loop {
                if cancel.is_cancelled() {
                    break;
                }
                let run = async {
                    let (transport, incoming) = tokio::select! {r=Transport::open(&dir)=>r?,()=cancel.cancelled()=>return Ok(Next::Stop)};
                    endpoint_tx.send_replace(Some(transport.endpoint()));
                    let actor = Actor::open(
                        &dir,
                        transport,
                        view.clone(),
                        telemetry::TeamSync::new(local_observations.clone(), team_events.clone()),
                    )?;
                    actor
                        .run(&mut commands, incoming, &cancel, &game, &mut own_avatar)
                        .await
                };
                let result = run.await;
                endpoint_tx.send_replace(None);
                match result {
                    Ok(Next::Stop) => break,
                    Ok(Next::Restart) => continue,
                    Err(e) => {
                        let message = format!("{e:#}");
                        view.send_modify(|s| s.error = Some(message.clone()));
                        eprintln!("Party service: {message}");
                        // Preserve recorder operation through a temporary startup failure.
                        let retry = tokio::time::sleep(Duration::from_secs(5));
                        tokio::pin!(retry);
                        loop {
                            tokio::select! {
                                _=&mut retry=>break,
                                _=cancel.cancelled()=>break,
                                msg=commands.recv()=>match msg {Some((_,reply))=>{let _=reply.send(Err(anyhow!(message.clone())));},None=>break}
                            }
                        }
                    }
                }
            }
            finished.send_replace(true);
        });
        (
            Self {
                endpoint,
                control,
                state,
                local_team,
                activity,
                stop,
                stopped,
            },
            events,
        )
    }
    pub fn set_local_game(
        &self,
        frame: Option<TeamFrame>,
        age: Duration,
        game: Option<crate::model::NetworkGame>,
    ) {
        self.local_team
            .send_replace(telemetry::Observation::with_game(frame, age, game));
    }
    pub async fn command(&self, cmd: PartyCommand) -> Result<()> {
        let (tx, rx) = oneshot::channel();
        self.control
            .send((cmd, tx))
            .await
            .map_err(|_| anyhow!("Party service stopped"))?;
        rx.await.context("Party service stopped")?
    }
    pub fn snapshot(&self) -> PartySnapshot {
        self.state.borrow().clone()
    }
    pub fn subscribe(&self) -> watch::Receiver<PartySnapshot> {
        self.state.clone()
    }
    pub async fn report_endpoint(&self) -> Result<iroh::Endpoint> {
        let mut receiver = self.endpoint.clone();
        let endpoint =
            tokio::time::timeout(Duration::from_secs(15), receiver.wait_for(Option::is_some))
                .await
                .context("The local iroh endpoint is unavailable")??
                .as_ref()
                .cloned()
                .context("The local iroh endpoint stopped")?;
        Ok(endpoint)
    }
    pub fn activity(&self) {
        self.activity.fetch_max(now_ms(), Ordering::Relaxed);
    }
    pub async fn shutdown(&self) {
        self.stop.cancel();
        let mut stopped = self.stopped.clone();
        let _ = tokio::time::timeout(Duration::from_secs(4), stopped.wait_for(|v| *v)).await;
    }
}
enum Next {
    Restart,
    Stop,
}
enum InviteResult {
    Published(Result<invites::Published>),
    Resolved(Result<String>),
}
struct Exchange {
    peer: String,
    result: Result<Answer>,
    ping: Option<(String, i64, Instant)>,
}
#[derive(Default)]
struct Route {
    started: Option<Instant>,
    sync_ms: Option<u64>,
    seen: Option<Instant>,
    due: Option<Instant>,
    failures: u32,
    busy: bool,
    refresh: bool,
}

struct Actor {
    dir: PathBuf,
    db: Connection,
    book: Book,
    transport: Transport,
    view: watch::Sender<PartySnapshot>,
    routes: HashMap<String, Route>,
    probes: BTreeMap<String, PartyProbe>,
    calls: JoinSet<Exchange>,
    avatars: AvatarStore,
    cached: BTreeSet<String>,
    checked: BTreeSet<String>,
    downloads: JoinSet<(String, String, bool)>,
    retry_avatar: HashMap<String, (String, Instant)>,
    team: telemetry::TeamSync,
    remote_games: HashMap<String, (crate::model::NetworkGame, Instant)>,
    opponents: HashMap<String, (crate::model::NetworkGame, Instant)>,
    invite: Option<invites::Published>,
    invite_error: Option<String>,
    invite_tasks: JoinSet<InviteResult>,
}
impl Actor {
    fn open(
        dir: &Path,
        transport: Transport,
        view: watch::Sender<PartySnapshot>,
        team: telemetry::TeamSync,
    ) -> Result<Self> {
        let db = Connection::open(dir.join("party.sqlite3"))?;
        db.busy_timeout(Duration::from_secs(3))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;
        CREATE TABLE IF NOT EXISTS party_state(id INTEGER PRIMARY KEY CHECK(id=1), body BLOB NOT NULL);")?;
        let raw: Option<Vec<u8>> = db
            .query_row("SELECT body FROM party_state WHERE id=1", [], |r| r.get(0))
            .optional()?;
        let id = transport.local_id();
        let mut book = match raw {
            Some(raw) => serde_json::from_slice(&raw).context("Could not read saved party")?,
            None => Book::new(id.clone(), default_nickname()),
        };
        if book.id != id {
            book.reset_identity(id);
        }
        book.expire(now_ms());
        let actor = Self {
            dir: dir.into(),
            db,
            book,
            transport,
            view,
            routes: Default::default(),
            probes: Default::default(),
            calls: JoinSet::new(),
            avatars: AvatarStore::new(dir),
            cached: BTreeSet::new(),
            checked: BTreeSet::new(),
            downloads: JoinSet::new(),
            retry_avatar: HashMap::new(),
            team,
            remote_games: Default::default(),
            opponents: Default::default(),
            invite: None,
            invite_error: None,
            invite_tasks: JoinSet::new(),
        };
        actor.save()?;
        actor.publish(None);
        Ok(actor)
    }
    fn save(&self) -> Result<()> {
        self.db.execute("INSERT INTO party_state(id,body) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET body=excluded.body",
            [serde_json::to_vec(&self.book)?])?;
        Ok(())
    }
    // Keep command acknowledgement, durable membership changes and UI in agreement.
    fn change<T>(&mut self, f: impl FnOnce(&mut Book) -> Result<T>) -> Result<(T, bool)> {
        let before = self.book.clone();
        match f(&mut self.book) {
            Ok(v) => {
                let changed = self.book != before;
                if changed {
                    if let Err(e) = self.save() {
                        self.book = before;
                        return Err(e);
                    }
                    // Only schedule an immediate exchange where the outgoing wire state
                    // changed. A liveness update must never wake the whole address book.
                    let now = now_ms();
                    for (id, path) in &mut self.routes {
                        if before.frame(id, now) != self.book.frame(id, now)
                            || before.has_contact(id) != self.book.has_contact(id)
                        {
                            path.due = None;
                            path.refresh |= path.busy;
                        }
                    }
                }
                Ok((v, changed))
            }
            Err(e) => {
                self.book = before;
                Err(e)
            }
        }
    }
    fn publish(&self, error: Option<String>) {
        let mut next = self.book.snapshot(
            |id| {
                self.routes
                    .get(id)
                    .and_then(|r| r.seen)
                    .is_some_and(|t| t.elapsed() < PRESENT_FOR)
            },
            &self.probes,
            &self.cached,
        );
        next.error = error;
        let invite = self.invite.as_ref().filter(|invite| invite.valid());
        next.invite_code = invite.map(|invite| invite.code.clone());
        next.invite_expires = invite.map_or(0, |invite| invite.expires);
        next.invite_pending = !self.invite_tasks.is_empty();
        next.invite_error = self.invite_error.clone();
        for peer in next.members.iter().chain(&next.contacts).filter(|p| p.online) {
            if let Some(ms) = self.routes.get(&peer.endpoint_id).and_then(|r| r.sync_ms) {
                next.sync_ms.insert(peer.endpoint_id.clone(), ms);
            }
        }
        next.local_game = if self.book.invisible() {
            None
        } else {
            self.team.game()
        };
        for peer in &mut next.contacts {
            peer.game = if peer.online {
                self.remote_games
                    .get(&peer.endpoint_id)
                    .filter(|(_, at)| at.elapsed() < PRESENT_FOR)
                    .map(|(g, _)| g.clone())
            } else {
                None
            };
        }
        next.match_members = next
            .contacts
            .iter()
            .filter(|p| {
                p.online
                    && p.game
                        .as_ref()
                        .is_some_and(|g| Some(g.match_id.as_str()) == self.team.match_id())
            })
            .cloned()
            .collect();
        next.opponent_stats = next
            .contacts
            .iter()
            .filter_map(|p| {
                let (stats, at) = self.opponents.get(&p.endpoint_id)?;
                (at.elapsed() < PRESENT_FOR
                    && Some(stats.match_id.as_str()) == self.team.match_id()
                    && self.team.opposing_contact(&p.endpoint_id))
                .then(|| stats.clone())
            })
            .collect();
        next.incoming
            .retain(|p| p.online || !self.book.hidden(&p.endpoint_id));
        next.outgoing
            .retain(|p| p.online || !self.book.hidden(&p.endpoint_id));
        self.view.send_if_modified(|view| {
            if *view == next {
                false
            } else {
                *view = next;
                true
            }
        });
    }
    fn frame_for(&self, peer: &str) -> Frame {
        let mut frame = self.book.frame(peer, now_ms());
        if self.book.has_contact(peer) {
            frame.telemetry = self.team.scope().cloned().map(Box::new);
            frame.network = true;
            if self.team.opposing_contact(peer) {
                frame.match_stats = self.team.game();
            }
            frame.game = if self.book.invisible() {
                None
            } else {
                self.team.game()
            };
        }
        frame
    }
    fn receive_frame(&mut self, peer: &str, mut frame: Frame) -> Result<bool> {
        let network = frame.network;
        let game = frame.game.take();
        let match_stats = frame.match_stats.take();
        ensure!(
            game.iter()
                .chain(&match_stats)
                .all(crate::model::NetworkGame::valid),
            "Invalid live game status"
        );
        let advertised = if network {
            frame.telemetry.take().map(|s| (String::new(), *s))
        } else {
            frame.take_team_scope()
        };
        let (accepted, _) = self.change(|book| book.receive(peer, frame, now_ms()))?;
        if accepted {
            if !self.book.hidden(peer) && self.book.has_contact(peer) {
                if let Some(game) = game {
                    self.remote_games
                        .insert(peer.into(), (game, Instant::now()));
                } else {
                    self.remote_games.remove(peer);
                }
            } else {
                self.remote_games.remove(peer);
            }
            if network {
                self.team
                    .negotiate_contact(&self.book, peer, advertised.map(|(_, scope)| scope));
                match match_stats.filter(|s| {
                    self.book.has_contact(peer)
                        && Some(s.match_id.as_str()) == self.team.match_id()
                        && self.team.opposing_contact(peer)
                }) {
                    Some(summary) => {
                        self.opponents
                            .insert(peer.into(), (summary, Instant::now()));
                    }
                    None => {
                        self.opponents.remove(peer);
                    }
                }
                return Ok(true);
            }
            let scope = advertised
                .filter(|(group, _)| self.book.member_group(peer) == Some(group.as_str()))
                .map(|(_, scope)| scope);
            self.team.negotiate(&self.book, peer, scope);
        }
        Ok(accepted)
    }
    async fn run(
        mut self,
        commands: &mut mpsc::Receiver<Work>,
        inbound: mpsc::Receiver<IncomingRequest>,
        cancel: &CancellationToken,
        game: &AtomicI64,
        own_avatar: &mut watch::Receiver<Option<String>>,
    ) -> Result<Next> {
        let result = self
            .run_connected(commands, inbound, cancel, game, own_avatar)
            .await;
        // A restarted party actor must never leave the previous actor's frames
        // looking live in the recorder, even if SQLite or discovery failed.
        self.team.stop().await;
        result
    }
    async fn run_connected(
        &mut self,
        commands: &mut mpsc::Receiver<Work>,
        mut inbound: mpsc::Receiver<IncomingRequest>,
        cancel: &CancellationToken,
        game: &AtomicI64,
        own_avatar: &mut watch::Receiver<Option<String>>,
    ) -> Result<Next> {
        let mut interval = tokio::time::interval(Duration::from_millis(350));
        let mut connections = self.transport.connections();
        self.team.observe();
        let local_hash = own_avatar.borrow_and_update().clone();
        self.change(|s| {
            s.set_avatar(local_hash);
            Ok(())
        })?;
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let result = loop {
            self.team.pump(&self.book, &self.transport);
            // At most a handful of invalidations can be generated in one iteration.
            // Backpressure here preserves their order with subsequent incoming frames.
            while !self.team.pending.is_empty() {
                let permit = tokio::select! {
                    _=cancel.cancelled()=>return Ok(Next::Stop),
                    permit=self.team.events.reserve()=>permit.context("Team state consumer stopped")?,
                };
                if let Some(event) = self.team.pending.pop_front() {
                    permit.send(event);
                }
            }
            tokio::select! {
                _=cancel.cancelled()=>break Next::Stop,
                Ok(())=self.team.source.changed()=>{
                    if self.team.observe() { self.announce_scope(); }
                }
                Ok(())=connections.changed()=>{
                    self.team.connections(&connections.borrow_and_update());
                }
                Some(Ok(result))=self.team.calls.join_next(),if !self.team.calls.is_empty()=>{
                    self.team.complete(result);
                }
                Ok(())=own_avatar.changed()=>{
                    let hash=own_avatar.borrow_and_update().clone();
                    self.change(|s|{s.set_avatar(hash);Ok(())})?;self.publish(None);self.pump();
                }
                Some(Ok((id,hash,ok)))=self.downloads.join_next(),if !self.downloads.is_empty()=>{
                    if ok{self.cached.insert(hash);self.retry_avatar.remove(&id);self.publish(None);}
                }
                msg=commands.recv()=>{
                    let Some((cmd,reply))=msg else {break Next::Stop};
                    if cmd==PartyCommand::RotateIdentity {
                        if let Err(e)=self.change(|b| b.command(PartyCommand::Leave,now_ms())) {let _=reply.send(Err(e));continue;}
                        self.calls.abort_all();
                        self.flush_departure().await;
                        let _=tokio::time::timeout(Duration::from_secs(2),self.transport.close()).await;
                        let result=rotate_identity(&self.dir);
                        let _=reply.send(result);
                        break Next::Restart;
                    }
                    let result=match cmd {
                        PartyCommand::PublishInviteCode => {
                            self.invite_error = None;
                            if self.invite.as_ref().is_some_and(|invite| invite.valid()) {
                                Ok(())
                            } else if !self.invite_tasks.is_empty() {
                                Err(anyhow!("Invite operation already in progress"))
                            } else {
                                self.invite_error = None;
                                let endpoint = self.transport.endpoint();
                                self.invite_tasks.spawn(async move {
                                    InviteResult::Published(invites::publish(invites::Scope::Friend, endpoint.secret_key()).await)
                                });
                                Ok(())
                            }
                        },
                        PartyCommand::RequestContact(raw) if canonical_id(&raw).is_err() => {
                            if !self.invite_tasks.is_empty() {
                                Err(anyhow!("Invite operation already in progress"))
                            } else if invites::normalize(&raw).is_err() {
                                Err(anyhow!("Enter the 8-character invite code"))
                            } else {
                                self.invite_error = None;
                                self.invite_tasks.spawn(async move {
                                    InviteResult::Resolved(invites::resolve(invites::Scope::Friend, &raw).await)
                                });
                                Ok(())
                            }
                        },
                        PartyCommand::RequestContact(raw) => {
                            self.invite_error = None;
                            self.change(|s| s.command(PartyCommand::RequestContact(raw), now_ms())).map(|_| self.pump())
                        },
                        PartyCommand::Ping(raw)=>self.ping(&raw),
                        other=>self.change(|s|s.command(other,now_ms())).map(|_|self.pump()),
                    };
                    self.publish(None);let _=reply.send(result);
                }
                Some(done)=self.invite_tasks.join_next(),if !self.invite_tasks.is_empty()=>{
                    let result = match done {
                        Ok(InviteResult::Published(Ok(invite))) => { self.invite = Some(invite); Ok(()) },
                        Ok(InviteResult::Published(Err(error))) | Ok(InviteResult::Resolved(Err(error))) => Err(error),
                        Ok(InviteResult::Resolved(Ok(id))) => self.change(|s| s.command(PartyCommand::RequestContact(id),now_ms())).map(|_|self.pump()),
                        Err(error) => Err(error.into()),
                    };
                    self.invite_error = result.err().map(|error| error.to_string());
                    self.publish(None);
                }
                incoming=inbound.recv()=>{
                    let req=incoming.context("Party endpoint closed")?;
                    if let Err(e)=self.inbound(req){eprintln!("Party packet: {e}");}
                }
                Some(done)=self.calls.join_next(),if !self.calls.is_empty()=>{
                    if let Ok(done)=done{self.completed(done);}
                }
                _=interval.tick()=>{
                    if self.team.expire() { self.announce_scope(); }
                    let now=now_ms();let last=game.load(Ordering::Relaxed);
                    self.change(|s|{s.expire(now); if last>0 && now.saturating_sub(last)<15_000{s.activity(last)} Ok(())})?;
                    self.publish(None);self.pump();
                }
            }
        };
        self.calls.abort_all();
        self.invite_tasks.abort_all();
        if matches!(result, Next::Stop) {
            let _ = tokio::time::timeout(Duration::from_secs(2), self.transport.close()).await;
        }
        Ok(result)
    }
    fn announce_scope(&mut self) {
        for (peer, route) in &mut self.routes {
            if self.book.member(peer) || self.book.has_contact(peer) {
                route.due = None;
                route.refresh |= route.busy;
            }
        }
        self.pump();
    }
    fn inbound(&mut self, request: IncomingRequest) -> Result<()> {
        let IncomingRequest { peer, bytes, reply } = request;
        let answer = match serde_json::from_slice::<Call>(&bytes)? {
            Call::Avatar { hash }
                if (self.book.has_contact(&peer) || self.book.member(&peer))
                    && self.book.avatar(&self.book.id) == Some(hash.as_str()) =>
            {
                let _ = reply.send(self.avatars.get(&hash)?);
                return Ok(());
            }
            Call::Ping { nonce }
                if nonce.len() <= 48
                    && (self.book.member(&peer) || self.book.has_contact(&peer)) =>
            {
                self.routes.entry(peer.clone()).or_default().seen = Some(Instant::now());
                Answer::Pong {
                    nonce,
                    version: VERSION.into(),
                }
            }
            Call::Sync(frame) => {
                if self.receive_frame(&peer, frame)? {
                    self.routes.entry(peer.clone()).or_default().seen = Some(Instant::now());
                    self.pump();
                    Answer::Sync(self.frame_for(&peer))
                } else {
                    Answer::Denied
                }
            }
            Call::Team(update) => {
                let answer = self.team.receive(&self.book, peer, update);
                let _ = reply.send(serde_json::to_vec(&Answer::Team(answer))?);
                return Ok(());
            }
            _ => Answer::Denied,
        };
        let _ = reply.send(serde_json::to_vec(&answer)?);
        self.publish(None);
        Ok(())
    }
    fn ping(&mut self, raw: &str) -> Result<()> {
        let id = canonical_id(raw.trim())?;
        ensure!(
            self.book.has_contact(&id) || self.book.member(&id),
            "Choose a saved contact or party member"
        );
        ensure!(
            self.probes
                .get(&id)
                .is_none_or(|p| p.completed_at.is_some()),
            "Ping is already pending"
        );
        ensure!(
            self.calls.len() < MAX_CALLS + 4,
            "Network is busy, retry shortly"
        );
        let now = now_ms().max(self.probes.get(&id).map_or(0, |p| p.requested_at + 1));
        let nonce = uuid::Uuid::new_v4().to_string();
        self.probes.insert(
            id.clone(),
            PartyProbe {
                requested_at: now,
                ..Default::default()
            },
        );
        self.spawn(
            id,
            Call::Ping {
                nonce: nonce.clone(),
            },
            Some((nonce, now, Instant::now())),
        );
        Ok(())
    }
    fn pump(&mut self) {
        let now = Instant::now();
        let mut ids = self.book.connected_ids();
        self.pump_avatars(&ids);
        self.routes.retain(|id, _| ids.binary_search(id).is_ok());
        self.opponents
            .retain(|id, (_, at)| self.book.has_contact(id) && at.elapsed() < PRESENT_FOR);
        self.probes.retain(|id, _| ids.binary_search(id).is_ok());
        // Oldest unserved contact gets a turn, even if several endpoints are offline.
        ids.sort_by_key(|id| {
            (
                !self.book.priority(id),
                self.routes.get(id).and_then(|r| r.due),
            )
        });
        let mut background = self
            .routes
            .iter()
            .filter(|(id, r)| r.busy && !self.book.priority(id))
            .count();
        for id in ids {
            if self.calls.len() >= MAX_CALLS {
                break;
            }
            let priority = self.book.priority(&id);
            if !priority && background >= 3 {
                continue;
            }
            let r = self.routes.entry(id.clone()).or_default();
            if r.busy || r.due.is_some_and(|t| t > now) {
                continue;
            }
            r.busy = true;
            r.started = Some(Instant::now());
            if !priority {
                background += 1;
            }
            let call = Call::Sync(self.frame_for(&id));
            self.spawn(id, call, None);
        }
    }
    fn pump_avatars(&mut self, ids: &[String]) {
        self.retry_avatar
            .retain(|id, _| ids.binary_search(id).is_ok());
        let referenced: BTreeSet<&str> = ids.iter().filter_map(|id| self.book.avatar(id)).collect();
        self.cached
            .retain(|hash| referenced.contains(hash.as_str()));
        self.checked
            .retain(|hash| referenced.contains(hash.as_str()));
        for id in ids {
            if self.downloads.len() >= 2 {
                break;
            }
            if !self.book.has_contact(id) && !self.book.member(id) {
                continue;
            }
            let Some(hash) = self.book.avatar(id) else {
                continue;
            };
            if self.cached.contains(hash) {
                continue;
            }
            if self.checked.insert(hash.to_owned())
                && self.avatars.contains(hash)
                && self.avatars.get(hash).is_ok()
            {
                self.cached.insert(hash.to_owned());
                continue;
            }
            if !self
                .routes
                .get(id)
                .and_then(|r| r.seen)
                .is_some_and(|t| t.elapsed() < PRESENT_FOR)
            {
                continue;
            }
            if self
                .retry_avatar
                .get(id)
                .is_some_and(|(candidate, until)| candidate == hash && *until > Instant::now())
            {
                continue;
            }
            let (hash, id) = (hash.to_owned(), id.clone());
            self.retry_avatar.insert(
                id.clone(),
                (hash.clone(), Instant::now() + Duration::from_secs(90)),
            );
            let (transport, store) = (self.transport.clone(), self.avatars.clone());
            self.downloads.spawn(async move {
                let run = async {
                    let response = transport
                        .request(
                            &id,
                            serde_json::to_vec(&Call::Avatar { hash: hash.clone() })?,
                        )
                        .await?;
                    store.put(&hash, &response)
                };
                let ok = run.await.is_ok();
                (id, hash, ok)
            });
        }
    }
    async fn flush_departure(&mut self) {
        let mut out = JoinSet::new();
        for id in self
            .book
            .connected_ids()
            .into_iter()
            .filter(|id| self.book.queued(id))
        {
            let mut book = self.book.clone();
            let transport = self.transport.clone();
            out.spawn(async move {
                for _ in 0..4 {
                    let call = serde_json::to_vec(&Call::Sync(book.frame(&id, now_ms())))?;
                    let response = transport.request(&id, call).await?;
                    if let Answer::Sync(frame) = serde_json::from_slice(&response)? {
                        book.receive(&id, frame, now_ms())?;
                    }
                    if !book.queued(&id) {
                        break;
                    }
                }
                Ok::<_, anyhow::Error>(())
            });
        }
        let _ = tokio::time::timeout(Duration::from_millis(2500), async {
            while out.join_next().await.is_some() {}
        })
        .await;
    }
    fn spawn(&mut self, peer: String, call: Call, ping: Option<(String, i64, Instant)>) {
        let transport = self.transport.clone();
        self.calls.spawn(async move {
            let run = async {
                let bytes = transport.request(&peer, serde_json::to_vec(&call)?).await?;
                Ok(serde_json::from_slice(&bytes)?)
            };
            let result = if ping.is_some() {
                tokio::time::timeout(PING_TIMEOUT, run)
                    .await
                    .map_err(|_| anyhow!("Ping timed out"))
                    .and_then(|r| r)
            } else {
                run.await
            };
            Exchange { peer, ping, result }
        });
    }
    fn completed(&mut self, ex: Exchange) {
        let id = &ex.peer;
        if let Some((nonce, requested, start)) = ex.ping {
            if let Some(p) = self
                .probes
                .get_mut(id)
                .filter(|p| p.requested_at == requested)
            {
                p.completed_at = Some(now_ms().max(requested));
                match ex.result {
                    Ok(Answer::Pong {
                        nonce: returned,
                        version,
                    }) if returned == nonce
                        && !version.is_empty()
                        && version.len() <= 64
                        && !version.chars().any(char::is_control) =>
                    {
                        p.rtt_ms = Some(start.elapsed().as_millis() as u64);
                        p.version = Some(version);
                        self.routes.entry(id.clone()).or_default().seen = Some(Instant::now());
                    }
                    Err(e) => p.error = Some(format!("{e:#}")),
                    _ => p.error = Some("Peer did not confirm the ping".into()),
                }
            }
        } else {
            let success = match ex.result {
                Ok(Answer::Sync(frame)) => match self.receive_frame(id, frame) {
                    Ok(accepted) => accepted,
                    Err(e) => {
                        eprintln!("Party sync: {e}");
                        false
                    }
                },
                _ => false,
            };
            let route = self.routes.entry(id.clone()).or_default();
            route.busy = false;
            route.sync_ms = route.started.take().filter(|_| success)
                .map(|start| start.elapsed().as_millis() as u64);
            let pause = if success {
                route.failures = 0;
                route.seen = Some(Instant::now());
                if self.book.queued(id) || route.refresh {
                    0
                } else if self.book.priority(id) || self.book.has_contact(id) {
                    3
                } else {
                    8
                }
            } else {
                route.failures = route.failures.saturating_add(1);
                (1u64 << route.failures.min(5)).min(if self.book.member(id) { 12 } else { 32 })
            };
            route.due = Some(Instant::now() + Duration::from_secs(pause));
            route.refresh = false;
            if pause == 0 {
                self.pump();
            }
        }
        self.publish(None);
    }
}
