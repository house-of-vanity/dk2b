use anyhow::{Context, Result};
use dk2b_report_wire::{ALPN, MAX_COMPRESSED, Receipt, ReceiptQuery, STATUS_ALPN};
use iroh::{
    Endpoint, SecretKey,
    endpoint::{Connection, presets},
};
use iroh_mdns_address_lookup::MdnsAddressLookup;
use sqlx::PgPool;
use std::{
    io::{self, Write},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{sync::Semaphore, time::timeout};

fn key(path: &Path, create: bool) -> Result<SecretKey> {
    let read = || -> Result<SecretKey> {
        let bytes = std::fs::read(path)?;
        let raw: [u8; 32] = bytes
            .as_slice()
            .try_into()
            .context("Expected a 32-byte iroh secret key file")?;
        Ok(SecretKey::from_bytes(&raw))
    };
    match read() {
        Err(e)
            if create
                && e.downcast_ref::<io::Error>()
                    .is_some_and(|e| e.kind() == io::ErrorKind::NotFound) =>
        {
            let mut file =
                tempfile::NamedTempFile::new_in(path.parent().context("Key directory missing")?)?;
            let key = SecretKey::generate();
            file.write_all(&key.to_bytes())?;
            file.as_file().sync_all()?;
            match file.persist_noclobber(path) {
                Ok(_) => Ok(key),
                Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => read(),
                Err(e) => Err(e.error.into()),
            }
        }
        result => result,
    }
}

pub async fn bind(data: &Path) -> Result<Endpoint> {
    let identity = match std::env::var_os("DK2B_REPORT_KEY_FILE") {
        Some(path) => key(Path::new(&path), false)?,
        None => key(&data.join("report-identity.key"), true)?,
    };
    let endpoint = Endpoint::builder(presets::N0)
        .secret_key(identity)
        .alpns(vec![ALPN.to_vec(), STATUS_ALPN.to_vec()])
        .bind()
        .await?;
    match MdnsAddressLookup::builder()
        .service_name("dk2b-party")
        .build(endpoint.id())
    {
        Ok(mdns) => endpoint.address_lookup()?.add(mdns),
        Err(e) => eprintln!("Report LAN discovery unavailable: {e}"),
    }
    Ok(endpoint)
}

pub async fn serve(endpoint: Endpoint, pool: PgPool) {
    // Handshakes and receipt lookups must not consume the two full-import slots.
    let connections = Arc::new(Semaphore::new(64));
    let imports = Arc::new(Semaphore::new(2));
    while let Some(incoming) = endpoint.accept().await {
        let remote = format!("{:?}", incoming.remote_addr());
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            incoming.refuse();
            eprintln!("Report connection refused remote={remote}: connection capacity reached");
            continue;
        };
        let db = pool.clone();
        let imports = imports.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let conn = match timeout(Duration::from_secs(20), incoming).await {
                Ok(Ok(conn)) => conn,
                Ok(Err(error)) => {
                    // UDP noise / rejected QUIC initials have no authenticated sender
                    // and are not failed report uploads.
                    eprintln!("Report handshake rejected remote={remote}: {error}");
                    return;
                }
                Err(_) => {
                    eprintln!("Report handshake timed out remote={remote}");
                    return;
                }
            };
            let sender = conn.remote_id();
            if conn.alpn() == STATUS_ALPN {
                match timeout(Duration::from_secs(10), receive_status(conn, db)).await {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => {
                        eprintln!("Report receipt lookup failed sender={sender}: {error:#}")
                    }
                    Err(_) => eprintln!("Report receipt lookup timed out sender={sender}"),
                }
                return;
            }
            let Ok(_import) = imports.try_acquire_owned() else {
                conn.close(1u8.into(), b"Report receiver busy; retry later");
                eprintln!("Report import refused sender={sender}: receiver busy");
                return;
            };
            eprintln!("Report connection accepted sender={sender} remote={remote}");
            match timeout(Duration::from_secs(310), receive_one(conn, db)).await {
                Err(_) => eprintln!("Report import timed out sender={sender}"),
                Ok(Err(error)) => eprintln!("Report upload failed sender={sender}: {error:#}"),
                Ok(Ok(())) => {}
            }
        });
    }
}

async fn receive_status(conn: Connection, db: PgPool) -> Result<()> {
    let sender = conn.remote_id().to_string();
    let (mut send, mut recv) = conn.accept_bi().await?;
    let query: ReceiptQuery = serde_json::from_slice(&recv.read_to_end(1024).await?)?;
    anyhow::ensure!(
        uuid::Uuid::parse_str(&query.id).is_ok()
            && query.digest.len() == 64
            && query.digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid report receipt query"
    );
    let committed = crate::db::has_receipt(&db, &sender, &query.id, &query.digest).await?;
    let receipt = committed.then(|| Receipt {
        id: query.id.clone(),
        digest: query.digest,
        error: None,
    });
    send.write_all(&serde_json::to_vec(&receipt)?).await?;
    send.finish()?;
    if committed {
        eprintln!(
            "Report committed receipt recovered sender={sender} id={}",
            query.id
        );
    }
    let _ = timeout(Duration::from_secs(2), send.stopped()).await;
    Ok(())
}

async fn receive_one(conn: Connection, db: PgPool) -> Result<()> {
    let sender = conn.remote_id().to_string();
    let started = Instant::now();
    let (mut reply, mut input) = conn.accept_bi().await?;
    let bytes = input.read_to_end(MAX_COMPRESSED).await?;
    let size = bytes.len();
    eprintln!(
        "Report payload received sender={sender} compressed_bytes={size} elapsed_ms={}",
        started.elapsed().as_millis()
    );
    let result = async {
        let (report, digest) = tokio::task::spawn_blocking(move || -> Result<_> {
            let digest = blake3::hash(&bytes).to_hex().to_string();
            Ok((dk2b_report_wire::decode(&bytes)?, digest))
        })
        .await??;
        eprintln!(
            "Report decoded sender={sender} nickname={:?} id={} match={:?} hero={:?} agent={:?} packets={} plans={} teammates={} chat_turns={} comment_bytes={} digest={digest} elapsed_ms={}",
            report.nickname, report.id, report.summary.dota_match_id, report.summary.hero, report.agent_version,
            report.packets.len(), report.plans.len(), report.teammates.len(),
            report.chat.as_ref().map_or(0, Vec::len), report.comment.len(), started.elapsed().as_millis()
        );
        let id = crate::db::import(&db, &sender, &digest, report)
            .await
            .context("Could not store report")?;
        eprintln!("Report stored sender={sender} id={id} compressed_bytes={size} elapsed_ms={}", started.elapsed().as_millis());
        Ok::<_, anyhow::Error>(Receipt {
            id,
            digest,
            error: None,
        })
    }
    .await;
    let result = result.unwrap_or_else(|e| {
        eprintln!(
            "Rejected report sender={sender} compressed_bytes={size} elapsed_ms={}: {e:#}",
            started.elapsed().as_millis()
        );
        Receipt {
            id: String::new(),
            digest: String::new(),
            error: Some(e.to_string().chars().take(240).collect()),
        }
    });
    let receipt = async {
        reply.write_all(&serde_json::to_vec(&result)?).await?;
        reply.finish()?;
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if let Err(error) = receipt {
        if result.error.is_none() {
            eprintln!(
                "Report committed but receipt stream unavailable sender={sender} id={}: {error:#}; sender can recover via receipt lookup",
                result.id
            );
            return Ok(());
        }
        return Err(error);
    }
    eprintln!(
        "Report receipt sent sender={sender} id={} accepted={} elapsed_ms={}",
        result.id,
        result.error.is_none(),
        started.elapsed().as_millis()
    );
    let _ = timeout(Duration::from_secs(10), reply.stopped()).await;
    Ok(())
}
