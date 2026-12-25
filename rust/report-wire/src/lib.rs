//! A single upload and its post-commit receipt occupy one authenticated QUIC stream.
use anyhow::{Context, Result, ensure};
use dk2b_report_types::Report;
use flate2::{Compression, bufread::GzDecoder, write::GzEncoder};
use iroh::{Endpoint, EndpointId};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufReader, Read},
    time::Duration,
};

pub const ALPN: &[u8] = b"dk2b/report/1";
/// Optional, authenticated lookup of a previously committed upload.
pub const STATUS_ALPN: &[u8] = b"dk2b/report-status/1";
pub const MAX_COMPRESSED: usize = 96 * 1024 * 1024;
const MAX_JSON: u64 = 768 * 1024 * 1024;

/// A frozen platform-configured delivery destination. The existing v1 upload
/// and receipt wire formats are unchanged; callers own the compatible payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportTarget(EndpointId);
impl ReportTarget {
    pub fn parse(value: &str) -> Result<Self> {
        Ok(Self(
            value
                .trim()
                .parse::<EndpointId>()
                .context("Set the report endpoint in Settings")?,
        ))
    }
    pub fn id(&self) -> String {
        self.0.to_string()
    }
    pub async fn upload_with_progress(
        &self,
        endpoint: &Endpoint,
        bytes: &[u8],
        report_id: &str,
        progress: impl FnMut(usize) + Send,
    ) -> Result<()> {
        upload_with_progress(endpoint, self.0, bytes, report_id, progress).await
    }
}
/// Cloneable handle supplied by the platform to all game plugins. A plugin
/// snapshots the destination when it prepares an explicitly requested upload.
#[derive(Clone, Default)]
pub struct ReportAccess(std::sync::Arc<std::sync::RwLock<Option<ReportTarget>>>);
impl ReportAccess {
    pub fn update(&self, value: &str) -> Result<()> {
        let target = if value.trim().is_empty() {
            None
        } else {
            Some(ReportTarget::parse(value)?)
        };
        let mut stored = self
            .0
            .write()
            .map_err(|_| anyhow::anyhow!("Report configuration unavailable"))?;
        if *stored != target {
            *stored = target;
        }
        Ok(())
    }
    pub fn target(&self) -> Option<ReportTarget> {
        self.0.read().ok().and_then(|value| value.clone())
    }
    pub fn enabled(&self) -> bool {
        self.target().is_some()
    }
}

pub fn encode(report: &Report) -> Result<Vec<u8>> {
    report.validate().map_err(anyhow::Error::msg)?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    serde_json::to_writer(&mut encoder, report)?;
    let bytes = encoder.finish()?;
    ensure!(
        bytes.len() <= MAX_COMPRESSED,
        "Compressed report exceeds 96 MiB"
    );
    Ok(bytes)
}

pub fn decode(bytes: &[u8]) -> Result<Report> {
    ensure!(
        bytes.len() <= MAX_COMPRESSED,
        "Compressed report exceeds 96 MiB"
    );
    let mut reader = BufReader::new(GzDecoder::new(bytes).take(MAX_JSON + 1));
    let decoded = serde_json::from_reader::<_, Report>(&mut reader);
    let bounded = reader.into_inner();
    ensure!(bounded.limit() > 0, "Expanded report exceeds 768 MiB");
    let report = decoded.context("Invalid report archive")?;
    ensure!(
        bounded.into_inner().into_inner().is_empty(),
        "Trailing compressed data"
    );
    report.validate().map_err(anyhow::Error::msg)?;
    Ok(report)
}

#[derive(Serialize, Deserialize)]
pub struct Receipt {
    pub id: String,
    pub digest: String,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct ReceiptQuery {
    pub id: String,
    pub digest: String,
}

pub async fn committed_receipt(
    endpoint: &Endpoint,
    server: EndpointId,
    query: &ReceiptQuery,
) -> Result<Option<Receipt>> {
    tokio::time::timeout(Duration::from_secs(5), async {
        let conn = endpoint.connect(server, STATUS_ALPN).await?;
        let (mut send, mut recv) = conn.open_bi().await?;
        send.write_all(&serde_json::to_vec(query)?).await?;
        send.finish()?;
        let receipt: Option<Receipt> = serde_json::from_slice(&recv.read_to_end(4096).await?)?;
        if let Some(receipt) = &receipt {
            ensure!(
                receipt.id == query.id && receipt.digest == query.digest && receipt.error.is_none(),
                "Report receipt mismatch"
            );
        }
        Ok(receipt)
    })
    .await
    .context("Report receipt lookup timed out")?
}

pub async fn upload(
    endpoint: &Endpoint,
    server: EndpointId,
    bytes: &[u8],
    report_id: &str,
) -> Result<()> {
    upload_with_progress(endpoint, server, bytes, report_id, |_| {}).await
}

/// Progress counts bytes queued to QUIC; delivery requires the final receipt.
pub async fn upload_with_progress(
    endpoint: &Endpoint,
    server: EndpointId,
    bytes: &[u8],
    report_id: &str,
    mut progress: impl FnMut(usize) + Send,
) -> Result<()> {
    ensure!(
        bytes.len() <= MAX_COMPRESSED,
        "Compressed report exceeds 96 MiB"
    );
    let query = ReceiptQuery {
        id: report_id.into(),
        digest: blake3::hash(bytes).to_hex().to_string(),
    };
    // A retry after a lost ACK must not send the entire archive again.
    if committed_receipt(endpoint, server, &query)
        .await
        .ok()
        .flatten()
        .is_some()
    {
        progress(bytes.len());
        return Ok(());
    }
    let connection = connect_report(endpoint, server, report_id).await?;
    tokio::time::timeout(Duration::from_secs(300), async {
        let (mut outgoing, mut incoming) = connection.open_bi().await?;
        for (index, chunk) in bytes.chunks(64 * 1024).enumerate() {
            outgoing.write_all(chunk).await?;
            progress(index * 64 * 1024 + chunk.len());
        }
        outgoing.finish()?;
        let read = incoming.read_to_end(4096);
        tokio::pin!(read);
        let mut disconnected = false;
        let reply: Receipt = loop {
            tokio::select! {
                result = &mut read, if !disconnected => match result {
                    Ok(bytes) => break serde_json::from_slice(&bytes)?,
                    Err(error) => {
                        eprintln!("Report receipt stream interrupted id={report_id}: {error}; checking committed status");
                        disconnected = true;
                    }
                },
                _ = tokio::time::sleep(Duration::from_secs(3)) => {
                    if let Ok(Some(receipt)) = committed_receipt(endpoint, server, &query).await {
                        break receipt;
                    }
                }
            }
        };
        if let Some(reason) = reply.error {
            anyhow::bail!("{reason}");
        }
        ensure!(
            reply.id == report_id && reply.digest == query.digest,
            "Report receipt mismatch"
        );
        Ok(())
    })
    .await
    .context("Report upload or acknowledgement timed out")?
}

async fn connect_report(
    endpoint: &Endpoint,
    server: EndpointId,
    report_id: &str,
) -> Result<iroh::endpoint::Connection> {
    let mut last_error = None;
    for attempt in 1..=3 {
        let result = tokio::time::timeout(Duration::from_secs(15), endpoint.connect(server, ALPN))
            .await
            .context("Report endpoint connection timed out")
            .and_then(|result| result.map_err(anyhow::Error::from));
        match result {
            Ok(connection) => return Ok(connection),
            Err(error) => {
                eprintln!(
                    "Report connection attempt failed id={report_id} server={server} attempt={attempt}/3: {error:#}"
                );
                last_error = Some(error);
            }
        }
        if attempt < 3 {
            tokio::time::sleep(Duration::from_millis(300 * attempt)).await;
        }
    }
    Err(last_error.expect("at least one connection attempt"))
        .context("Could not connect to report receiver after 3 attempts")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn damaged_or_concatenated_archives_cannot_be_acknowledged() {
        let report: Report = serde_json::from_value(json!({
            "version": 1, "agent_version":"test", "id":"00000000-0000-4000-8000-000000000001",
            "comment":"Check this snapshot", "created_ms":2,
            "summary":{"dota_match_id":"123","hero":"weaver","mode":"turbo","result":"unknown","first_seen":1,"last_seen":2},
            "cursor":{"packet_id":1,"requested_clock":0.0},
            "packets":[{"id":1,"session_id":1,"received_ms":1,"clock":0.0,"raw":{"hero":{"level":1}}}],
            "plans":[],"teammates":[],"chat":null,"timeline":{}
        })).unwrap();
        let mut bytes = encode(&report).unwrap();
        assert_eq!(decode(&bytes).unwrap().selected().unwrap().id, 1);
        let original = bytes.len();
        bytes.extend_from_within(..);
        assert!(decode(&bytes).is_err());
        assert!(decode(&bytes[..original - 4]).is_err());
        bytes[original - 8] ^= 1;
        assert!(decode(&bytes[..original]).is_err());
    }
}

#[cfg(test)]
#[test]
fn shared_report_access_retains_frozen_target_and_disables_without_network() {
    let access = ReportAccess::default();
    let plugin = access.clone();
    assert!(!plugin.enabled());
    let id = iroh::SecretKey::generate().public().to_string();
    access.update(&id).unwrap();
    let frozen = plugin.target().unwrap();
    assert_eq!(frozen.id(), id);
    assert!(access.update("not-an-endpoint").is_err());
    assert_eq!(plugin.target(), Some(frozen.clone()));
    access.update("").unwrap();
    assert!(!plugin.enabled());
    assert_eq!(frozen.id(), id);
}
