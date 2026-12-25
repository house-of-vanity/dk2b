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

#[test]
fn pairing_persists_only_resolved_endpoint_ids() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("trusted.json");
    let own = SecretKey::generate().public().to_string();
    let peer = SecretKey::generate().public().to_string();
    let mut status = Status {
        id: own.clone(),
        ..Default::default()
    };
    assert!(
        save_peers(
            dir.path(),
            &file,
            &mut status,
            ["ABCD-1234".into()].into_iter().collect()
        )
        .is_err()
    );
    assert!(save_peers(dir.path(), &file, &mut status, [own].into_iter().collect()).is_err());
    assert!(!file.exists());
    assert!(save_peers(
        dir.path(),
        &file,
        &mut status,
        [peer.clone()].into_iter().collect()
    )?);
    let saved: BTreeSet<String> = serde_json::from_slice(&fs::read(file)?)?;
    assert_eq!(saved, BTreeSet::from([peer]));
    Ok(())
}

#[tokio::test]
async fn ravenswatch_adapter_replicates_live_rows_and_final_zstd_without_duplicates() -> Result<()>
{
    use std::io::Write;
    let dir = tempfile::tempdir()?;
    let mut lib = (crate::games::ravenswatch().library.unwrap())()?;
    lib.originals = dir.path().join("originals");
    lib.cache = dir.path().join("paired");
    fs::create_dir_all(&lib.originals)?;
    let name = "run-20261223-013000-123456.jsonl";
    let path = lib.originals.join(name);
    let row = |i| {
        serde_json::to_vec(&serde_json::json!({"version":1,"elapsed_ms":i,"snapshot":{"status":"fresh","data":{"sample":i}}})).unwrap()
    };
    let mut all = row(1);
    all.push(b'\n');
    fs::write(&path, &all)?;
    let routes = MemoryLookup::new();
    let (a, mut incoming) =
        buddy_net::loopback::open(SecretKey::generate(), routes.clone()).await?;
    let (b, _) = buddy_net::loopback::open(SecretKey::generate(), routes).await?;
    let origin = a.local_id();
    let peer = b.local_id();
    let source = lib.clone();
    let server = tokio::spawn(async move {
        let allowed = BTreeSet::from([peer]);
        while let Some(req) = incoming.recv().await {
            if let Ok(data) = archives::reply_authorized(&source, &req.peer, &allowed, &req.bytes) {
                let _ = req.reply.send(data);
            }
        }
    });
    assert_eq!(archives::pull_live(&b, &origin, &lib).await?, 1);
    let cache = lib.cache.join(&origin).join("recordings");
    assert_eq!(fs::read(cache.join(name))?, all);
    let mut tail = row(2);
    tail.push(b'\n');
    all.extend(&tail);
    fs::OpenOptions::new()
        .append(true)
        .open(&path)?
        .write_all(&tail)?;
    assert_eq!(archives::pull_live(&b, &origin, &lib).await?, 1);
    assert_eq!(fs::read(cache.join(name))?, all);
    let archive = format!("{name}.zst");
    let compressed = zstd::encode_all(all.as_slice(), 1)?;
    fs::write(lib.originals.join(&archive), &compressed)?;
    fs::remove_file(path)?;
    assert_eq!(archives::pull_live(&b, &origin, &lib).await?, 1);
    assert!(!cache.join(name).exists());
    assert_eq!(fs::read(cache.join(archive))?, compressed);
    assert_eq!(fs::read_dir(&cache)?.count(), 1);
    server.abort();
    tokio::join!(a.close(), b.close());
    Ok(())
}

#[tokio::test]
async fn authenticated_device_names_are_updated_and_persisted_without_changing_ids() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("device-name.json");
    write_json(&file, &"My Windows".to_string())?;
    assert_eq!(load_device_name(dir.path()), "My Windows");
    let routes = MemoryLookup::new();
    let (a, mut rx) = buddy_net::loopback::open(SecretKey::generate(), routes.clone()).await?;
    let (b, _) = buddy_net::loopback::open(SecretKey::generate(), routes).await?;
    let a_id = a.local_id();
    let b_id = b.local_id();
    let cache = dir.path().join("names.json");
    let state = std::sync::Arc::new(std::sync::Mutex::new(Status {
        name: "My Windows".into(),
        id: a_id.clone(),
        peers: BTreeSet::from([b_id.clone()]),
        ..Default::default()
    }));
    let state_w = state.clone();
    let cache_w = cache.clone();
    let server = tokio::spawn(async move {
        while let Some(req) = rx.recv().await {
            let mut s = state_w.lock().unwrap();
            if !s.peers.contains(&req.peer) {
                continue;
            }
            if let Some(Ok(name)) = device_identity::decode(&req.bytes) {
                remember_name(&mut s, &cache_w, &req.peer, name);
                let _ = req.reply.send(device_identity::encode(&s.name).unwrap());
            }
        }
    });
    assert_eq!(
        device_identity::exchange(&b, &a_id, "My MacBook").await?,
        "My Windows"
    );
    assert_eq!(
        state
            .lock()
            .unwrap()
            .peer_names
            .get(&b_id)
            .map(String::as_str),
        Some("My MacBook")
    );
    state.lock().unwrap().name = "Gaming PC".into();
    assert_eq!(
        device_identity::exchange(&b, &a_id, "MacBook Pro").await?,
        "Gaming PC"
    );
    let cached: BTreeMap<String, String> = serde_json::from_slice(&fs::read(&cache)?)?;
    assert_eq!(cached.get(&b_id).map(String::as_str), Some("MacBook Pro"));
    assert_eq!(state.lock().unwrap().id, a_id);
    remember_name(
        &mut state.lock().unwrap(),
        &cache,
        &"c".repeat(64),
        "Unpaired".into(),
    );
    assert_eq!(state.lock().unwrap().peer_names.len(), 1);
    server.abort();
    tokio::join!(a.close(), b.close());
    Ok(())
}
