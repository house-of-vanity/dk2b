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
pub const MAX_COMPRESSED: usize = 96 * 1024 * 1024;
const MAX_JSON: u64 = 768 * 1024 * 1024;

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
    let connection = tokio::time::timeout(Duration::from_secs(45), endpoint.connect(server, ALPN))
        .await
        .context("Report endpoint connection timed out")??;
    tokio::time::timeout(Duration::from_secs(300), async {
        let (mut outgoing, mut incoming) = connection.open_bi().await?;
        for (index, chunk) in bytes.chunks(64 * 1024).enumerate() {
            outgoing.write_all(chunk).await?;
            progress(index * 64 * 1024 + chunk.len());
        }
        outgoing.finish()?;
        let reply: Receipt = serde_json::from_slice(&incoming.read_to_end(4096).await?)?;
        if let Some(reason) = reply.error {
            anyhow::bail!("{reason}");
        }
        ensure!(
            reply.id == report_id && reply.digest == blake3::hash(bytes).to_hex().as_str(),
            "Report receipt mismatch"
        );
        Ok(())
    })
    .await
    .context("Report upload or acknowledgement timed out")?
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
