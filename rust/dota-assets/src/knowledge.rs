//! Local cache and bounded retrieval of public Dota constants for both analysts.
use anyhow::{Context, Result};
use serde_json::{Value, json};

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

pub async fn lookup(
    directory: &std::path::Path,
    args: &Value,
    cache_only: bool,
    canonical: fn(&str) -> String,
) -> Result<Value> {
    let names = args["names"]
        .as_array()
        .context("names array is required")?;
    anyhow::ensure!(!names.is_empty() && names.len() <= 5, "Use 1..5 names");
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    let mut data = std::collections::HashMap::new();
    let mut warnings = Vec::new();
    let downloads = ["heroes", "items", "abilities", "hero_abilities", "patch"]
        .into_iter()
        .map(|dataset| {
            let client = client.clone();
            async move {
                let result = if cache_only {
                    async {
                        let bytes = tokio::fs::read(directory.join(format!("{dataset}.json"))).await?;
                        Ok::<_, anyhow::Error>((serde_json::from_slice::<Value>(&bytes)?, Some(format!("{dataset}: local cache; freshness and historical patch equivalence not guaranteed"))))
                    }.await
                } else { load_dataset(&client, directory, dataset).await };
                (dataset, result)
            }
        });
    for (dataset, result) in futures_util::future::join_all(downloads).await {
        match result {
            Ok((value, warning)) => {
                data.insert(dataset, value);
                if let Some(warning) = warning {
                    warnings.push(warning);
                }
            }
            Err(e) => warnings.push(format!("{dataset}: {e:#}")),
        }
    }
    let mut results = Vec::new();
    for name in names {
        let input = name.as_str().context("Entity names must be strings")?;
        let key = canonical(input);
        let mut found = None;
        for dataset in ["heroes", "items", "abilities"] {
            if let Some(map) = data.get(dataset).and_then(Value::as_object) {
                for (id, entity) in map {
                    let normalized = entity
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(id)
                        .trim_start_matches("npc_dota_hero_")
                        .trim_start_matches("item_");
                    let display = entity
                        .get("localized_name")
                        .or_else(|| entity.get("dname"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_lowercase()
                        .replace([' ', '-'], "_");
                    if id == &key || normalized == key || display == key {
                        let definition = if cache_only {
                            let fields = [
                                "name",
                                "localized_name",
                                "dname",
                                "cost",
                                "qual",
                                "desc",
                                "abilities",
                                "hint",
                                "notes",
                                "attrib",
                                "components",
                                "mc",
                                "cd",
                                "dmg_type",
                                "bkbpierce",
                                "dispellable",
                                "behavior",
                                "target_team",
                                "target_type",
                                "primary_attr",
                                "attack_type",
                                "roles",
                            ];
                            let mut selected = serde_json::Map::new();
                            for field in fields {
                                if let Some(v) = entity.get(field) {
                                    selected.insert(field.into(), v.clone());
                                }
                            }
                            Value::Object(selected)
                        } else {
                            entity.clone()
                        };
                        let mut result = json!({"kind":dataset,"id":id,"definition":definition});
                        if dataset == "items" {
                            result["interpretation"] = json!(
                                "components is the assembly recipe, not additional inventory requirements for activating the completed item. Use the abilities descriptions for effects and their conditions; do not infer activation requirements from the recipe."
                            );
                        }
                        if dataset == "heroes" && !cache_only {
                            let hero_key = entity.get("name").and_then(Value::as_str).unwrap_or("");
                            if let Some(hero) =
                                data.get("hero_abilities").and_then(|v| v.get(hero_key))
                            {
                                let abilities=hero.get("abilities").and_then(Value::as_array).map(|names|names.iter().take(8).filter_map(|name|name.as_str()).map(|n|json!({"name":n,"definition":data.get("abilities").and_then(|v|v.get(n))})).collect::<Vec<_>>()).unwrap_or_default();
                                result["abilities"] = json!(abilities);
                            }
                        }
                        found = Some(result);
                        break;
                    }
                }
            }
            if found.is_some() {
                break;
            }
        }
        results.push(
            found.unwrap_or(
                json!({"query":input,"error":"Entity not found in available constants"}),
            ),
        );
    }
    Ok(
        json!({"source":"https://github.com/odota/dotaconstants","retrieved_at_ms":now_ms(),"patch_metadata":data.get("patch").and_then(Value::as_array).and_then(|a|a.last()),"warnings":warnings,"entities":results,"limits":"Constants are from current downloaded/cache version, which may differ from the selected historical match's patch. Do not claim patch-identical history."}),
    )
}

pub async fn load_dataset(
    client: &reqwest::Client,
    directory: &std::path::Path,
    dataset: &str,
) -> Result<(Value, Option<String>)> {
    anyhow::ensure!(
        matches!(
            dataset,
            "heroes" | "items" | "abilities" | "hero_abilities" | "patch"
        ),
        "Unknown Dota knowledge dataset"
    );
    let path = directory.join(format!("{dataset}.json"));
    let cached = tokio::fs::read(&path)
        .await
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    let age = tokio::fs::metadata(&path)
        .await
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok())
        .map(|d| d.as_secs());
    if cached.is_some() && age.is_some_and(|n| n < 86400) {
        return Ok((cached.context("cache")?, None));
    }
    let download = async {
        let mut response = client
            .get(format!(
                "https://raw.githubusercontent.com/odota/dotaconstants/master/build/{dataset}.json"
            ))
            .send()
            .await?
            .error_for_status()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            anyhow::ensure!(
                bytes.len() + chunk.len() <= 16 * 1024 * 1024,
                "Knowledge dataset too large"
            );
            bytes.extend_from_slice(&chunk);
        }
        let value: Value = serde_json::from_slice(&bytes)?;
        if tokio::fs::create_dir_all(directory).await.is_ok() {
            let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
            if tokio::fs::write(&temp, &bytes).await.is_ok() {
                let _ = tokio::fs::rename(temp, &path).await;
            }
        }
        Ok::<Value, anyhow::Error>(value)
    }
    .await;
    match download {
        Ok(value) => Ok((value, None)),
        Err(e) => {
            let value = cached.context(format!("No cache; download failed: {e}"))?;
            Ok((
                value,
                Some(format!(
                    "{dataset}: cached data may be stale; age={age:?}s; download failed"
                )),
            ))
        }
    }
}
