use super::*;
use iroh::{EndpointAddr, address_lookup::memory::MemoryLookup};

#[test]
fn identity_survives_reopen_and_changes_only_on_rotation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let first = identity(dir.path())?.public();
    assert_eq!(identity(dir.path())?.public(), first);
    rotate_identity(dir.path())?;
    assert_ne!(identity(dir.path())?.public(), first);
    fs::write(dir.path().join(KEY_FILE), b"broken")?;
    assert!(identity(dir.path()).is_err());
    assert_eq!(fs::read(dir.path().join(KEY_FILE))?, b"broken");
    Ok(())
}

async fn assert_roundtrip(a: Endpoint, b: Endpoint) -> Result<()> {
    let (a, mut incoming_a) = Transport::serve(a);
    let (b, mut incoming_b) = Transport::serve(b);
    let (a_id, b_id) = (a.local_id(), b.local_id());
    // A freshly generated ID may still be publishing its first signed
    // address. Exercise eventual delivery as the daemon would on redial.
    let peer = b.endpoint.id();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(75);
    loop {
        let opened = timeout(DIAL_TIMEOUT, async {
            tokio::try_join!(a.connection(peer), a.connection(peer))
        })
        .await
        .context("Test dial timed out")?;
        match opened {
            Ok((first, second)) => {
                assert_eq!(first.stable_id(), second.stable_id());
                break;
            }
            Err(e) if tokio::time::Instant::now() >= deadline => return Err(e),
            Err(_) => tokio::time::sleep(Duration::from_secs(2)).await,
        }
    }
    let (sent, ()) = tokio::try_join!(a.request(&b_id, b"ping".to_vec()), async {
        let msg = incoming_b.recv().await.context("B stopped")?;
        assert_eq!((msg.peer, msg.bytes), (a_id.clone(), b"ping".to_vec()));
        msg.reply.send(b"pong".to_vec()).unwrap();
        Ok(())
    })?;
    assert_eq!(sent, b"pong");
    let (sent, ()) = tokio::try_join!(b.request(&a_id, b"version".to_vec()), async {
        let msg = incoming_a.recv().await.context("A stopped")?;
        assert_eq!((msg.peer, msg.bytes), (b_id.clone(), b"version".to_vec()));
        msg.reply.send(b"1".to_vec()).unwrap();
        Ok(())
    })?;
    assert_eq!(sent, b"1");
    assert!(a.request(&b_id, vec![0; MAX_BYTES + 1]).await.is_err());
    tokio::join!(a.close(), b.close());
    Ok(())
}

#[tokio::test]
async fn authenticated_duplex_requests_over_loopback() -> Result<()> {
    let (a, b) = tokio::try_join!(
        loopback::bind(SecretKey::generate()),
        loopback::bind(SecretKey::generate())
    )?;
    // No route for A is injected into B. Reverse RPC must reuse the connection.
    let route = EndpointAddr::new(b.id()).with_ip_addr(b.bound_sockets()[0]);
    a.address_lookup()?
        .add(MemoryLookup::from_endpoint_info([route]));
    assert_roundtrip(a, b).await
}

#[tokio::test]
async fn unsupported_party_protocol_is_rejected_before_dispatch() -> Result<()> {
    let routes = MemoryLookup::new();
    let ((client, _incoming_client), (server, mut incoming)) = tokio::try_join!(
        loopback::open(SecretKey::generate(), routes.clone()),
        loopback::open(SecretKey::generate(), routes),
    )?;
    let handshake = timeout(
        Duration::from_secs(5),
        client
            .endpoint
            .connect(server.endpoint.id(), b"dk2b/party/unsupported"),
    )
    .await
    .context("ALPN negotiation stalled")?;
    assert!(handshake.is_err());
    assert!(matches!(
        incoming.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    ));
    assert_payload_echo(&client, &server, &mut incoming, b"version".to_vec()).await?;
    tokio::join!(client.close(), server.close());
    Ok(())
}

async fn assert_payload_echo(
    client: &Transport,
    server: &Transport,
    incoming: &mut mpsc::Receiver<IncomingRequest>,
    payload: Vec<u8>,
) -> Result<()> {
    let server_id = server.local_id();
    let (response, ()) = tokio::try_join!(client.request(&server_id, payload.clone()), async {
        let req = incoming
            .recv()
            .await
            .context("Server stopped before receiving request")?;
        assert_eq!(req.peer, client.local_id());
        assert_eq!(req.bytes, payload);
        req.reply
            .send(req.bytes)
            .expect("Request sender still connected");
        Ok(())
    })?;
    assert_eq!(response, payload);
    Ok(())
}

#[tokio::test]
async fn receiver_enforces_message_limit_and_accepts_same_peer_after_redial() -> Result<()> {
    let routes = MemoryLookup::new();
    let ((client, _incoming_client), (server, mut incoming)) = tokio::try_join!(
        loopback::open(SecretKey::generate(), routes.clone()),
        loopback::open(SecretKey::generate(), routes),
    )?;
    let server_id = server.endpoint.id();

    // A wire-level request exercises the receiver's limit independently of
    // the sending app's own size check.
    let conn = client.endpoint.connect(server_id, ALPN).await?;
    let (mut tx, mut rx) = conn.open_bi().await?;
    tx.write_all(&vec![0; MAX_BYTES + 1]).await?;
    tx.finish()?;
    let rejected = timeout(Duration::from_secs(5), rx.read_to_end(MAX_BYTES))
        .await
        .context("Oversized request was left waiting for an application reply")?;
    assert!(rejected.is_err());
    assert!(matches!(
        incoming.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    ));

    // Reuse the same identity with a new connection, including the legal
    // upper boundary in both directions.
    assert_payload_echo(&client, &server, &mut incoming, vec![11; MAX_BYTES]).await?;
    tokio::join!(client.close(), server.close());
    Ok(())
}

#[tokio::test]
async fn waiting_for_one_peer_reply_does_not_block_another_peer() -> Result<()> {
    let routes = MemoryLookup::new();
    let ((server, mut incoming), (a, _incoming_a), (b, _incoming_b)) = tokio::try_join!(
        loopback::open(SecretKey::generate(), routes.clone()),
        loopback::open(SecretKey::generate(), routes.clone()),
        loopback::open(SecretKey::generate(), routes),
    )?;
    let server_id = server.local_id();
    let a_id = a.local_id();
    let b_id = b.local_id();

    // Wait until A is inside the application before asking B to connect.
    // Keep its reply handle outstanding until B finishes, so completion
    // order is deterministic even on slow machines.
    let (a_reply, ()) = tokio::try_join!(a.request(&server_id, b"first".to_vec()), async {
        let first = incoming.recv().await.context("Missing first request")?;
        assert_eq!(first.peer, a_id);
        let (b_reply, ()) = tokio::try_join!(b.request(&server_id, b"second".to_vec()), async {
            let second = incoming.recv().await.context("Missing second request")?;
            assert_eq!(second.peer, b_id);
            second.reply.send(b"second reply".to_vec()).unwrap();
            Ok(())
        })?;
        assert_eq!(b_reply, b"second reply");
        first.reply.send(b"first reply".to_vec()).unwrap();
        Ok(())
    })?;
    assert_eq!(a_reply, b"first reply");
    tokio::join!(a.close(), b.close(), server.close());
    Ok(())
}

#[tokio::test]
#[ignore = "requires Internet access to a public iroh relay"]
async fn public_relay_carries_party_without_any_udp_path() -> Result<()> {
    async fn bind() -> Result<Endpoint> {
        let ep = Endpoint::builder(presets::N0)
            .clear_ip_transports()
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await?;
        timeout(Duration::from_secs(45), ep.online())
            .await
            .context("Public relay unavailable")?;
        ensure!(ep.bound_sockets().is_empty(), "Direct UDP still enabled");
        Ok(ep)
    }
    let (a, b) = tokio::try_join!(bind(), bind())?;
    assert_roundtrip(a, b).await
}
