use anyhow::{Context, Result};
use dk2b_report_wire::{ALPN, MAX_COMPRESSED, Receipt};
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
    time::Duration,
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
        .alpns(vec![ALPN.to_vec()])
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
    // Reserve memory for two full imports, even when slow senders occupy connections.
    let permits = Arc::new(Semaphore::new(2));
    while let Some(incoming) = endpoint.accept().await {
        let Ok(permit) = permits.clone().try_acquire_owned() else {
            incoming.refuse();
            continue;
        };
        let db = pool.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let result = timeout(Duration::from_secs(310), async {
                let conn = timeout(Duration::from_secs(20), incoming).await??;
                receive_one(conn, db).await
            })
            .await;
            match result {
                Err(_) => eprintln!("Report upload timed out"),
                Ok(Err(e)) => eprintln!("Report upload failed: {e:#}"),
                Ok(Ok(())) => {}
            }
        });
    }
}

async fn receive_one(conn: Connection, db: PgPool) -> Result<()> {
    let sender = conn.remote_id().to_string();
    let (mut reply, mut input) = conn.accept_bi().await?;
    let bytes = input.read_to_end(MAX_COMPRESSED).await?;
    let result = async {
        let (report, digest) = tokio::task::spawn_blocking(move || -> Result<_> {
            let digest = blake3::hash(&bytes).to_hex().to_string();
            Ok((dk2b_report_wire::decode(&bytes)?, digest))
        })
        .await??;
        let id = crate::db::import(&db, &sender, &digest, report)
            .await
            .context("Could not store report")?;
        Ok::<_, anyhow::Error>(Receipt {
            id,
            digest,
            error: None,
        })
    }
    .await;
    let result = result.unwrap_or_else(|e| {
        eprintln!("Rejected report: {e:#}");
        Receipt {
            id: String::new(),
            digest: String::new(),
            error: Some(e.to_string().chars().take(240).collect()),
        }
    });
    reply.write_all(&serde_json::to_vec(&result)?).await?;
    reply.finish()?;
    let _ = timeout(Duration::from_secs(10), reply.stopped()).await;
    Ok(())
}
