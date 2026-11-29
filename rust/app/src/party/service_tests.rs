use super::*;
use crate::party_transport::loopback;
use iroh::{SecretKey, address_lookup::memory::MemoryLookup};

async fn actor(dir: &Path, routes: MemoryLookup) -> Result<Actor> {
    let (transport, _requests) = loopback::open(SecretKey::from_bytes(&[1; 32]), routes).await?;
    Actor::open(
        dir,
        transport,
        watch::channel(PartySnapshot::default()).0,
        telemetry::TeamSync::new(watch::channel(Default::default()).1, mpsc::channel(8).0),
    )
}

fn incoming(peer: &str, call: &Call) -> Result<(IncomingRequest, oneshot::Receiver<Vec<u8>>)> {
    let (reply, result) = oneshot::channel();
    Ok((
        IncomingRequest {
            peer: peer.into(),
            bytes: serde_json::to_vec(call)?,
            reply,
        },
        result,
    ))
}

#[tokio::test]
async fn uncommitted_invitation_is_not_acknowledged_and_can_be_delivered_again() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut receiver = actor(dir.path(), MemoryLookup::new()).await?;
    let mut sender = Book::new(
        SecretKey::from_bytes(&[2; 32]).public().to_string(),
        "Друг".into(),
    );
    sender.command(PartyCommand::Invite(receiver.book.id.clone()), now_ms())?;
    let invite = Call::Sync(sender.frame(&receiver.book.id, now_ms()));

    receiver.db.execute_batch("PRAGMA query_only=ON")?;
    let (request, reply) = incoming(&sender.id, &invite)?;
    assert!(receiver.inbound(request).is_err());
    assert!(
        reply.await.is_err(),
        "the peer must retry after a failed commit"
    );
    assert!(receiver.view.borrow().incoming.is_empty());

    receiver.db.execute_batch("PRAGMA query_only=OFF")?;
    for _ in 0..2 {
        let (request, reply) = incoming(&sender.id, &invite)?;
        receiver.inbound(request)?;
        let Answer::Sync(ack) = serde_json::from_slice(&reply.await?)? else {
            panic!("expected sync acknowledgement");
        };
        assert!(sender.receive(&receiver.book.id, ack, now_ms())?);
        assert!(!sender.queued(&receiver.book.id));
        assert_eq!(receiver.view.borrow().incoming.len(), 1);
    }
    // Read through another SQLite connection, as a restarted party service would.
    let db = Connection::open(dir.path().join("party.sqlite3"))?;
    let saved: Vec<u8> =
        db.query_row("SELECT body FROM party_state WHERE id=1", [], |r| r.get(0))?;
    let reopened: Book = serde_json::from_slice(&saved)?;
    assert_eq!(reopened, receiver.book);
    receiver.transport.close().await;
    Ok(())
}

#[tokio::test]
async fn ping_ignores_reordered_and_mismatched_replies_from_the_same_peer() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let routes = MemoryLookup::new();
    let mut client = actor(dir.path(), routes.clone()).await?;
    let (peer, mut requests) = loopback::open(SecretKey::from_bytes(&[2; 32]), routes).await?;
    let peer_id = peer.local_id();
    client.change(|s| s.command(PartyCommand::AddContact(peer_id.clone()), now_ms()))?;

    tokio::time::timeout(Duration::from_secs(8), async {
        client.ping(&peer_id)?;
        let first_time = client.probes[&peer_id].requested_at;
        let first = requests.recv().await.context("peer endpoint closed")?;
        let Call::Ping { nonce: first_nonce } = serde_json::from_slice(&first.bytes)? else {
            panic!("expected ping");
        };
        let answer = Answer::Pong {
            nonce: "outdated".into(),
            version: VERSION.into(),
        };
        first.reply.send(serde_json::to_vec(&answer)?).unwrap();
        let done = client.calls.join_next().await.unwrap()?;
        client.completed(done);
        let first_probe = &client.probes[&peer_id];
        assert!(first_probe.error.is_some() && first_probe.completed_at.is_some());
        assert!(first_probe.version.is_none() && first_probe.rtt_ms.is_none());
        assert!(!client.view.borrow().contacts[0].online);

        client.ping(&peer_id)?;
        let second_time = client.probes[&peer_id].requested_at;
        assert!(second_time > first_time);
        client.completed(Exchange {
            peer: peer_id.clone(),
            ping: Some((first_nonce.clone(), first_time, Instant::now())),
            result: Ok(Answer::Pong {
                nonce: first_nonce,
                version: VERSION.into(),
            }),
        });
        assert!(client.probes[&peer_id].completed_at.is_none());
        assert!(!client.view.borrow().contacts[0].online);

        let second = requests.recv().await.context("peer endpoint closed")?;
        let Call::Ping { nonce } = serde_json::from_slice(&second.bytes)? else {
            panic!("expected second ping");
        };
        second
            .reply
            .send(serde_json::to_vec(&Answer::Pong {
                nonce,
                version: VERSION.into(),
            })?)
            .unwrap();
        let done = client.calls.join_next().await.unwrap()?;
        client.completed(done);
        let view = client.view.borrow();
        let probe = view.contacts[0].probe.as_ref().unwrap();
        assert!(view.contacts[0].online && probe.rtt_ms.is_some() && probe.error.is_none());
        assert_eq!(probe.version.as_deref(), Some(VERSION));
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("local ping did not complete")??;
    tokio::join!(client.transport.close(), peer.close());
    Ok(())
}
