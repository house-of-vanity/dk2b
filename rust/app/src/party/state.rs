use crate::model::{PartyCommand, PartyPeer, PartyProbe, PartySnapshot};
use crate::party_transport::canonical_id;
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
#[cfg(test)]
mod tests;

pub(super) const LIFETIME: i64 = 3 * 60 * 60 * 1000;
const CAPACITY: usize = 5;
const MAX_CONTACTS: usize = 256;
const MAX_INCOMING: usize = 12;
const MAX_QUEUE: usize = 24;
const MAX_KNOWN: usize = 384;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Profile {
    nickname: String,
    revision: u64,
    #[serde(default)]
    avatar_hash: Option<String>,
    #[serde(default)]
    invisible: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Invite {
    group: String,
    token: u64,
    expires: i64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Group {
    id: String,
    owner: String,
    members: BTreeSet<String>,
    revision: u64,
    active: i64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Frame {
    #[serde(default)]
    pub(super) network: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) game: Option<crate::model::NetworkGame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) match_stats: Option<crate::model::NetworkGame>,
    profile: Profile,
    ack: u64,
    op: Option<Operation>,
    group: Option<Presence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) telemetry: Option<Box<super::telemetry::Scope>>,
}
impl Frame {
    pub(super) fn take_team_scope(&mut self) -> Option<(String, super::telemetry::Scope)> {
        Some((self.group.as_ref()?.id.clone(), *self.telemetry.take()?))
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Presence {
    id: String,
    roster: Option<Roster>,
    game_age: Option<i64>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Roster {
    revision: u64,
    members: Vec<String>,
    idle_ms: i64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Delivery {
    seq: u64,
    expires: i64,
    message: Message,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Operation {
    seq: u64,
    remaining_ms: i64,
    message: Message,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Message {
    ContactRequest,
    ContactAccept(u64),
    ContactDecline(u64),
    Invite(String),
    Accept(String, u64),
    Decline(String, u64),
    Leave(String),
    Nominate(String, String),
    Transfer(String, u64, Vec<String>),
    Closed(String),
    Reciprocal {
        chosen: String,
        token: u64,
        other: String,
        other_token: u64,
    },
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Peer {
    #[serde(default)]
    contact_in: Option<Invite>,
    #[serde(default)]
    contact_out: Option<Invite>,
    contact: bool,
    profile: Option<Profile>,
    received: u64,
    queue: Vec<Delivery>,
    incoming: Option<Invite>,
    outgoing: Option<Invite>,
    #[serde(default)]
    keep_until: i64,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Book {
    pub id: String,
    profile: Profile,
    sequence: u64,
    group: Option<Group>,
    local_game: Option<i64>,
    peers: BTreeMap<String, Peer>,
}

pub(super) fn default_nickname() -> String {
    for key in ["COMPUTERNAME", "HOSTNAME"] {
        if let Ok(value) = std::env::var(key)
            && valid_name(value.trim())
        {
            return value.trim().into();
        }
    }
    if let Ok(value) = std::fs::read_to_string("/etc/hostname")
        && valid_name(value.trim())
    {
        return value.trim().into();
    }
    if let Ok(output) = std::process::Command::new("hostname").output() {
        let value = String::from_utf8_lossy(&output.stdout);
        if valid_name(value.trim()) {
            return value.trim().into();
        }
    }
    "Player".into()
}

fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= 48 && !s.chars().any(char::is_control)
}
fn valid_group(s: &str) -> bool {
    uuid::Uuid::parse_str(s).is_ok()
}
fn valid_roster(ids: &[String], own: &str) -> bool {
    !ids.is_empty()
        && ids.len() <= CAPACITY
        && ids.iter().any(|id| id == own)
        && ids.iter().collect::<BTreeSet<_>>().len() == ids.len()
        && ids.iter().all(|x| canonical_id(x).is_ok_and(|s| s == *x))
}
impl Book {
    pub fn new(id: String, nickname: String) -> Self {
        Self {
            id,
            profile: Profile {
                nickname,
                revision: 1,
                avatar_hash: None,
                invisible: false,
            },
            sequence: 0,
            group: None,
            local_game: None,
            peers: Default::default(),
        }
    }
    pub fn reset_identity(&mut self, new_id: String) {
        self.id = new_id;
        self.group = None;
        self.local_game = None;
        self.sequence = 0;
        self.peers.retain(|id, p| p.contact && id != &self.id);
        for p in self.peers.values_mut() {
            *p = Peer {
                contact: true,
                profile: p.profile.take(),
                ..Default::default()
            };
        }
    }
    pub fn connected_ids(&self) -> Vec<String> {
        self.peers
            .iter()
            .filter(|(id, p)| {
                p.contact
                    || p.contact_in.is_some()
                    || p.contact_out.is_some()
                    || !p.queue.is_empty()
                    || p.incoming.is_some()
                    || p.outgoing.is_some()
                    || self.member(id)
            })
            .map(|(id, _)| id.clone())
            .collect()
    }
    pub fn member(&self, id: &str) -> bool {
        self.group.as_ref().is_some_and(|g| g.members.contains(id))
    }
    pub fn member_group(&self, id: &str) -> Option<&str> {
        self.group
            .as_ref()
            .filter(|g| g.members.contains(id))
            .map(|g| g.id.as_str())
    }
    pub fn nickname(&self, id: &str) -> String {
        self.peers
            .get(id)
            .and_then(|p| p.profile.as_ref())
            .map_or_else(|| id.chars().take(10).collect(), |p| p.nickname.clone())
    }
    pub fn has_contact(&self, id: &str) -> bool {
        self.peers.get(id).is_some_and(|p| p.contact)
    }
    pub fn invisible(&self) -> bool {
        self.profile.invisible
    }
    pub fn hidden(&self, id: &str) -> bool {
        self.peers
            .get(id)
            .and_then(|p| p.profile.as_ref())
            .is_some_and(|p| p.invisible)
    }
    pub fn avatar(&self, id: &str) -> Option<&str> {
        if id == self.id {
            self.profile.avatar_hash.as_deref()
        } else {
            self.peers.get(id)?.profile.as_ref()?.avatar_hash.as_deref()
        }
    }
    pub fn set_avatar(&mut self, hash: Option<String>) {
        if self.profile.avatar_hash != hash {
            self.profile.avatar_hash = hash;
            self.profile.revision += 1;
        }
    }
    pub fn priority(&self, id: &str) -> bool {
        self.member(id)
            || self.peers.get(id).is_some_and(|p| {
                !p.queue.is_empty() || p.outgoing.is_some() || p.incoming.is_some()
            })
    }
    pub fn queued(&self, id: &str) -> bool {
        self.peers.get(id).is_some_and(|p| !p.queue.is_empty())
    }
    fn open(&mut self, now: i64) {
        self.group.get_or_insert_with(|| Group {
            id: uuid::Uuid::new_v4().to_string(),
            owner: self.id.clone(),
            members: BTreeSet::from([self.id.clone()]),
            revision: 1,
            active: now,
        });
    }
    fn enqueue(&mut self, id: &str, message: Message, now: i64) -> Result<u64> {
        ensure!(id != self.id, "Cannot contact this endpoint itself");
        let p = self.peers.entry(id.into()).or_default();
        ensure!(
            p.queue.len() < MAX_QUEUE,
            "Too many pending messages for this peer"
        );
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("Party sequence exhausted"))?;
        p.queue.push(Delivery {
            seq: self.sequence,
            expires: now + LIFETIME,
            message,
        });
        Ok(self.sequence)
    }
    fn invite(&mut self, target: &str, now: i64) -> Result<()> {
        ensure!(
            target != self.id && !self.member(target),
            "Player is already in the party"
        );
        ensure!(
            self.peers.contains_key(target) || self.peers.len() < MAX_KNOWN,
            "Contact list is full"
        );
        self.open(now);
        let g = self.group.as_ref().unwrap();
        let (owner, group) = (g.owner.clone(), g.id.clone());
        ensure!(g.members.len() < CAPACITY, "Party is full");
        if self.peers.get(target).is_some_and(|p| p.outgoing.is_some()) {
            return Ok(());
        }
        if owner != self.id {
            self.enqueue(&owner, Message::Nominate(group, target.into()), now)?;
            return Ok(());
        }
        let reserved = self.peers.values().filter(|p| p.outgoing.is_some()).count();
        ensure!(
            g.members.len() + reserved < CAPACITY,
            "All party slots are occupied or invited"
        );
        let token = self.enqueue(target, Message::Invite(group.clone()), now)?;
        self.peers.get_mut(target).unwrap().outgoing = Some(Invite {
            group,
            token,
            expires: now + LIFETIME,
        });
        Ok(())
    }
    pub fn command(&mut self, cmd: PartyCommand, now: i64) -> Result<()> {
        match cmd {
            PartyCommand::SetInvisible(value) => {
                if self.profile.invisible != value {
                    self.profile.invisible = value;
                    self.profile.revision += 1;
                }
            }
            PartyCommand::RequestContact(raw) => {
                let id = canonical_id(raw.trim())?;
                ensure!(id != self.id, "This is your own endpoint");
                ensure!(
                    self.peers.len() < MAX_KNOWN || self.peers.contains_key(&id),
                    "Contact list is full"
                );
                if !self.has_contact(&id)
                    && !self.peers.get(&id).is_some_and(|p| p.contact_out.is_some())
                {
                    let token = self.enqueue(&id, Message::ContactRequest, now)?;
                    self.peers.get_mut(&id).unwrap().contact_out = Some(Invite {
                        group: String::new(),
                        token,
                        expires: now + LIFETIME,
                    });
                }
            }
            PartyCommand::AcceptContact(raw) => {
                let id = canonical_id(raw.trim())?;
                if let Some(invite) = self
                    .peers
                    .get_mut(&id)
                    .and_then(|p| p.contact_in.take())
                    .filter(|i| i.expires > now)
                {
                    ensure!(
                        self.peers.values().filter(|p| p.contact).count() < MAX_CONTACTS,
                        "Contact list is full"
                    );
                    self.peers.get_mut(&id).unwrap().contact = true;
                    self.enqueue(&id, Message::ContactAccept(invite.token), now)?;
                } else {
                    self.command(PartyCommand::Accept(id), now)?;
                }
            }
            PartyCommand::DeclineContact(raw) => {
                let id = canonical_id(raw.trim())?;
                if let Some(invite) = self.peers.get_mut(&id).and_then(|p| p.contact_in.take()) {
                    self.enqueue(&id, Message::ContactDecline(invite.token), now)?;
                } else {
                    self.command(PartyCommand::Decline(id), now)?;
                }
            }
            PartyCommand::SetNickname(s) => {
                let name = s.trim();
                ensure!(valid_name(name), "Enter a nickname of 1–48 characters");
                if self.profile.nickname != name {
                    self.profile.nickname = name.into();
                    self.profile.revision += 1;
                }
            }
            PartyCommand::AddContact(raw) => {
                let id = canonical_id(raw.trim())?;
                ensure!(id != self.id, "This is your own endpoint");
                ensure!(
                    self.has_contact(&id)
                        || self.peers.values().filter(|p| p.contact).count() < MAX_CONTACTS,
                    "Contact list is full"
                );
                self.peers.entry(id).or_default().contact = true;
            }
            PartyCommand::ForgetContact(raw) => {
                let id = canonical_id(raw.trim())?;
                if let Some(p) = self.peers.get_mut(&id) {
                    p.contact = false;
                }
            }
            PartyCommand::Invite(raw) => {
                let id = canonical_id(raw.trim())?;
                self.invite(&id, now)?;
            }
            PartyCommand::Accept(raw) | PartyCommand::Decline(raw) if raw.is_empty() => {
                bail!("Missing peer")
            }
            PartyCommand::Accept(raw) => {
                let id = canonical_id(raw.trim())?;
                let invite = self
                    .peers
                    .get(&id)
                    .and_then(|p| p.incoming.clone())
                    .filter(|i| i.expires > now)
                    .ok_or_else(|| anyhow::anyhow!("Invitation has expired"))?;
                // Simultaneous invitations are resolved by the first explicit acceptance.
                ensure!(
                    self.group.as_ref().is_none_or(|g| g.members.len() == 1),
                    "Leave your current party first"
                );
                if id > self.id
                    && let Some(out) = self.peers[&id].outgoing.clone()
                    && self
                        .group
                        .as_ref()
                        .is_some_and(|g| g.owner == self.id && g.id == out.group)
                {
                    // Both endpoints invited each other. Keep the lower ID's party and
                    // acknowledge the higher ID's exact invitation; this also converges
                    // when both users click Accept before either peer hears from the other.
                    self.peers.get_mut(&id).unwrap().incoming = None;
                    self.enqueue(
                        &id,
                        Message::Reciprocal {
                            chosen: out.group,
                            token: out.token,
                            other: invite.group,
                            other_token: invite.token,
                        },
                        now,
                    )?;
                    return Ok(());
                }
                if self.group.is_some() {
                    self.leave(now)?;
                }
                self.group = Some(Group {
                    id: invite.group.clone(),
                    owner: id.clone(),
                    members: BTreeSet::from([self.id.clone(), id.clone()]),
                    revision: 0,
                    active: now,
                });
                let p = self.peers.get_mut(&id).unwrap();
                p.contact = true;
                p.incoming = None;
                self.enqueue(&id, Message::Accept(invite.group, invite.token), now)?;
            }
            PartyCommand::Decline(raw) => {
                let id = canonical_id(raw.trim())?;
                if let Some(inv) = self.peers.get_mut(&id).and_then(|p| p.incoming.take()) {
                    self.enqueue(&id, Message::Decline(inv.group, inv.token), now)?;
                }
            }
            PartyCommand::Leave => self.leave(now)?,
            _ => bail!("Unsupported party command"),
        }
        Ok(())
    }
    fn leave(&mut self, now: i64) -> Result<()> {
        let Some(mut g) = self.group.take() else {
            return Ok(());
        };
        self.local_game = None;
        let mut cancelled = Vec::new();
        for (id, p) in &mut self.peers {
            if p.outgoing.take().is_some() {
                cancelled.push(id.clone());
            }
            p.queue.retain(|d|!matches!(&d.message,Message::Invite(group)|Message::Accept(group,_)|Message::Nominate(group,_) if group==&g.id));
        }
        for id in cancelled {
            self.enqueue(&id, Message::Closed(g.id.clone()), now)?;
        }
        g.members.remove(&self.id);
        let peers: Vec<_> = g.members.into_iter().collect();
        for peer in &peers {
            let action = if g.owner == self.id && peers.len() > 1 {
                Message::Transfer(g.id.clone(), g.revision + 1, peers.clone())
            } else if g.owner == self.id {
                Message::Closed(g.id.clone())
            } else {
                Message::Leave(g.id.clone())
            };
            self.enqueue(peer, action, now)?;
        }
        Ok(())
    }
    pub fn expire(&mut self, now: i64) {
        if self
            .group
            .as_ref()
            .is_some_and(|g| now >= g.active.saturating_add(LIFETIME))
        {
            self.group = None;
            self.local_game = None;
            for p in self.peers.values_mut() {
                p.outgoing = None;
                p.queue.retain(|d| {
                    !matches!(
                        d.message,
                        Message::Invite(_) | Message::Accept(_, _) | Message::Nominate(_, _)
                    )
                });
            }
        }
        let members = self.group.as_ref().map(|g| &g.members);
        self.peers.retain(|id, p| {
            if p.incoming.as_ref().is_some_and(|i| i.expires <= now) {
                p.incoming = None
            }
            if p.contact_in.as_ref().is_some_and(|i| i.expires <= now) {
                p.contact_in = None;
            }
            if p.contact_out.as_ref().is_some_and(|i| i.expires <= now) {
                p.contact_out = None;
            }
            if p.outgoing.as_ref().is_some_and(|i| i.expires <= now) {
                p.outgoing = None
            }
            p.queue.retain(|d| d.expires > now);
            p.contact
                || p.contact_in.is_some()
                || p.contact_out.is_some()
                || p.incoming.is_some()
                || p.outgoing.is_some()
                || !p.queue.is_empty()
                || members.is_some_and(|m| m.contains(id))
                || p.keep_until > now
        });
    }
    pub fn activity(&mut self, now: i64) {
        if let Some(g) = &mut self.group
            && self.local_game.is_none_or(|old| now - old >= 10_000)
        {
            self.local_game = Some(now);
            g.active = g.active.max(now);
        }
    }
    pub fn frame(&self, id: &str, now: i64) -> Frame {
        let p = self.peers.get(id);
        let group = self
            .group
            .as_ref()
            .filter(|g| g.members.contains(id))
            .map(|g| Presence {
                id: g.id.clone(),
                roster: (g.owner == self.id).then(|| Roster {
                    revision: g.revision,
                    members: g.members.iter().cloned().collect(),
                    idle_ms: now.saturating_sub(g.active).clamp(0, LIFETIME),
                }),
                game_age: self
                    .local_game
                    .map(|time| now.saturating_sub(time).max(0))
                    .filter(|age| *age < LIFETIME),
            });
        Frame {
            network: false,
            game: None,
            match_stats: None,
            profile: self.profile.clone(),
            telemetry: None,
            ack: p.map_or(0, |p| p.received),
            op: p
                .and_then(|p| p.queue.first())
                .filter(|d| d.expires > now)
                .map(|d| Operation {
                    seq: d.seq,
                    remaining_ms: d.expires.saturating_sub(now).min(LIFETIME),
                    message: d.message.clone(),
                }),
            group,
        }
    }
    pub fn receive(&mut self, id: &str, frame: Frame, now: i64) -> Result<bool> {
        ensure!(
            frame
                .profile
                .avatar_hash
                .as_deref()
                .is_none_or(crate::party_avatar::valid_hash),
            "Invalid avatar hash"
        );
        ensure!(
            valid_name(&frame.profile.nickname) && frame.profile.revision > 0,
            "Invalid peer profile"
        );
        let pending_contact = self
            .peers
            .get(id)
            .is_some_and(|p| p.contact_out.is_some() || p.contact_in.is_some());
        let request = matches!(
            frame.op.as_ref().map(|o| &o.message),
            Some(Message::ContactRequest)
        ) || matches!(frame.op.as_ref().map(|o|&o.message),Some(Message::Invite(g)) if valid_group(g));
        if !self.has_contact(id)
            && !self.priority(id)
            && !pending_contact
            && (!request
                || (!self.peers.contains_key(id) && self.peers.len() >= MAX_KNOWN)
                || self
                    .peers
                    .values()
                    .filter(|p| p.incoming.is_some() || p.contact_in.is_some())
                    .count()
                    >= MAX_INCOMING)
        {
            return Ok(false);
        }
        let p = self.peers.entry(id.into()).or_default();
        if p.profile
            .as_ref()
            .is_none_or(|v| v.revision < frame.profile.revision)
        {
            p.profile = Some(frame.profile);
        }
        // Acknowledgements apply only to the head which could actually have been transmitted.
        if p.queue.first().is_some_and(|d| d.seq == frame.ack) {
            p.queue.remove(0);
        }
        if let Some(op) = frame.op
            && op.seq > p.received
        {
            p.received = op.seq;
            p.keep_until = now + LIFETIME;
            if (1..=LIFETIME).contains(&op.remaining_ms) {
                self.apply(id, op, now)?;
            }
        }
        if let Some(presence) = frame.group
            && self.member(id)
            && let Some(g) = self.group.as_mut().filter(|g| g.id == presence.id)
        {
            if let Some(age) = presence.game_age.filter(|age| (0..LIFETIME).contains(age)) {
                let activity = now - age;
                if activity > g.active + 2_000 {
                    g.active = activity;
                }
            }
            if let Some(Roster {
                revision,
                members: roster,
                idle_ms,
            }) = presence.roster
                && id == g.owner
                && revision > g.revision
                && valid_roster(&roster, &self.id)
                && roster.iter().any(|member| member == id)
            {
                if g.revision == 0 {
                    // Joining a pre-existing idle party must not restart its lifetime.
                    g.active = now
                        .saturating_sub(idle_ms.clamp(0, LIFETIME))
                        .max(self.local_game.unwrap_or(0));
                }
                g.revision = revision;
                g.members = roster.iter().cloned().collect();
                for member in roster.into_iter().filter(|id| id != &self.id) {
                    self.peers.entry(member).or_default().contact = true;
                }
            }
        }
        Ok(true)
    }
    fn apply(&mut self, id: &str, op: Operation, now: i64) -> Result<()> {
        let seq = op.seq;
        match op.message {
            Message::ContactRequest => {
                if self.has_contact(id)
                    || self.peers.get(id).is_some_and(|p| p.contact_out.is_some())
                {
                    self.peers.get_mut(id).unwrap().contact = true;
                    self.peers.get_mut(id).unwrap().contact_out = None;
                    self.enqueue(id, Message::ContactAccept(seq), now)?;
                } else {
                    self.peers.get_mut(id).unwrap().contact_in = Some(Invite {
                        group: String::new(),
                        token: seq,
                        expires: now + op.remaining_ms,
                    });
                }
            }
            Message::ContactAccept(token) => {
                if self.peers[id]
                    .contact_out
                    .as_ref()
                    .is_some_and(|i| i.token == token && i.expires > now)
                {
                    let p = self.peers.get_mut(id).unwrap();
                    p.contact = true;
                    p.contact_out = None;
                    p.contact_in = None;
                }
            }
            Message::ContactDecline(token) => {
                if self.peers[id]
                    .contact_out
                    .as_ref()
                    .is_some_and(|i| i.token == token)
                {
                    self.peers.get_mut(id).unwrap().contact_out = None;
                }
            }
            Message::Reciprocal {
                chosen,
                token,
                other,
                other_token,
            } if id < self.id.as_str() => {
                let p = &self.peers[id];
                let both = p
                    .incoming
                    .as_ref()
                    .is_some_and(|i| i.group == chosen && i.token == token && i.expires > now)
                    && p.outgoing.as_ref().is_some_and(|i| {
                        i.group == other && i.token == other_token && i.expires > now
                    });
                if both {
                    self.command(PartyCommand::Accept(id.into()), now)?;
                }
            }
            Message::Invite(group) if valid_group(&group) => {
                if self.group.as_ref().is_some_and(|g| g.members.len() > 1) {
                    self.enqueue(id, Message::Decline(group, seq), now)?;
                } else {
                    self.peers.get_mut(id).unwrap().incoming = Some(Invite {
                        group,
                        token: seq,
                        expires: now + op.remaining_ms,
                    });
                }
            }
            Message::Accept(group, token) => {
                let valid = self.peers[id]
                    .outgoing
                    .as_ref()
                    .is_some_and(|i| i.group == group && i.token == token && i.expires > now);
                if valid
                    && let Some(g) = self.group.as_mut().filter(|g| {
                        g.owner == self.id && g.id == group && g.members.len() < CAPACITY
                    })
                {
                    let p = self.peers.get_mut(id).unwrap();
                    p.contact = true;
                    p.outgoing = None;
                    g.members.insert(id.into());
                    g.revision += 1;
                } else if !self
                    .group
                    .as_ref()
                    .is_some_and(|g| g.id == group && g.members.contains(id))
                {
                    self.enqueue(id, Message::Closed(group), now)?;
                }
            }
            Message::Decline(group, token) => {
                let p = self.peers.get_mut(id).unwrap();
                if p.outgoing
                    .as_ref()
                    .is_some_and(|i| i.group == group && i.token == token)
                {
                    p.outgoing = None;
                }
            }
            Message::Nominate(group, target)
                if self.member(id)
                    && self
                        .group
                        .as_ref()
                        .is_some_and(|g| g.id == group && g.owner == self.id) =>
            {
                if canonical_id(&target).is_ok_and(|s| s == target) {
                    let _ = self.invite(&target, now);
                }
            }
            Message::Leave(group)
                if self.member(id)
                    && self
                        .group
                        .as_ref()
                        .is_some_and(|g| g.id == group && g.owner == self.id) =>
            {
                let g = self.group.as_mut().unwrap();
                if g.members.remove(id) {
                    g.revision += 1;
                }
                if g.members.len() == 1 && !self.peers.values().any(|p| p.outgoing.is_some()) {
                    self.group = None;
                    self.local_game = None;
                }
            }
            Message::Closed(group) => {
                if self.peers[id]
                    .incoming
                    .as_ref()
                    .is_some_and(|i| i.group == group)
                {
                    self.peers.get_mut(id).unwrap().incoming = None;
                }
                if self
                    .group
                    .as_ref()
                    .is_some_and(|g| g.id == group && g.owner == id)
                {
                    self.group = None;
                    self.local_game = None;
                }
            }
            Message::Transfer(group, rev, roster)
                if valid_roster(&roster, &self.id) && !roster.iter().any(|p| p == id) =>
            {
                if let Some(g) = self
                    .group
                    .as_mut()
                    .filter(|g| g.id == group && g.owner == id && rev > g.revision)
                {
                    g.members = roster.into_iter().collect();
                    g.owner = g.members.first().unwrap().clone();
                    g.revision = rev;
                    for member in g.members.iter().filter(|m| *m != &self.id) {
                        self.peers.entry(member.clone()).or_default().contact = true;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub fn snapshot(
        &self,
        online: impl Fn(&str) -> bool,
        probes: &BTreeMap<String, PartyProbe>,
        cached: &BTreeSet<String>,
    ) -> PartySnapshot {
        let mut s = PartySnapshot {
            invisible: self.profile.invisible,
            endpoint_id: self.id.clone(),
            nickname: self.profile.nickname.clone(),
            avatar_hash: self.profile.avatar_hash.clone(),
            party_id: self.group.as_ref().map(|g| g.id.clone()),
            ..Default::default()
        };
        for (id, p) in &self.peers {
            let row = PartyPeer {
                game: None,
                endpoint_id: id.clone(),
                nickname: p
                    .profile
                    .as_ref()
                    .map_or_else(|| id.chars().take(10).collect(), |v| v.nickname.clone()),
                online: online(id) && !p.profile.as_ref().is_some_and(|p| p.invisible),
                avatar_hash: self
                    .avatar(id)
                    .filter(|hash| cached.contains(*hash))
                    .map(str::to_owned),
                probe: if p.profile.as_ref().is_some_and(|p| p.invisible) {
                    None
                } else {
                    probes.get(id).cloned()
                },
            };
            if p.contact {
                s.contacts.push(row.clone())
            }
            if self.member(id) {
                s.members.push(row.clone())
            }
            if p.incoming.is_some() || p.contact_in.is_some() {
                s.incoming.push(row.clone())
            }
            if p.outgoing.is_some() || p.contact_out.is_some() {
                s.outgoing.push(row)
            }
        }
        for rows in [
            &mut s.contacts,
            &mut s.members,
            &mut s.incoming,
            &mut s.outgoing,
        ] {
            rows.sort_by_cached_key(|p| {
                (!p.online, p.nickname.to_lowercase(), p.endpoint_id.clone())
            });
        }
        s
    }
}
