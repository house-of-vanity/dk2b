use crate::db;
use anyhow::{Context as _, Result, ensure};
use dk2b_report_types::{Packet, Report};
use serde_json::{Map, Value, json};
use sqlx::{PgPool, Row};

pub(super) fn short(s: &str, characters: usize) -> String {
    s.chars().take(characters).collect()
}

pub(super) fn bounded_result(v: Value) -> Value {
    if v.to_string().len() <= 40_000 {
        v
    } else {
        json!({"error":"Result too large. Narrow the time window or ask for fewer observations."})
    }
}

pub(super) fn tools() -> Value {
    let empty = json!({"type":"object","properties":{},"additionalProperties":false});
    let clock = json!({"type":"object","properties":{"clock_seconds":{"type":"number"}},"required":["clock_seconds"],"additionalProperties":false});
    let range = json!({"type":"object","properties":{"from_seconds":{"type":"number"},"to_seconds":{"type":"number"}},
        "required":["from_seconds","to_seconds"],"additionalProperties":false});
    let names = json!({"type":"object","properties":{"names":{"type":"array","items":{"type":"string"},"maxItems":5}},
        "required":["names"],"additionalProperties":false});
    let offset = json!({"type":"object","properties":{"offset":{"type":"integer","minimum":0}},"additionalProperties":false});
    let descriptions = [
        (
            "current_state",
            "Selected snapshot including the actual purchases shown and teammates.",
            empty.clone(),
        ),
        (
            "state_at",
            "Recorded snapshot at or before a given match second. Can inspect other times in this report.",
            clock,
        ),
        (
            "match_summary",
            "Outcome and coverage of this recording.",
            empty.clone(),
        ),
        (
            "match_timeline",
            "Inventory, economy, and recorded combat markers in a clock interval.",
            range,
        ),
        (
            "recorded_plan",
            "Original build intent, recommendations and alternatives at the selected packet.",
            empty.clone(),
        ),
        (
            "teammates",
            "Allied agent observations available at the selected time, including freshness.",
            empty,
        ),
        (
            "player_chat",
            "Optional original conversation from this match, eight turns per page.",
            offset,
        ),
        (
            "lookup_entities",
            "Look up Dota definitions for up to five English item, hero or spell names.",
            names,
        ),
    ];
    Value::Array(
        descriptions
            .into_iter()
            .map(|(name, description, parameters)| {
                json!({"type":"function",
        "function":{"name":name,"description":description,"parameters":parameters}})
            })
            .collect(),
    )
}

fn fields(raw: &Value, keys: &[&str]) -> Value {
    let mut out = Map::new();
    for &key in keys {
        if let Some(value) = raw.get(key) {
            match value {
                Value::String(s) => {
                    out.insert(key.into(), json!(short(s, 180)));
                }
                Value::Bool(_) | Value::Number(_) => {
                    out.insert(key.into(), value.clone());
                }
                _ => {}
            }
        }
    }
    out.into()
}

fn slots(v: &Value, keys: &[&str]) -> Value {
    let Some(object) = v.as_object() else {
        return Value::Null;
    };
    Value::Object(
        object
            .iter()
            .filter(|(_, v)| {
                v["name"]
                    .as_str()
                    .is_some_and(|n| !n.is_empty() && n != "empty")
            })
            .take(24)
            .map(|(slot, v)| (short(slot, 30), fields(v, keys)))
            .collect(),
    )
}

fn state(raw: &Value) -> Value {
    let heroes: Vec<_> = raw["minimap"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter(|v| {
            v["unitname"]
                .as_str()
                .or_else(|| v["name"].as_str())
                .is_some_and(|n| n.starts_with("npc_dota_hero_"))
        })
        .take(24)
        .map(|v| {
            fields(
                v,
                &["unitname", "name", "team", "team_name", "xpos", "ypos"],
            )
        })
        .collect();
    json!({
        "map":fields(&raw["map"],&["name","clock_time","game_state","radiant_score","dire_score","paused","game_mode"]),
        "hero":fields(&raw["hero"],&["name","level","xpos","ypos","alive","health","max_health","mana","max_mana",
            "mana_regen","health_regen","respawn_seconds","buyback_cost","buyback_cooldown","stunned","silenced","disarmed"]),
        "player":fields(&raw["player"],&["team_name","kills","deaths","assists","gold","gpm","xpm","last_hits","denies","net_worth"]),
        "abilities":slots(&raw["abilities"],&["name","level","can_cast","mana_can_cast","mana_cost","cooldown","charges","passive"]),
        "items":slots(&raw["items"],&["name","cooldown","charges"]),
        "draft":bounded_result(raw["draft"].clone()),
        "visible_heroes":heroes,
    })
}

pub(super) struct Context<'a> {
    db: &'a PgPool,
    pub report: Report,
    anchor: Packet,
    requested: Option<f64>,
}

impl<'a> Context<'a> {
    pub async fn load(
        pool: &'a PgPool,
        id: &str,
        packet_id: i64,
        requested: Option<f64>,
    ) -> Result<Self> {
        let report = db::metadata(pool, id).await?.context("Report not found")?;
        let anchor = db::packet(pool, id, packet_id)
            .await?
            .context("Selected packet not found")?;
        Ok(Self {
            db: pool,
            report,
            anchor,
            requested,
        })
    }

    fn plan(&self, p: &Packet, clock: Option<f64>) -> Value {
        self.report
            .plan_at(p.id, clock.or(p.clock))
            .cloned()
            .unwrap_or(Value::Null)
    }

    async fn peers(&self, p: &Packet, clock: Option<f64>) -> Result<Value> {
        let peers = db::peers_at(self.db, &self.report.id, p, clock).await?;
        Ok(Value::Array(peers.into_iter().take(5).map(|p| {
            let mut v = json!({"nickname":short(&p.nickname,64),"hero":p.state["hero"]["name"],
                "observed_clock":p.observed_clock,"stale":p.stale});
            if !p.stale {v["state"]=state(&p.state);v["intent"]=p.state["build_intent"].clone();}
            v
        }).collect()))
    }

    async fn snapshot(&self, p: &Packet, clock: Option<f64>) -> Result<Value> {
        let plan = self.plan(p, clock);
        let concise = if plan.is_object() {
            json!({"hero":plan["hero"],"selected_intent":plan["selected_intent"],"purchases":plan["purchases"],
                "combo":plan["combo"],"generating":plan["generating"]})
        } else {
            Value::Null
        };
        Ok(
            json!({"packet_id":p.id,"requested_clock":clock,"clock_seconds":p.clock,"state":state(&p.state()?),
            "teammates":self.peers(p,clock).await?, "recorded_plan": bounded_result(concise)}),
        )
    }

    pub async fn selected(&self) -> Result<Value> {
        self.snapshot(&self.anchor, self.requested).await
    }

    pub async fn call(
        &self,
        name: &str,
        args: &Value,
        _workdir: &std::path::Path,
    ) -> Result<Value> {
        let rid = &self.report.id;
        ensure!(args.is_object(), "Arguments must be a JSON object");
        match name {
            "current_state" => self.selected().await,
            "teammates" => self.peers(&self.anchor, self.requested).await,
            "recorded_plan" => Ok(self.plan(&self.anchor, self.requested)),
            "state_at" => {
                let clock = number(args, "clock_seconds")?;
                let pid: i64 = sqlx::query_scalar(
                    "SELECT id FROM dk2b_report_packets WHERE report_id=$1 AND clock<=$2
                    ORDER BY clock DESC,id DESC LIMIT 1",
                )
                .bind(rid)
                .bind(clock)
                .fetch_optional(self.db)
                .await?
                .context("No packet at or before that clock")?;
                let p = db::packet(self.db, rid, pid)
                    .await?
                    .context("Packet no longer available")?;
                self.snapshot(&p, Some(clock)).await
            }
            "match_summary" => {
                let (count, min, max): (i64, Option<f64>, Option<f64>) = sqlx::query_as(
                    "SELECT count(*),min(clock),max(clock)
                    FROM dk2b_report_packets WHERE report_id=$1",
                )
                .bind(rid)
                .fetch_one(self.db)
                .await?;
                Ok(
                    json!({"summary":self.report.summary,"packet_count":count,"from_seconds":min,"to_seconds":max,
                    "report_clock":self.report.cursor,"analysis_packet":self.anchor.id}),
                )
            }
            "player_chat" => {
                let offset = args["offset"].as_u64().unwrap_or_default() as usize;
                Ok(match &self.report.chat {
                    None => json!({"included":false}),
                    Some(chat) => {
                        json!({"included":true,"count":chat.len(),"offset":offset,"turns":chat.iter().skip(offset).take(8)
                        .map(|t|json!({"question":short(&t.question,700),"answer":short(&t.answer,1600),
                            "clock":t.clock,"packet":t.packet_id,"status":t.status})).collect::<Vec<_>>()})
                    }
                })
            }
            "match_timeline" => {
                self.timeline(number(args, "from_seconds")?, number(args, "to_seconds")?)
                    .await
            }
            "lookup_entities" => {
                let names: Vec<String> = serde_json::from_value(args["names"].clone())?;
                let bundle = self
                    .report
                    .reference
                    .as_ref()
                    .and_then(|v| {
                        serde_json::from_value::<dk2b_dota_assets::reference::Bundle>(v.clone())
                            .ok()
                    })
                    .filter(|b| b.valid());
                Ok(bundle.map(|b|b.lookup(&names)).unwrap_or_else(||json!({"error":"Legacy report has no pinned game reference. Do not substitute today's game mechanics."})))
            }
            _ => anyhow::bail!("Unknown report tool: {name}"),
        }
    }

    async fn timeline(&self, from: f64, to: f64) -> Result<Value> {
        ensure!(from <= to, "Interval must be ordered");
        // Rank lightweight metadata first. Only twelve evenly distributed observations
        // have to load any raw JSON, even for a 10,000-packet match.
        let rows=sqlx::query("WITH ranked AS (SELECT id,clock,ntile(12) OVER (ORDER BY clock,id) AS bucket,
            count(*) OVER () AS total FROM dk2b_report_packets WHERE report_id=$1 AND clock BETWEEN $2 AND $3),
            samples AS (SELECT DISTINCT ON (bucket) * FROM ranked ORDER BY bucket,clock,id)
            SELECT s.id,s.clock,s.total,p.raw::text AS raw,p.raw_gzip,p.block_slot,b.codec,b.data AS block_data FROM samples s
            JOIN dk2b_report_packets p ON p.report_id=$1 AND p.id=s.id LEFT JOIN dk2b_report_blocks b ON b.report_id=p.report_id AND b.block_no=p.block_no ORDER BY s.clock,s.id")
            .bind(&self.report.id).bind(from).bind(to).fetch_all(self.db).await?;
        let count = rows.first().map_or(0, |r| r.get::<i64, _>("total"));
        let samples = tokio::task::spawn_blocking(move || rows.into_iter().map(|r| {
            let raw = crate::db::decode_packet_row(&r)?;
            let raw: Value = serde_json::from_str(raw.get())?;
            Ok::<_, anyhow::Error>(json!({"packet_id":r.get::<i64,_>("id"),"clock":r.get::<f64,_>("clock"),
                "player":fields(&raw["player"],&["kills","deaths","assists","gold","gpm","xpm","last_hits"]),
                "items":slots(&raw["items"],&["name"])}))
        }).collect::<Result<Vec<_>>>()).await??;
        let events: Vec<_> = self.report.timeline["events"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| {
                e["clock"]
                    .as_f64()
                    .is_some_and(|v| (from..=to).contains(&v))
            })
            .collect();
        let tavern: Vec<_> = self.report.timeline["tavern"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| {
                e["start"]
                    .as_f64()
                    .zip(e["end"].as_f64())
                    .is_some_and(|(a, b)| a <= to && b >= from)
            })
            .collect();
        Ok(
            json!({"from":from,"to":to,"packets":count,"sampled":count>samples.len() as i64,"samples":samples,
            "combat_events":events.iter().take(60).collect::<Vec<_>>(),"tavern":tavern.iter().take(60).collect::<Vec<_>>(),
            "truncated_events":events.len()>60 || tavern.len()>60}),
        )
    }
}

fn number(args: &Value, key: &str) -> Result<f64> {
    args[key]
        .as_f64()
        .filter(|n| n.is_finite())
        .with_context(|| format!("Missing finite {key}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_distinguishes_inventory_from_stash_and_keeps_only_seen_heroes() {
        let value = state(
            &json!({"auth":{"token":"secret"},"items":{"slot1":{"name":"item_blink"},"stash2":{"name":"item_recipe_orchid"},
            "slot2":{"name":"empty"}},"minimap":{"tower":{"name":"npc_tower"},"hero":{"unitname":"npc_dota_hero_riki","team":3}}}),
        );
        assert!(value.get("auth").is_none());
        assert_eq!(value["items"]["slot1"]["name"], "item_blink");
        assert!(value["items"].get("slot2").is_none());
        assert_eq!(value["items"]["stash2"]["name"], "item_recipe_orchid");
        assert_eq!(value["visible_heroes"].as_array().unwrap().len(), 1);
        assert!(
            tools()
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t["function"]["parameters"]["additionalProperties"] == false)
        );
    }
}
