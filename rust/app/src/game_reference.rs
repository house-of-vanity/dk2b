//! Build identity is captured with the match; references never follow today's patch on replay.
use anyhow::Result;
use dk2b_dota_assets::reference::{Bundle, GameVersion};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

pub fn installed() -> GameVersion {
    crate::platform::dota_dir()
        .and_then(|p| std::fs::read_to_string(p.join("game/dota/steam.inf")).ok())
        .map(|s| GameVersion::from_steam_inf(&s))
        .unwrap_or_default()
}
pub fn initialize(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS match_references (
        match_id INTEGER PRIMARY KEY REFERENCES matches(id), bundle TEXT NOT NULL)",
    )?;
    Ok(())
}
pub fn read(db: &Connection, id: i64) -> Result<Option<Bundle>> {
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='match_references')",
        [],
        |r| r.get(0),
    )?;
    if !exists {
        return Ok(None);
    }
    let json: Option<String> = db
        .query_row(
            "SELECT bundle FROM match_references WHERE match_id=?",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(json
        .map(|s| serde_json::from_str::<Bundle>(&s))
        .transpose()?
        .filter(Bundle::valid))
}
pub fn save(db: &Connection, id: i64, bundle: &Bundle) -> Result<()> {
    anyhow::ensure!(bundle.valid(), "Invalid game reference digest");
    initialize(db)?;
    db.execute("INSERT INTO match_references(match_id,bundle) VALUES(?,?) ON CONFLICT(match_id) DO NOTHING", params![id,serde_json::to_string(bundle)?])?;
    Ok(())
}
pub fn version(packet: &Value) -> GameVersion {
    let mut v: GameVersion =
        serde_json::from_value(packet["dk2b_game_version"].clone()).unwrap_or_default();
    v.gsi_api = packet["provider"]["version"].as_u64();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn match_binding_survives_new_versions_and_legacy_data_stays_unknown() -> Result<()> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(
            "CREATE TABLE matches(id INTEGER PRIMARY KEY);INSERT INTO matches VALUES(22)",
        )?;
        initialize(&db)?;
        let mut bundle = Bundle {
            items: json!({"gungir":{"cost":4650}}),
            abilities: json!({}),
            ..Default::default()
        };
        bundle.seal();
        save(&db, 22, &bundle)?;
        let digest = bundle.digest.clone();
        bundle.items["gungir"]["cost"] = json!(1);
        bundle.seal();
        save(&db, 22, &bundle)?;
        assert_eq!(read(&db, 22)?.unwrap().digest, digest);
        let legacy = version(&json!({"provider":{"version":48}}));
        assert_eq!(legacy.gsi_api, Some(48));
        assert!(legacy.client.is_none());
        Ok(())
    }
    #[tokio::test]
    #[ignore = "Public network smoke test against the installed Dota build"]
    async fn installed_build_resolves_exact_valve_snapshot() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let version = installed();
        anyhow::ensure!(version.client.is_some(), "Dota not installed");
        let bundle = dk2b_dota_assets::reference::resolve(dir.path(), version).await?;
        anyhow::ensure!(bundle.verified, "Expected matching Valve build");
        let bundle = dk2b_dota_assets::reference::with_heroes(bundle, &["hoodwink".into()]).await?;
        anyhow::ensure!(
            bundle.abilities["hoodwink_acorn_shot"]["dmg_type"] == "DAMAGE_TYPE_PHYSICAL",
            "Missing versioned hero abilities"
        );
        anyhow::ensure!(
            !bundle.items["gungir"]["components"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "maelstrom"),
            "Stale Gleipnir recipe"
        );
        println!(
            "Verified Dota {} reference {}",
            bundle.version.client.as_deref().unwrap(),
            bundle.digest
        );
        Ok(())
    }
}
