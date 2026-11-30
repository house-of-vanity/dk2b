//! Immutable match-scoped facts. GSI's provider.version is never a gameplay patch.
mod kv;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameVersion {
    pub client: Option<String>,
    pub server: Option<String>,
    pub revision: Option<String>,
    pub gsi_api: Option<u64>,
}
impl GameVersion {
    pub fn from_steam_inf(text: &str) -> Self {
        let fields: BTreeMap<_, _> = text
            .lines()
            .filter_map(|l| l.trim().split_once('='))
            .collect();
        let get = |key| {
            fields
                .get(key)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        Self {
            client: get("ClientVersion"),
            server: get("ServerVersion"),
            revision: get("SourceRevision"),
            gsi_api: None,
        }
    }
    pub fn same_build(&self, other: &Self) -> bool {
        self.client.is_some()
            && self.revision.is_some()
            && self.client == other.client
            && self.server == other.server
            && self.revision == other.revision
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Bundle {
    pub version: GameVersion,
    pub verified: bool,
    pub source: String,
    pub digest: String,
    pub items: Value,
    pub abilities: Value,
    pub heroes: Value,
}
impl Bundle {
    pub fn seal(&mut self) {
        self.digest.clear();
        self.digest = blake3::hash(&serde_json::to_vec(self).expect("reference JSON"))
            .to_hex()
            .to_string();
    }
    pub fn valid(&self) -> bool {
        let mut copy = self.clone();
        copy.seal();
        self.digest == copy.digest && self.items.is_object() && self.abilities.is_object()
    }
    pub fn metadata(&self) -> Value {
        json!({"version":self.version,"verified":self.verified,"source":self.source,"digest":self.digest})
    }
    pub fn lookup(&self, names: &[String]) -> Value {
        let entities: Vec<_> = names.iter().take(5).map(|name| {
            let id = name.trim_start_matches("item_").trim_start_matches("npc_dota_hero_");
            for (kind, data) in [("items", &self.items), ("abilities", &self.abilities), ("heroes", &self.heroes)] {
                if let Some(definition) = data.get(id).or_else(|| data.as_object()?.values().find(|v| v["dname"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(name)))) {
                    return json!({"kind":kind,"id":id,"definition":definition});
                }
            }
            json!({"query":name,"error":"Not in the pinned match reference; do not substitute current patch facts"})
        }).collect();
        json!({"reference":self.metadata(),"entities":entities})
    }
}

async fn fetch(client: &reqwest::Client, url: &str) -> Result<String> {
    let mut response = client.get(url).send().await?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= 16 * 1024 * 1024,
            "Reference response too large"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8(bytes)?)
}
const REPO: &str = "https://raw.githubusercontent.com/SteamTracking/GameTracking-Dota2";
async fn revision(client: &reqwest::Client, version: &GameVersion) -> Result<String> {
    ensure!(
        version.client.is_some() && version.revision.is_some(),
        "Game build not recorded"
    );
    // Pin first, then read every file at that SHA. Never mix moving master files.
    let url = "https://api.github.com/repos/SteamTracking/GameTracking-Dota2/commits?path=game/dota/steam.inf&per_page=20";
    let commits: Value = serde_json::from_str(&fetch(client, url).await?)?;
    for commit in commits.as_array().context("Invalid game revision list")? {
        let sha = commit["sha"].as_str().context("Missing game revision")?;
        ensure!(
            sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid revision"
        );
        let inf = fetch(client, &format!("{REPO}/{sha}/game/dota/steam.inf")).await?;
        if version.same_build(&GameVersion::from_steam_inf(&inf)) {
            return Ok(sha.into());
        }
    }
    anyhow::bail!("Matching Valve build not mirrored yet")
}

fn normalized(def: &Value, name: &str, tokens: &Value) -> Value {
    let key = format!("dota_tooltip_ability_{name}");
    let token = |suffix: &str| {
        tokens
            .get(format!("{key}{suffix}"))
            .or_else(|| {
                tokens
                    .as_object()?
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(&format!("{key}{suffix}")))
                    .map(|(_, v)| v)
            })
            .cloned()
            .unwrap_or(Value::Null)
    };
    json!({"dname":token(""),"desc":token("_description"),"notes":token("_note0"),
        "behavior":def["AbilityBehavior"],"target_team":def["AbilityUnitTargetTeam"],
        "dmg_type":def["AbilityUnitDamageType"],"bkbpierce":def["SpellImmunityType"],
        "mc":def["AbilityManaCost"],"cd":def["AbilityCooldown"],"values":def["AbilityValues"],
        "valve":def})
}
pub fn valve_bundle(
    version: GameVersion,
    source: String,
    items: &str,
    abilities: &str,
    english: &str,
) -> Result<Bundle> {
    let items = kv::parse(items)?;
    let abilities = kv::parse(abilities)?;
    let english = kv::parse(english)?;
    let tokens = &english["lang"]["Tokens"];
    ensure!(tokens.is_object(), "Missing Valve localization");
    let definitions = items["DOTAAbilities"]
        .as_object()
        .context("Missing Valve items")?;
    let mut shop = serde_json::Map::new();
    for (name, def) in definitions {
        let Some(id) = name.strip_prefix("item_") else {
            continue;
        };
        let mut v = normalized(def, name, tokens);
        let recipe = &definitions
            .get(&format!("item_recipe_{id}"))
            .unwrap_or(&Value::Null)["ItemRequirements"];
        let recipes: Vec<Vec<String>> = recipe
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
            .filter_map(Value::as_str)
            .map(|s| {
                s.split(';')
                    .map(|s| {
                        s.trim()
                            .trim_end_matches('*')
                            .trim_start_matches("item_")
                            .to_owned()
                    })
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .collect();
        v["components"] = json!(recipes.first().cloned().unwrap_or_default());
        v["recipe_alternatives"] = json!(recipes);
        v["cost"] = json!(
            def["ItemCost"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0)
        );
        v["purchasable"] = json!(
            !id.starts_with("recipe_")
                && def["ItemPurchasable"] != "0"
                && def["ItemObsolete"] != "1"
                && def["ItemIsNeutralDrop"] != "1"
                && def["ItemIsNeutralDrop"] != "true"
                && def["ItemCost"]
                    .as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .is_some_and(|c| c > 0)
        );
        v["tags"] = def["ItemShopTags"].clone();
        shop.insert(id.into(), v);
    }
    let mut spells = serde_json::Map::new();
    // Hero definitions are split into individual files, but all gameplay
    // descriptions live in this exact revision's English localization.
    for (key, description) in tokens.as_object().unwrap() {
        let lower = key.to_ascii_lowercase();
        if let Some(name) = lower
            .strip_prefix("dota_tooltip_ability_")
            .and_then(|s| s.strip_suffix("_description"))
        {
            if !name.starts_with("item_") {
                spells.insert(
                    name.into(),
                    json!({"desc":description,"numeric_values":"unknown"}),
                );
            }
        }
    }
    for (name, def) in abilities["DOTAAbilities"]
        .as_object()
        .context("Missing Valve abilities")?
    {
        spells.insert(name.clone(), normalized(def, name, tokens));
    }
    let mut bundle = Bundle {
        version,
        verified: true,
        source,
        items: shop.into(),
        abilities: spells.into(),
        heroes: json!({}),
        ..Default::default()
    };
    bundle.seal();
    Ok(bundle)
}

/// Enrich the immutable snapshot before it is bound to a match. Every download
/// uses the same commit; later lookups never reach out to current game data.
pub async fn with_heroes(mut bundle: Bundle, names: &[String]) -> Result<Bundle> {
    if !bundle.verified {
        return Ok(bundle);
    }
    let sha = bundle
        .source
        .rsplit('/')
        .next()
        .context("Missing revision")?
        .to_owned();
    ensure!(
        sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid revision"
    );
    let client = reqwest::Client::builder()
        .user_agent("dk2b-game-reference")
        .timeout(std::time::Duration::from_secs(12))
        .build()?;
    let tasks = names.iter().take(10).map(|name| {
        let client = client.clone();
        let sha = sha.clone();
        async move {
            ensure!(crate::valid("heroes", name), "Invalid hero ID");
            let text = fetch(
                &client,
                &format!(
                    "{REPO}/{sha}/game/dota/pak01_dir/scripts/npc/heroes/npc_dota_hero_{name}.txt"
                ),
            )
            .await?;
            let data = kv::parse(&text)?;
            Ok::<_, anyhow::Error>((
                name.clone(),
                data["DOTAHeroes"][format!("npc_dota_hero_{name}")].clone(),
            ))
        }
    });
    for result in futures_util::future::join_all(tasks).await {
        if let Ok((name, hero)) = result {
            bundle.heroes[&name] = json!({"attack_type":hero["AttackCapabilities"],"primary_attr":hero["AttributePrimary"],"dname":name});
            for (id, def) in hero["AbilityDefinitions"].as_object().into_iter().flatten() {
                let old = bundle.abilities[id]["desc"].clone();
                let mut normalized = normalized(def, id, &json!({}));
                normalized["desc"] = old;
                bundle.abilities[id] = normalized;
            }
        }
    }
    bundle.seal();
    Ok(bundle)
}

/// Cached under build identity. A fallback is labelled, sealed and frozen too.
pub async fn resolve(dir: &Path, version: GameVersion) -> Result<Bundle> {
    let key = blake3::hash(&serde_json::to_vec(&version)?)
        .to_hex()
        .to_string();
    let path = dir.join("versions").join(format!("{key}.json"));
    if let Ok(bytes) = tokio::fs::read(&path).await {
        if let Ok(bundle) = serde_json::from_slice::<Bundle>(&bytes) {
            if bundle.valid() && bundle.version == version {
                return Ok(bundle);
            }
        }
    }
    let client = reqwest::Client::builder()
        .user_agent("dk2b-game-reference")
        .timeout(std::time::Duration::from_secs(12))
        .build()?;
    let valve = async {
        let sha = revision(&client, &version).await?;
        let base = format!("{REPO}/{sha}/game/dota/pak01_dir");
        let item_url = format!("{base}/scripts/npc/items.txt");
        let ability_url = format!("{base}/scripts/npc/npc_abilities.txt");
        let language_url = format!("{base}/resource/localization/abilities_english.txt");
        let (items, abilities, english) = tokio::try_join!(
            fetch(&client, &item_url),
            fetch(&client, &ability_url),
            fetch(&client, &language_url)
        )?;
        valve_bundle(
            version.clone(),
            format!("https://github.com/SteamTracking/GameTracking-Dota2/tree/{sha}"),
            &items,
            &abilities,
            &english,
        )
    }
    .await;
    let bundle = match valve {
        Ok(bundle) => bundle,
        Err(_) => {
            let (items, _) = crate::knowledge::load_dataset(&client, dir, "items").await?;
            let (abilities, _) = crate::knowledge::load_dataset(&client, dir, "abilities").await?;
            let mut bundle = Bundle {
                version,
                verified: false,
                source: "OpenDota fallback; build equivalence unverified".into(),
                items,
                abilities,
                heroes: json!({}),
                ..Default::default()
            };
            bundle.seal();
            bundle
        }
    };
    // Only verified bundles are reusable for a future match. A fallback is frozen
    // in the current match's database, allowing subsequent matches to recover.
    if bundle.verified {
        tokio::fs::create_dir_all(path.parent().unwrap()).await?;
        let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
        tokio::fs::write(&temp, serde_json::to_vec(&bundle)?).await?;
        tokio::fs::rename(temp, path).await?;
    }
    Ok(bundle)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn valve_snapshot_is_sealed_and_recipes_override_old_training_memory() {
        let version = GameVersion::from_steam_inf(
            "ClientVersion=6998\nServerVersion=6998\nSourceRevision=11284646\n",
        );
        let items = r#""DOTAAbilities" { "item_recipe_gungir" { "ItemRequirements" { "01" "item_rod_of_atos*;item_chasm_stone" } }
            "item_gungir" { "ItemCost" "4650" "AbilityValues" { "duration" "2" } }
            "item_removed" { "ItemCost" "100" "ItemPurchasable" "0" } }"#;
        let abilities =
            r#""DOTAAbilities" { "test" { "AbilityUnitDamageType" "DAMAGE_TYPE_PHYSICAL" } }"#;
        let english = r#""lang" { "Tokens" { "DOTA_Tooltip_ability_item_gungir" "Gleipnir" "DOTA_Tooltip_ability_item_gungir_Description" "Roots enemies for %duration% seconds."
            "DOTA_Tooltip_ability_hoodwink_acorn_shot_Description" "Fires an attack." } }"#;
        let mut b =
            valve_bundle(version.clone(), "fixture".into(), items, abilities, english).unwrap();
        assert!(b.valid() && b.verified);
        assert_eq!(
            b.items["gungir"]["components"],
            json!(["rod_of_atos", "chasm_stone"])
        );
        assert_eq!(b.items["gungir"]["dname"], "Gleipnir");
        assert_eq!(b.items["removed"]["purchasable"], false);
        assert_eq!(
            b.abilities["hoodwink_acorn_shot"]["desc"],
            "Fires an attack."
        );
        assert!(!version.same_build(&GameVersion {
            gsi_api: Some(48),
            ..Default::default()
        }));
        assert!(version.same_build(&GameVersion {
            gsi_api: Some(49),
            ..version.clone()
        }));
        b.items["gungir"]["cost"] = json!(1);
        assert!(!b.valid());
    }
    #[test]
    fn keyvalues_handles_comments_escapes_unicode_and_rejects_truncation() {
        let v = kv::parse(
            "\u{feff}\"root\" { // comment\n \"name\" \"Русский \\\"текст\\\"\" \"number\" 2 }",
        )
        .unwrap();
        assert_eq!(v["root"]["name"], "Русский \"текст\"");
        assert!(kv::parse("\"root\" { \"x\" \"y\"").is_err());
    }
}
