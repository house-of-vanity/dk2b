//! Exercise the production actor, wire protocol and SQLite journal together.
//! Only endpoint discovery and the Steam avatar input are supplied by the test.
use super::*;
use crate::party_transport::loopback;
use iroh::{SecretKey, address_lookup::memory::MemoryLookup};
use tempfile::TempDir;
use tokio::{task::JoinHandle, time::timeout};

const WAIT: Duration = Duration::from_secs(15);

/// Reopening an installation keeps its key and database and binds a new UDP port.
struct Installation {
    directory: TempDir,
    key: SecretKey,
}

impl Installation {
    fn new() -> Result<Self> {
        Ok(Self {
            directory: tempfile::tempdir()?,
            key: SecretKey::generate(),
        })
    }

    fn id(&self) -> String {
        self.key.public().to_string()
    }

    async fn start(&self, lookup: &MemoryLookup) -> Result<Node> {
        let (transport, inbound) = loopback::open(self.key.clone(), lookup.clone()).await?;
        let (view, state) = watch::channel(PartySnapshot::default());
        let (local, source) = watch::channel(telemetry::Observation::default());
        let (events, remote) = mpsc::channel(128);
        let actor = Actor::open(
            self.directory.path(),
            transport,
            view,
            telemetry::TeamSync::new(source, events),
        )?;
        let (commands, mut receiver) = mpsc::channel(8);
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let task = tokio::spawn(async move {
            let (_source, mut avatar) = watch::channel(None);
            let game = AtomicI64::new(0);
            actor
                .run(&mut receiver, inbound, &token, &game, &mut avatar)
                .await?;
            Ok(())
        });
        Ok(Node {
            commands,
            state,
            cancel,
            task,
            local,
            remote,
        })
    }
}

struct Node {
    commands: mpsc::Sender<Work>,
    state: watch::Receiver<PartySnapshot>,
    cancel: CancellationToken,
    task: JoinHandle<Result<()>>,
    local: watch::Sender<telemetry::Observation>,
    remote: mpsc::Receiver<TeamEvent>,
}

impl Node {
    fn observe(&self, state: TeamFrame) {
        self.local
            .send_replace(telemetry::Observation::new(Some(state), Duration::ZERO));
    }
    async fn next_team(
        &mut self,
        peer: &str,
        predicate: impl Fn(Option<&TeamFrame>) -> bool,
    ) -> Result<TeamEvent> {
        timeout(WAIT, async {
            while let Some(event) = self.remote.recv().await {
                if event.peer == peer && predicate(event.state.as_ref()) {
                    return Ok(event);
                }
            }
            Err(anyhow!("peer event source stopped"))
        })
        .await
        .context("matching team update not received")?
    }
    async fn command(&self, command: PartyCommand) -> Result<()> {
        let (reply, result) = oneshot::channel();
        timeout(WAIT, async {
            self.commands
                .send((command, reply))
                .await
                .map_err(|_| anyhow!("actor stopped"))?;
            result.await?
        })
        .await
        .context("actor did not acknowledge command")?
    }

    async fn wait_for(
        &self,
        description: &str,
        condition: impl Fn(&PartySnapshot) -> bool,
    ) -> Result<PartySnapshot> {
        let mut state = self.state.clone();
        let observed = timeout(WAIT, state.wait_for(condition)).await;
        match observed {
            Ok(snapshot) => Ok(snapshot.context("party actor stopped")?.clone()),
            Err(_) => Err(anyhow!(
                "timed out waiting for {description}; last snapshot: {:?}",
                self.state.borrow()
            )),
        }
    }

    async fn stop(self) -> Result<()> {
        self.cancel.cancel();
        timeout(WAIT, self.task)
            .await
            .context("actor failed to stop")??
    }
}

fn observation(account: &str, team: &str, clock: f64, cooldown: i32) -> TeamFrame {
    TeamFrame::from_gsi(&serde_json::json!({
        "map":{"matchid":"123456", "clock_time":clock},
        "player":{"steamid":account, "team_name":team},
        "hero":{"name":"npc_dota_hero_enigma", "mana":400,"alive":true},
        "abilities":{"ability5":{"name":"enigma_black_hole", "level":1, "cooldown":cooldown,
            "can_cast":cooldown==0, "ultimate":true}}
    }))
    .expect("valid local player frame")
}

async fn form_party(a: &Node, b: &Node, alice: &str, bob: &str) -> Result<()> {
    a.command(PartyCommand::Invite(bob.into())).await?;
    b.wait_for("invite", |s| {
        s.incoming.iter().any(|p| p.endpoint_id == alice)
    })
    .await?;
    b.command(PartyCommand::Accept(alice.into())).await?;
    a.wait_for("accepted member", |s| {
        s.members.iter().any(|p| p.endpoint_id == bob)
    })
    .await?;
    Ok(())
}

#[tokio::test]
async fn saved_contacts_auto_connect_and_invisible_players_exchange_without_presence_leaks()
-> Result<()> {
    let lookup = MemoryLookup::new();
    let (alice, bob, carol, viewer) = (
        Installation::new()?,
        Installation::new()?,
        Installation::new()?,
        Installation::new()?,
    );
    let (mut a, mut b, mut c, d) = tokio::try_join!(
        alice.start(&lookup),
        bob.start(&lookup),
        carol.start(&lookup),
        viewer.start(&lookup)
    )?;
    let ids = [alice.id(), bob.id(), carol.id(), viewer.id()];
    for (index, node) in [&a, &b, &c, &d].into_iter().enumerate() {
        for (other, id) in ids.iter().enumerate() {
            if index != other {
                node.command(PartyCommand::AddContact(id.clone())).await?;
            }
        }
    }
    c.command(PartyCommand::SetInvisible(true)).await?;
    a.observe(observation("101", "radiant", 300., 1));
    b.observe(observation("102", "radiant", 300., 2));
    c.observe(observation("103", "radiant", 300., 3));
    tokio::try_join!(
        a.next_team(&ids[2], |f| f.is_some()),
        c.next_team(&ids[0], |f| f.is_some()),
        b.next_team(&ids[0], |f| f.is_some())
    )?;
    let public = d
        .wait_for("two visible players, invisible contact offline", |s| {
            s.contacts
                .iter()
                .filter(|p| p.online && p.game.is_some())
                .count()
                == 2
                && s.contacts
                    .iter()
                    .any(|p| p.endpoint_id == ids[2] && !p.online && p.game.is_none())
        })
        .await?;
    assert!(public.party_id.is_none());
    let playing = a
        .wait_for("automatic match members", |s| {
            s.match_members.len() == 1 && s.match_members[0].endpoint_id == ids[1]
        })
        .await?;
    assert!(playing.members.is_empty(), "No manual group was created");
    b.command(PartyCommand::SetInvisible(true)).await?;
    d.wait_for("invisible has no game card", |s| {
        s.contacts
            .iter()
            .filter(|p| p.online && p.game.is_some())
            .count()
            == 1
    })
    .await?;
    b.observe(observation("102", "radiant", 305., 77));
    a.next_team(&ids[1], |f| f.is_some_and(|f| f.clock == 305.))
        .await?;
    a.observe(observation("101", "radiant", 306., 88));
    b.next_team(&ids[0], |f| f.is_some_and(|f| f.clock == 306.))
        .await?;
    let mut other = observation("102", "radiant", 307., 0);
    other.dota_match_id = "999999".into();
    b.observe(other);
    a.next_team(&ids[1], |f| f.is_none()).await?;
    c.stop().await?;
    let mut c = carol.start(&lookup).await?;
    assert!(c.state.borrow().invisible);
    c.observe(observation("103", "radiant", 310., 9));
    a.next_team(&ids[2], |f| f.is_some_and(|f| f.clock == 310.))
        .await?;
    c.next_team(&ids[0], |f| f.is_some()).await?;
    // Opposing contacts in the same match receive the compact statistics without
    // entering the ally cooldown feed or exposing either invisible contact to viewers.
    a.observe(observation("101", "radiant", 312., 0));
    c.observe(observation("103", "dire", 312., 0));
    tokio::try_join!(
        a.wait_for("opponent stats", |s| s
            .opponent_stats
            .iter()
            .any(|g| g.team == "dire" && g.clock == 312)),
        c.wait_for("reciprocal opponent stats", |s| s
            .opponent_stats
            .iter()
            .any(|g| g.team == "radiant" && g.clock == 312))
    )?;
    assert!(d.state.borrow().opponent_stats.is_empty());
    tokio::try_join!(a.stop(), b.stop(), c.stop(), d.stop())?;
    Ok(())
}

#[tokio::test]
async fn accepted_teammates_push_black_hole_changes_in_both_directions() -> Result<()> {
    let lookup = MemoryLookup::new();
    let (alice, bob) = (Installation::new()?, Installation::new()?);
    let (mut a, mut b) = tokio::try_join!(alice.start(&lookup), bob.start(&lookup))?;
    let (alice_id, bob_id) = (alice.id(), bob.id());
    a.observe(observation("1", "radiant", 300., 0));
    b.observe(observation("2", "dire", 300., 0));
    form_party(&a, &b, &alice_id, &bob_id).await?;
    // The presence exchange proves both actors have already processed a request.
    b.command(PartyCommand::Ping(alice_id.clone())).await?;
    b.wait_for("online member", |s| {
        s.members
            .iter()
            .any(|p| p.probe.as_ref().is_some_and(|p| p.completed_at.is_some()))
    })
    .await?;
    assert!(a.remote.try_recv().is_err() && b.remote.try_recv().is_err());
    b.observe(observation("2", "radiant", 301., 0));
    tokio::try_join!(
        a.next_team(&bob_id, |f| f.is_some()),
        b.next_team(&alice_id, |f| f.is_some())
    )?;

    // No party command, presence tick or local GSI packet on the observing node.
    let start = Instant::now();
    a.observe(observation("1", "radiant", 303., 160));
    let changed = timeout(
        Duration::from_secs(1),
        b.next_team(&alice_id, |f| f.is_some_and(|f| f.clock == 303.)),
    )
    .await??;
    assert_eq!(
        changed.state.unwrap().state["abilities"]["ability5"]["cooldown"],
        160
    );
    eprintln!(
        "loopback GSI projection to peer delivery: {:?}",
        start.elapsed()
    );

    b.command(PartyCommand::Leave).await?;
    // Legacy party departure no longer disables telemetry between saved contacts.
    b.observe(observation("2", "radiant", 304., 25));
    a.next_team(&bob_id, |f| f.is_some_and(|f| f.clock == 304.))
        .await?;
    b.command(PartyCommand::ForgetContact(alice_id.clone()))
        .await?;
    b.next_team(&alice_id, |f| f.is_none()).await?;
    a.next_team(&bob_id, |f| f.is_none()).await?;
    b.wait_for("local removal", |s| !s.contacts.iter().any(|p| p.endpoint_id == alice_id)).await?;
    assert!(a.state.borrow().contacts.iter().any(|p| p.endpoint_id == bob_id));
    tokio::try_join!(a.stop(), b.stop())?;
    Ok(())
}

#[tokio::test]
async fn contacts_exchange_draft_assignments_and_clears_before_locking_a_hero() -> Result<()> {
    let lookup = MemoryLookup::new();
    let (alice, bob) = (Installation::new()?, Installation::new()?);
    let (a, mut b) = tokio::try_join!(alice.start(&lookup), bob.start(&lookup))?;
    a.command(PartyCommand::AddContact(bob.id())).await?;
    b.command(PartyCommand::AddContact(alice.id())).await?;
    let player = |account| serde_json::json!({"map":{"matchid":"123456",
        "game_state":"DOTA_GAMERULES_STATE_HERO_SELECTION"},"player":{"steamid":account,"team_name":"radiant"}});
    let mut raw = player("1");
    b.observe(TeamFrame::from_gsi(&player("2")).unwrap());
    crate::draft::assign(&mut raw, 5, Some("lion"))?;
    a.observe(TeamFrame::from_gsi(&raw).unwrap());
    b.next_team(&alice.id(), |f| f.is_some_and(|f| f.state[crate::draft::EDITS]["5"][2] == "lion")).await?;
    crate::draft::assign(&mut raw, 5, None)?;
    a.observe(TeamFrame::from_gsi(&raw).unwrap());
    b.next_team(&alice.id(), |f| f.is_some_and(|f| f.state[crate::draft::EDITS]["5"][2] == "")).await?;
    // The local player locks their hero in Dota without touching our picker.
    // A peer still choosing sees that pick at the correct scoreboard position.
    raw["hero"] = serde_json::json!({"id":2});
    raw["player"]["team_slot"] = serde_json::json!(3);
    crate::draft::observe(&mut raw);
    assert_eq!(raw["dk2b_draft"]["3"]["hero"], "axe");
    a.observe(TeamFrame::from_gsi(&raw).unwrap());
    let picked = b.next_team(&alice.id(), |f| f.is_some_and(|f| f.state["hero"]["name"] == "npc_dota_hero_axe")).await?;
    let mut other = player("2");
    crate::draft::observe_peers(&mut other, &[crate::team_state::TeamMember {
        endpoint_id: picked.peer, nickname: picked.nickname, stale: false,
        proximity_trend: None, frame: picked.state.unwrap(),
    }]);
    assert_eq!(other["dk2b_draft"]["3"], raw["dk2b_draft"]["3"]);
    tokio::try_join!(a.stop(), b.stop())?;
    Ok(())
}

#[tokio::test]
async fn restarted_peer_receives_latest_state_without_replaying_obsolete_cooldowns() -> Result<()> {
    let lookup = MemoryLookup::new();
    let (alice, bob) = (Installation::new()?, Installation::new()?);
    let (mut a, mut b) = tokio::try_join!(alice.start(&lookup), bob.start(&lookup))?;
    let (alice_id, bob_id) = (alice.id(), bob.id());
    a.observe(observation("1", "radiant", 501., 0));
    b.observe(observation("2", "radiant", 501., 0));
    form_party(&a, &b, &alice_id, &bob_id).await?;
    tokio::try_join!(
        a.next_team(&bob_id, |f| f.is_some()),
        b.next_team(&alice_id, |f| f.is_some())
    )?;
    b.stop().await?;
    a.next_team(&bob_id, |f| f.is_none()).await?;
    a.observe(observation("1", "radiant", 503., 160));
    a.observe(observation("1", "radiant", 510., 153));
    let mut b = bob.start(&lookup).await?;
    b.observe(observation("2", "radiant", 510., 0));
    let event = b.next_team(&alice_id, |f| f.is_some()).await?;
    assert_eq!(event.state, Some(observation("1", "radiant", 510., 153)));
    a.next_team(&bob_id, |f| f.is_some_and(|f| f.clock == 510.))
        .await?;
    a.observe(observation("1", "radiant", 513., 150));
    b.next_team(&alice_id, |f| f.is_some_and(|f| f.clock == 513.))
        .await?;
    tokio::try_join!(a.stop(), b.stop())?;
    Ok(())
}

#[tokio::test]
async fn queued_invitation_survives_restart_before_peer_comes_online() -> Result<()> {
    let lookup = MemoryLookup::new();
    let alice = Installation::new()?;
    let bob = Installation::new()?;
    let (alice_id, bob_id) = (alice.id(), bob.id());
    let a = alice.start(&lookup).await?;
    a.command(PartyCommand::SetNickname("Alice".into())).await?;
    a.command(PartyCommand::Invite(bob_id.clone())).await?;
    let pending = a
        .wait_for("durable outgoing invite", |s| s.outgoing.len() == 1)
        .await?;
    let original_party = pending.party_id.context("inviting must create a party")?;
    assert!(pending.members.is_empty());
    a.stop().await?;

    let (b, a) = tokio::try_join!(bob.start(&lookup), alice.start(&lookup))?;
    b.wait_for("invite from the restarted endpoint", |s| {
        s.incoming.len() == 1
            && s.incoming[0].endpoint_id == alice_id
            && s.incoming[0].nickname == "Alice"
    })
    .await?;
    b.command(PartyCommand::Accept(alice_id.clone())).await?;
    a.wait_for("both members in the original party", |s| {
        s.party_id.as_ref() == Some(&original_party)
            && s.outgoing.is_empty()
            && s.members.len() == 1
            && s.members[0].endpoint_id == bob_id
    })
    .await?;
    b.command(PartyCommand::Ping(alice_id.clone())).await?;
    let verified = b
        .wait_for("reply from restarted Alice", |s| {
            s.members.iter().any(|p| {
                p.endpoint_id == alice_id
                    && p.probe.as_ref().is_some_and(|r| r.completed_at.is_some())
            })
        })
        .await?;
    assert_eq!(verified.party_id, Some(original_party));
    let response = verified.members[0].probe.as_ref().unwrap();
    assert_eq!(response.error, None);
    assert_eq!(response.version.as_deref(), Some(VERSION));
    assert!(response.rtt_ms.is_some());
    tokio::try_join!(a.stop(), b.stop())?;
    Ok(())
}

#[tokio::test]
async fn remaining_peers_can_ping_after_party_creator_leaves_and_stops() -> Result<()> {
    let lookup = MemoryLookup::new();
    let owner = Installation::new()?;
    let left = Installation::new()?;
    let right = Installation::new()?;
    let owner_id = owner.id();
    let (host, b, c) = tokio::try_join!(
        owner.start(&lookup),
        left.start(&lookup),
        right.start(&lookup)
    )?;

    for (peer, id) in [(&b, left.id()), (&c, right.id())] {
        host.command(PartyCommand::Invite(id.clone())).await?;
        peer.wait_for("invitation", |s| {
            s.incoming.iter().any(|p| p.endpoint_id == owner_id)
        })
        .await?;
        peer.command(PartyCommand::Accept(owner_id.clone())).await?;
        host.wait_for("accepted member", |s| {
            s.members.iter().any(|p| p.endpoint_id == id)
        })
        .await?;
    }
    let full = b
        .wait_for("three-person party", |s| s.members.len() == 2)
        .await?;
    c.wait_for("three-person party", |s| s.members.len() == 2)
        .await?;
    let party = full.party_id.context("missing party ID")?;
    host.command(PartyCommand::Leave).await?;
    let left_id = left.id();
    let right_id = right.id();
    b.wait_for("remaining right member", |s| {
        s.party_id.as_ref() == Some(&party)
            && s.members.len() == 1
            && s.members[0].endpoint_id == right_id
    })
    .await?;
    c.wait_for("remaining left member", |s| {
        s.party_id.as_ref() == Some(&party)
            && s.members.len() == 1
            && s.members[0].endpoint_id == left_id
    })
    .await?;
    host.stop().await?;

    b.command(PartyCommand::Ping(right_id)).await?;
    let snapshot = b
        .wait_for("direct reply after creator went offline", |s| {
            s.members
                .iter()
                .any(|p| p.probe.as_ref().is_some_and(|r| r.completed_at.is_some()))
        })
        .await?;
    let reply = snapshot.members[0].probe.as_ref().unwrap();
    assert_eq!(reply.error, None);
    assert_eq!(reply.version.as_deref(), Some(VERSION));
    tokio::try_join!(b.stop(), c.stop())?;
    Ok(())
}
