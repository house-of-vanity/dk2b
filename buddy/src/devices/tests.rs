use super::*;
use iroh::{SecretKey, address_lookup::memory::MemoryLookup};

#[tokio::test]
async fn two_devices_exchange_only_completed_runs_and_skip_cached_copies() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut lib = (crate::games::ravenswatch().library.unwrap())()?;
    lib.originals = dir.path().join("local");
    lib.cache = dir.path().join("paired");
    fs::create_dir_all(&lib.originals)?;
    let name = "run-20261223-013000-123456.jsonl.zst";
    let mut raw = Vec::new();
    for i in 0..1800 {
        let row = serde_json::json!({"version":1,"elapsed_ms":i,"snapshot":{"status":"fresh","data":{"sample":blake3::hash(&i.to_string().into_bytes()).to_hex().to_string()}}});
        serde_json::to_writer(&mut raw, &row)?;
        raw.push(b'\n');
    }
    let bytes = zstd::encode_all(raw.as_slice(), 1)?;
    assert!(bytes.len() > 32768);
    fs::write(lib.originals.join(name), &bytes)?;
    fs::write(lib.originals.join("unfinished.jsonl"), b"unfinished")?;
    fs::write(lib.originals.join("Profile_1.ob"), b"private")?;
    let bad = br#"{"Read":{"name":"../Profile_1.ob","offset":0}}"#;
    assert!(archives::reply(&lib, bad).is_err());
    let routes = MemoryLookup::new();
    let (a, mut incoming) =
        buddy_net::loopback::open(SecretKey::generate(), routes.clone()).await?;
    let (b, _rx) = buddy_net::loopback::open(SecretKey::generate(), routes).await?;
    let (origin, peer) = (a.local_id(), b.local_id());
    let source = lib.clone();
    let server = tokio::spawn(async move {
        while let Some(request) = incoming.recv().await {
            assert_eq!(request.peer, peer);
            let result = archives::reply(&source, &request.bytes).unwrap();
            request.reply.send(result).unwrap();
        }
    });
    assert_eq!(archives::pull(&b, &origin, &lib).await?, 1);
    assert_eq!(archives::pull(&b, &origin, &lib).await?, 0);
    let received = lib.cache.join(&origin).join("recordings");
    assert_eq!(fs::read_dir(&received)?.count(), 1);
    assert_eq!(fs::read(received.join(name))?, bytes);
    let corrupt = "run-20261223-015000-123456.jsonl.zst";
    fs::write(lib.originals.join(corrupt), b"bad recording")?;
    assert!(archives::pull(&b, &origin, &lib).await.is_err());
    assert!(!received.join(corrupt).exists());
    server.abort();
    tokio::join!(a.close(), b.close());
    Ok(())
}

#[test]
fn device_count_excludes_self_and_expires_after_missed_syncs() {
    let mut devices = Devices::fixture();
    assert_eq!(devices.counts(), (0, 2));
    devices.status.reachable.insert("b".repeat(64));
    let now = std::time::Instant::now();
    devices.status.last_sync = Some(now);
    assert_eq!(devices.counts(), (1, 2));
    devices.status.last_sync = Some(now - Duration::from_secs(131));
    assert_eq!(devices.counts(), (0, 2));
}
