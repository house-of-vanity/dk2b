use super::{GamePlugin, IndexBuilder};
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use dk2b_report_types::{Packet, Report};
use ravenswatch_buddy::plugin::{archive_name, index_report, verify_archive_size};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    io::{Seek, Write},
    time::{Duration, UNIX_EPOCH},
};
use tempfile::{NamedTempFile, TempDir};

const MAX_PARTS: usize = 64;
const MAX_COMPRESSED: usize = 80 * 1024 * 1024;
const MAX_DECODED: u64 = 512 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    recording_id: String,
    offset_ms: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive<'a> {
    name: &'a str,
    modified_ms: i64,
    archive_b64: &'a str,
}

struct Upload {
    root: TempDir,
    names: HashSet<String>,
    compressed: usize,
    decoded: u64,
}
impl Upload {
    fn new() -> Result<Self> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("recordings"))?;
        Ok(Self {
            root,
            names: HashSet::new(),
            compressed: 0,
            decoded: 0,
        })
    }

    fn observe(&mut self, packet: &Packet) -> Result<()> {
        ensure!(
            self.names.len() < MAX_PARTS,
            "Too many Ravenswatch recording parts"
        );
        let archive: Archive<'_> =
            serde_json::from_str(packet.raw.get()).context("Invalid Ravenswatch archive packet")?;
        ensure!(
            archive_name(archive.name),
            "Invalid Ravenswatch recording filename"
        );
        ensure!(
            !self.names.contains(archive.name),
            "Duplicate Ravenswatch recording filename"
        );
        let remaining = MAX_COMPRESSED - self.compressed;
        ensure!(
            !archive.archive_b64.is_empty()
                && archive.archive_b64.len() <= remaining.div_ceil(3) * 4,
            "Ravenswatch compressed archive exceeds size limit"
        );
        let raw = STANDARD
            .decode(archive.archive_b64)
            .context("Invalid Ravenswatch base64 archive")?;
        ensure!(
            !raw.is_empty() && raw.len() <= remaining,
            "Ravenswatch compressed archive exceeds size limit"
        );
        let modified = UNIX_EPOCH
            .checked_add(Duration::from_millis(
                u64::try_from(archive.modified_ms).context("Invalid archive modification time")?,
            ))
            .context("Invalid archive modification time")?;
        // Materialize outside recordings first. Only verified, complete data
        // are exposed to the original indexer, and never at sender paths.
        let mut staged = NamedTempFile::new_in(self.root.path())?;
        staged.write_all(&raw)?;
        staged.as_file_mut().rewind()?;
        let decoded = verify_archive_size(staged.as_file_mut())
            .map_err(|e| anyhow::anyhow!("Invalid Ravenswatch recording: {e}"))?;
        self.decoded = self
            .decoded
            .checked_add(decoded)
            .context("Ravenswatch decoded recording size overflow")?;
        ensure!(
            self.decoded <= MAX_DECODED,
            "Ravenswatch decoded recording exceeds size limit"
        );
        staged.as_file().set_modified(modified)?;
        staged.persist_noclobber(self.root.path().join("recordings").join(archive.name))?;
        self.compressed += raw.len();
        self.names.insert(archive.name.to_owned());
        Ok(())
    }
    fn finish(self, report: &Report) -> Result<Value> {
        ensure!(!self.names.is_empty(), "Empty Ravenswatch recording");
        let selection: Selection = serde_json::from_value(report.timeline.clone())
            .context("Invalid Ravenswatch recording selector")?;
        let selected_archive = format!("{}.jsonl.zst", selection.recording_id);
        ensure!(
            archive_name(&selected_archive) && self.names.contains(&selected_archive),
            "Selected Ravenswatch recording is missing"
        );
        let run = index_report(
            self.root.path(),
            &selection.recording_id,
            selection.offset_ms,
        )
        .map_err(|e| anyhow::anyhow!("Could not index original Ravenswatch recording: {e}"))?;
        // The uploader should include exactly the original selected run parts,
        // not unrelated recordings. The portable index contains no paths.
        let selected_parts: Option<HashSet<String>> = run
            .get("parts")
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    .map(|part| part.as_str().map(|s| format!("{s}.jsonl.zst")))
                    .collect()
            })
            .flatten();
        ensure!(
            selected_parts.as_ref() == Some(&self.names),
            "Ravenswatch upload contains unrelated or missing recording parts"
        );
        Ok(json!({"version": 1, "run": run}))
    }
}

struct Builder {
    upload: Result<Upload>,
}
impl Builder {
    fn new() -> Self {
        Self {
            upload: Upload::new(),
        }
    }
}
impl IndexBuilder for Builder {
    fn observe(&mut self, packet: &Packet) {
        if let Ok(upload) = &mut self.upload {
            if let Err(error) = upload.observe(packet) {
                // Keep the first failure and drop all staging files immediately.
                self.upload = Err(error);
            }
        }
    }
    fn finish(self: Box<Self>, report: &Report) -> Result<Value> {
        self.upload?.finish(report)
    }
}
fn prompt(language: &str) -> String {
    format!(
        "Review a recorded Ravenswatch run in {language}. Distinguish observations from unknowns; never invent game data."
    )
}
pub const PLUGIN: GamePlugin = GamePlugin {
    id: "ravenswatch",
    name: "Ravenswatch",
    format: 1,
    index_version: 1,
    builder: |_| Box::new(Builder::new()),
    reference: |_| json!({}),
    analyst_prompt: prompt,
    analyst_enabled: false,
};

#[cfg(test)]
mod tests {
    use super::*;
    const NAME: &str = "run-20261225-120000-000001.jsonl.zst";
    const ID: &str = "run-20261225-120000-000001";
    fn packet(id: i64, name: &str, bytes: &[u8]) -> Packet {
        serde_json::from_value(json!({
            "id": id,"session_id":1,"received_ms":1766664000000i64,"clock":null,
            "raw":{"name":name,"modified_ms":1766664000000i64,"archive_b64":STANDARD.encode(bytes)}
        }))
        .unwrap()
    }
    fn report(packets: Vec<Packet>, id: &str) -> Report {
        serde_json::from_value(json!({
            "game_id":"ravenswatch","version":1,"id":"12345678-1234-1234-1234-123456789012","nickname":"Tester",
            "agent_version":"test","created_ms":0,"comment":"fixture",
            "summary":{"dota_match_id":id,"hero":"Juliet","mode":"Ravenswatch","result":"Partial","first_seen":0,"last_seen":1000},
            "cursor":{"packet_id":1,"requested_clock":0.},"packets":packets,"plans":[],"teammates":[],"chat":null,
            "timeline":{"recording_id":id,"offset_ms":0}
        })).unwrap()
    }
    fn archive() -> Vec<u8> {
        let mut lines = String::new();
        for i in 0..8 {
            lines.push_str(&format!("{}\n",json!({"version":1,"elapsed_ms":i*500,"snapshot":{"status":"fresh","data":{"hero_name":"Juliet","level":4,"chapter":0,"hp":100-i,"play_ms":i*500}}})));
        }
        zstd::encode_all(lines.as_bytes(), 1).unwrap()
    }
    #[test]
    fn ravenswatch_original_index_and_registry() -> Result<()> {
        assert!(archive_name(NAME));
        let report = report(vec![packet(1, NAME, &archive())], ID);
        report.validate().map_err(anyhow::Error::msg)?;
        // Exercise the original upload codec and header admission, not a
        // separate test-only index format.
        let wire = dk2b_report_wire::encode(&report)?;
        let header = dk2b_report_wire::peek_header(&wire)?;
        assert_eq!(header.game_id, "ravenswatch");
        assert_eq!(header.version, 1);
        let report = dk2b_report_wire::decode(&wire)?;
        let game = super::super::for_report(&report)?;
        assert_eq!(game.id, "ravenswatch");
        assert!(!game.analyst_enabled);
        let index = game.index(&report)?;
        assert_eq!(index["version"], 1);
        assert_eq!(index["run"]["id"], ID);
        assert!(
            index["run"]["frames"]
                .as_array()
                .is_some_and(|f| f.len() >= 2)
        );
        assert_eq!(index["run"]["frames"][0]["party"][0]["hero_name"], "Juliet");
        assert!(index["run"].get("file").is_none());
        let mut replay = report.clone();
        let mut builder = (game.builder)(&replay);
        for p in std::mem::take(&mut replay.packets) {
            builder.observe(&p);
        }
        assert_eq!(builder.finish(&replay)?, index);
        Ok(())
    }
    #[test]
    fn ravenswatch_rejects_invalid_paths_duplicates_and_corruption() {
        let valid = archive();
        for packets in [
            vec![packet(1, "../escape.jsonl.zst", &valid)],
            vec![packet(1, NAME, b"invalid")],
            vec![packet(1, NAME, &valid), packet(2, NAME, &valid)],
        ] {
            assert!(PLUGIN.index(&report(packets, ID)).is_err());
        }
        assert!(
            PLUGIN
                .index(&report(vec![packet(1, NAME, &valid)], "../escape"))
                .is_err()
        );
    }
    #[test]
    fn ravenswatch_materializes_only_validated_parts_and_bounds_aggregates() -> Result<()> {
        let bytes = archive();
        let valid = packet(1, NAME, &bytes);
        let mut upload = Upload::new()?;
        upload.observe(&valid)?;
        let file = upload.root.path().join("recordings").join(NAME);
        assert_eq!(fs::read(&file)?, bytes);
        let millis = fs::metadata(&file)?
            .modified()?
            .duration_since(UNIX_EPOCH)?
            .as_millis();
        assert_eq!(millis, 1766664000000);
        assert!(upload.decoded > 0);
        let mut too_large = Upload::new()?;
        too_large.compressed = MAX_COMPRESSED - 1;
        assert!(too_large.observe(&valid).is_err());
        assert_eq!(
            fs::read_dir(too_large.root.path().join("recordings"))?.count(),
            0
        );
        let mut too_expanded = Upload::new()?;
        too_expanded.decoded = MAX_DECODED;
        assert!(too_expanded.observe(&valid).is_err());
        assert_eq!(
            fs::read_dir(too_expanded.root.path().join("recordings"))?.count(),
            0
        );
        let mut too_many = Upload::new()?;
        too_many.names = (0..MAX_PARTS).map(|n| format!("part{n}")).collect();
        assert!(too_many.observe(&valid).is_err());
        Ok(())
    }
    #[test]
    #[ignore = "requires a local Ravenswatch original archive and selected recording offset"]
    fn ravenswatch_real_archive() -> Result<()> {
        let path = std::path::PathBuf::from(std::env::var("RW_TEST_ARCHIVE")?);
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .context("Missing archive filename")?;
        let id = name
            .strip_suffix(".jsonl.zst")
            .context("Missing archive extension")?;
        let mut r = report(vec![packet(1, name, &fs::read(&path)?)], id);
        r.timeline["offset_ms"] = json!(
            std::env::var("RW_TEST_OFFSET_MS")
                .ok()
                .and_then(|x| x.parse::<u64>().ok())
                .unwrap_or(0)
        );
        let index = PLUGIN.index(&r)?;
        eprintln!(
            "Original Ravenswatch archive: {} frames",
            index["run"]["frames"].as_array().map(Vec::len).unwrap_or(0)
        );
        assert!(
            index["run"]["frames"]
                .as_array()
                .is_some_and(|f| !f.is_empty())
        );
        Ok(())
    }
}
