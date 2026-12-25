//! Read-only match tools bounded by the snapshot selected for the question.
use crate::{ai_db::AiDb, model::AiRequest};
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

pub fn definitions() -> Value {
    let spec = [
        (
            "current_state",
            "Selected snapshot for this question. In archive review this is the slider position.",
            json!({"type":"object","properties":{},"additionalProperties":false}),
        ),
        (
            "match_summary",
            "First/last observed state, outcome, recorded coverage for this match.",
            json!({"type":"object","properties":{},"additionalProperties":false}),
        ),
        (
            "state_at",
            "Nearest recorded state at or before game clock seconds (negative pregame allowed).",
            json!({"type":"object","properties":{"clock_seconds":{"type":"number"}},"required":["clock_seconds"],"additionalProperties":false}),
        ),
        (
            "match_timeline",
            "Observed stat/inventory/ability changes over a game-clock interval, bounded results with gaps/truncation explicitly marked.",
            json!({"type":"object","properties":{"from_seconds":{"type":"number"},"to_seconds":{"type":"number"}},"required":["from_seconds","to_seconds"],"additionalProperties":false}),
        ),
        (
            "find_matches",
            "List recent local recorded matches; optional hero name filter. Does not change the current conversation's match.",
            json!({"type":"object","properties":{"hero":{"type":"string"}},"additionalProperties":false}),
        ),
        (
            "lookup_entities",
            "Look up actual hero/item/ability definitions from public game constants. Returns source/cache age; not a meta/build recommendation engine.",
            json!({"type":"object","properties":{"names":{"type":"array","items":{"type":"string"},"maxItems":5}},"required":["names"],"additionalProperties":false}),
        ),
    ];
    Value::Array(spec.into_iter().map(|(name,description,parameters)|json!({"type":"function","function":{"name":name,"description":description,"parameters":parameters}})).collect())
}

pub fn compact(raw: &Value) -> Value {
    let select = |section: &str, keys: &[&str]| {
        let mut map = serde_json::Map::new();
        for key in keys {
            if let Some(v) = raw.get(section).and_then(|s| s.get(*key)) {
                map.insert((*key).into(), v.clone());
            }
        }
        Value::Object(map)
    };
    let mut seen = Vec::new();
    if let Some(map) = raw.get("minimap").and_then(Value::as_object) {
        for obj in map.values() {
            let name = obj
                .get("unitname")
                .or_else(|| obj.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if name.starts_with("npc_dota_hero_") && seen.len() < 24 {
                seen.push(json!({"name":name,"team":obj.get("team"),"x":obj.get("xpos"),"y":obj.get("ypos")}));
            }
        }
    }
    json!({"dk2b_game_version":raw["dk2b_game_version"],"map":select("map",&["matchid","clock_time","game_state","radiant_score","dire_score","win_team","paused","daytime","customgamename"]),
        "hero":select("hero",&["name","level","alive","health","max_health","mana","max_mana","respawn_seconds","buyback_cost","buyback_cooldown","stunned","silenced","hexed","smoked","aghanims_scepter","aghanims_shard"]),
        "player":select("player",&["team_name","team_slot","kills","deaths","assists","last_hits","denies","gold","gpm","xpm","net_worth"]),
        "scoreboard_slot":crate::draft::scoreboard_slot(&raw["player"]),
        "items":raw.get("items"),"owned_shop_items":raw["items"].as_object().map(|_| crate::purchase_progress::owned_items(raw).collect::<Vec<_>>()),
        "abilities":raw.get("abilities"),"draft":raw.get("draft"),"player_slot_roster":raw.get("dk2b_draft"),"buildings":raw.get("buildings"),"visible_heroes":seen,
        "limits":"Only observed GSI data. Missing enemy items, heroes, roles, events and gaps are unknown; do not invent them."})
}

fn named_kills(events: &[crate::model::HeroKill], roster: &Value) -> Vec<Value> {
    let participant =
        |slot: Option<u8>| slot.map(|s| json!({"slot":s,"hero":roster[s.to_string()]["hero"]}));
    events.iter().map(|event| json!({"clock":event.clock,"killer":participant(event.killer),"victim":participant(event.victim)})).collect()
}

fn packet(db: &rusqlite::Connection, request: &AiRequest, packet_id: Option<i64>) -> Result<Value> {
    let (id, received, clock, raw): (i64, i64, Option<f64>, String) = db.query_row(
        "SELECT id,received_at,game_clock,raw_json FROM gsi_packets_read WHERE id=?1 AND match_id=?2",
        params![packet_id,request.match_id], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))
    ).optional()?.context("No observations at this point in the match")?;
    let mut raw = serde_json::from_str(&raw)?;
    crate::draft::observe(&mut raw);
    let match_id = request.match_id.context("No selected match")?;
    let kills = crate::kill_events::kills(db, match_id, id, None, 12)?;
    let mut snapshot = json!({"match_id":request.match_id,"packet_id":id,"received_at_ms":received,
        "age_at_question_ms":request.created_at.saturating_sub(received),"clock_seconds":clock,
        "state":compact(&raw), "recent_hero_kills":named_kills(&kills, &raw["dk2b_draft"])});
    let (_, metrics) = crate::replay::trail(
        db,
        request.match_id.context("No selected match")?,
        id,
        clock,
    )?;
    metrics.add_to_context(&mut snapshot);
    Ok(snapshot)
}

pub(crate) fn teammate_facts(
    members: &[crate::team_state::TeamMember],
    clock: Option<f64>,
) -> Vec<Value> {
    use crate::overlay_coach::combat::{self, Source};
    members.iter().map(|member| {
        let state = &member.frame.state;
        let mut facts = json!({"player":member.nickname, "hero":state["hero"]["name"],
            "observed_clock":member.frame.clock, "stale":member.stale});
        if !member.stale {
            facts["vitals"] = state["hero"].clone();
            facts["economy"] = state["player"].clone();
            if let Some(position) = state.get("position") {
                facts["position"] = position.clone();
            }
            if let Some(intent) = state.get("build_intent") {
                facts["build_intent"] = intent.clone();
            }
            let proposed: Vec<_> = state["combo"].as_array().into_iter().flatten()
                .filter_map(|value| value.as_str().map(str::to_owned)).collect();
            let sequence = combat::sequence(state, &proposed);
            match sequence.source {
                Source::Selected => facts["combo"] = json!(sequence.spells),
                Source::ObservedUltimate => facts["observed_ultimate"] = json!(sequence.spells[0]),
                Source::NoPlan | Source::NoCombatCasts => {}
            }
            for key in ["metrics", "lane"] {
                if let Some(value) = state.get(key) {
                    facts[key] = value.clone();
                }
            }
            facts["items"] = state["items"].clone();
            facts["abilities"] = json!(state["abilities"].as_object().into_iter().flat_map(|a| a.values())
                .filter(|a| a["name"].is_string()).map(|ability| {
                    let mut result = json!({"name":ability["name"],"level":ability["level"],
                        "availability":crate::readiness::teammate_spell(member, ability, clock).text(crate::i18n::Language::English)});
                    if let Some(charges) = ability.get("charges") { result["charges"] = charges.clone(); }
                    if let Some(cost) = ability.get("mana_cost") { result["mana_cost"] = cost.clone(); }
                    result
                }).collect::<Vec<_>>());
        }
        facts
    }).collect()
}

#[test]
fn teammate_prompt_differentiates_selected_casts_observed_ultimate_and_missing_data() {
    use crate::team_state::{TeamFrame, TeamMember};
    let mut member = TeamMember { proximity_trend: None, endpoint_id:"peer".into(), nickname:"One".into(), stale:false,
        frame:TeamFrame::from_gsi(&json!({"map":{"matchid":"123","clock_time":30},
            "player":{"steamid":"222","team_name":"radiant"}, "hero":{"name":"npc_dota_hero_enigma"},
            "abilities":{"ability3":{"name":"enigma_black_hole","ultimate":true,"level":1,"cooldown":22}}})).unwrap() };
    let get =
        |member: &TeamMember| teammate_facts(std::slice::from_ref(member), Some(30.)).remove(0);
    let alone = get(&member);
    assert_eq!(alone["observed_ultimate"], "enigma_black_hole");
    assert!(alone.get("combo").is_none());
    member.frame.state["combo"] = json!([
        "enigma_midnight_pulse",
        "enigma_event_horizon",
        "enigma_black_hole"
    ]);
    let selected = get(&member);
    assert_eq!(
        selected["combo"],
        json!(["enigma_midnight_pulse", "enigma_black_hole"])
    );
    assert!(selected.get("observed_ultimate").is_none());
    member.frame.state["combo"] = json!(["weaver_time_lapse", "weaver_geminate_attack"]);
    let filtered = get(&member);
    assert!(filtered.get("combo").is_none() && filtered.get("observed_ultimate").is_none());
    member.stale = true;
    assert!(get(&member).get("abilities").is_none());
}

pub fn local(db: &AiDb, request: &AiRequest, name: &str, args: &Value) -> Result<Value> {
    let connection = db.connect()?;
    // Older saved requests can point history_end_packet_id at the match end.
    let end = request.anchor_packet_id;
    match name {
        "current_state" => {
            let mut snapshot = packet(&connection, request, request.anchor_packet_id)?;
            let party: Option<String> = connection
                .query_row(
                    "SELECT teammates FROM ai_question_team WHERE request_id=?1",
                    [&request.id],
                    |r| r.get(0),
                )
                .optional()?;
            let members: Vec<_> = serde_json::from_str(party.as_deref().unwrap_or("[]"))?;
            snapshot["teammates"] = json!(teammate_facts(&members, request.anchor_clock));
            if request.history_end_packet_id.is_some() {
                snapshot["requested_clock_seconds"] = json!(request.requested_clock);
                snapshot["archive_end_packet_id"] = json!(end);
            }
            Ok(snapshot)
        }
        "state_at" => {
            let clock = args["clock_seconds"]
                .as_f64()
                .context("clock_seconds is required")?;
            anyhow::ensure!(clock.is_finite(), "Invalid clock");
            let id = connection.query_row("SELECT id FROM gsi_packets WHERE match_id=?1 AND id<=?2 AND game_clock<=?3 ORDER BY game_clock DESC,id DESC LIMIT 1",
                params![request.match_id,end,clock], |r|r.get(0)).optional()?;
            let mut snapshot = packet(&connection, request, id)?;
            let known_at: i64 = connection
                .query_row(
                    "SELECT known_at_ms FROM ai_question_team WHERE request_id=?1",
                    [&request.id],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(request.created_at);
            if let Some(id) = request.match_id {
                let observed = snapshot["clock_seconds"].as_f64();
                let received = snapshot["received_at_ms"].as_i64().unwrap_or(known_at);
                let members = crate::team_state::history_known_at(
                    &connection,
                    id,
                    observed,
                    known_at.min(received),
                )?;
                snapshot["teammates"] = json!(teammate_facts(&members, observed));
            }
            Ok(snapshot)
        }
        "match_summary" => {
            let mut summary:Value=connection.query_row("SELECT dota_match_id,hero,mode,result,first_seen,last_seen,packets FROM matches WHERE id=?1",[request.match_id],|r|Ok(json!({"dota_match_id":r.get::<_,String>(0)?,"hero":r.get::<_,String>(1)?,"mode":r.get::<_,String>(2)?,"result":r.get::<_,String>(3)?,"first_seen_ms":r.get::<_,i64>(4)?,"last_seen_ms":r.get::<_,i64>(5)?,"packets":r.get::<_,i64>(6)?})))?;
            let pinned = packet(&connection, request, end)?;
            // matches.result is mutable. Historical/live retries must not inherit a winner
            // learned in packets beyond their original recording boundary.
            if connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM gsi_packets WHERE match_id=?1 AND id>?2)",
                params![request.match_id, end],
                |r| r.get::<_, bool>(0),
            )? {
                let team = pinned
                    .pointer("/state/player/team_name")
                    .and_then(Value::as_str);
                let winner = pinned
                    .pointer("/state/map/win_team")
                    .and_then(Value::as_str);
                summary["result"] = json!(match (team, winner) {
                    (Some(team @ ("radiant" | "dire")), Some(winner @ ("radiant" | "dire"))) =>
                        if team == winner {
                            "Win"
                        } else {
                            "Loss"
                        },
                    _ => "Unknown",
                });
            }
            summary["hero"] = pinned["state"]["hero"]["name"].clone();
            summary["last_seen_ms"] = pinned["received_at_ms"].clone();
            let coverage:(i64,Option<f64>,Option<f64>,i64,i64)=connection.query_row("SELECT COUNT(*),MIN(game_clock),MAX(game_clock),COUNT(DISTINCT session_id),COUNT(CASE WHEN id<=?3 THEN 1 END) FROM gsi_packets WHERE match_id=?1 AND id<=?2",params![request.match_id,end,request.anchor_packet_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
            summary["packets"] = json!(coverage.0);
            Ok(
                json!({"match":summary,"anchor_packet_id":request.anchor_packet_id,"anchor_clock_seconds":request.anchor_clock,"observed_packets_at_anchor":coverage.4,"first_clock":coverage.1,"last_clock":coverage.2,"capture_intervals":coverage.3,"latest_at_question":pinned}),
            )
        }
        "find_matches" => {
            let filter = args
                .get("hero")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            // Other games are discovery metadata. For this game use the same observation
            // boundary as the other tools, including retries after the match has ended.
            let mut stmt = connection.prepare(
                "WITH visible AS (
                    SELECT id,dota_match_id,hero,mode,result,first_seen,last_seen
                    FROM matches WHERE id IS NOT ?2 AND last_seen<=coalesce((SELECT received_at FROM gsi_packets_read WHERE id=?3),?4)
                    UNION ALL
                    SELECT m.id,m.dota_match_id,COALESCE(json_extract(p.raw_json,'$.hero.name'),''),m.mode,
                        CASE
                            WHEN NOT EXISTS (SELECT 1 FROM gsi_packets_read WHERE match_id=m.id AND id>?3) THEN m.result
                            WHEN json_extract(p.raw_json,'$.map.win_team') IN ('radiant','dire')
                                 AND json_extract(p.raw_json,'$.player.team_name') IN ('radiant','dire')
                            THEN CASE WHEN json_extract(p.raw_json,'$.map.win_team')=json_extract(p.raw_json,'$.player.team_name')
                                      THEN 'Win' ELSE 'Loss' END
                            ELSE 'Unknown' END,
                        m.first_seen,p.received_at
                    FROM matches m JOIN gsi_packets_read p ON p.id=?3 AND p.match_id=m.id WHERE m.id=?2
                )
                SELECT * FROM visible WHERE instr(lower(hero),?1)>0 ORDER BY last_seen DESC LIMIT 30",
            )?;
            let values = stmt.query_map(params![filter.replace(' ',"_"), request.match_id, end, request.created_at], |r| Ok(json!({
                "id":r.get::<_,i64>(0)?, "dota_match_id":r.get::<_,String>(1)?, "hero":r.get::<_,String>(2)?,
                "mode":r.get::<_,String>(3)?, "result":r.get::<_,String>(4)?, "first_seen_ms":r.get::<_,i64>(5)?,"last_seen_ms":r.get::<_,i64>(6)?
            })))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(json!({"matches":values,"limit":30,"conversation_match_id":request.match_id}))
        }
        "match_timeline" => {
            let from = args["from_seconds"]
                .as_f64()
                .context("from_seconds required")?;
            let to = args["to_seconds"].as_f64().context("to_seconds required")?;
            anyhow::ensure!(
                from.is_finite() && to.is_finite() && from <= to,
                "Invalid clock interval"
            );
            let count:i64=connection.query_row("SELECT COUNT(*) FROM gsi_packets WHERE match_id=?1 AND id<=?2 AND game_clock BETWEEN ?3 AND ?4",params![request.match_id,end,from,to],|r|r.get(0))?;
            let mut stmt=connection.prepare("SELECT id,received_at,game_clock,json_object('hero',json_extract(raw_json,'$.hero'),'player',json_extract(raw_json,'$.player'),'items',json_extract(raw_json,'$.items'),'abilities',json_extract(raw_json,'$.abilities')) FROM gsi_packets_read WHERE match_id=?1 AND id<=?2 AND game_clock BETWEEN ?3 AND ?4 ORDER BY id DESC LIMIT 1000")?;
            let mut rows = stmt
                .query_map(params![request.match_id, end, from, to], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, Option<f64>>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows.reverse();
            let mut events = Vec::new();
            let mut samples = Vec::new();
            let mut last_bucket = None;
            let mut previous: Option<(i64, Value)> = None;
            for (id, received, clock, raw) in rows {
                let v: Value = serde_json::from_str(&raw)?;
                let bucket = clock.map(|c| (c / 30.0).floor() as i64);
                if bucket != last_bucket && samples.len() < 40 {
                    samples.push(json!({"clock":clock,"gold":v.pointer("/player/gold"),"gpm":v.pointer("/player/gpm"),"xpm":v.pointer("/player/xpm"),"last_hits":v.pointer("/player/last_hits")}));
                    last_bucket = bucket;
                }
                if let Some((before, old)) = &previous {
                    if received - before > 20000 {
                        events.push(json!({"clock":clock,"kind":"observation_gap","gap_ms":received-before}));
                    }
                    for path in [
                        "/player/kills",
                        "/player/deaths",
                        "/player/assists",
                        "/hero/level",
                    ] {
                        if old.pointer(path) != v.pointer(path) {
                            events.push(json!({"packet_id":id,"clock":clock,"field":path,"before":old.pointer(path),"after":v.pointer(path)}));
                        }
                    }
                    for section in ["items", "abilities"] {
                        let before = loadout_signature(old, section);
                        let after = loadout_signature(&v, section);
                        if before != after {
                            events.push(json!({"packet_id":id,"clock":clock,"field":section,"before":before,"after":after}));
                        }
                    }
                }
                previous = Some((received, v));
            }
            let events_count = events.len();
            if events.len() > 60 {
                events.drain(..events.len() - 60);
            }
            let pinned = packet(&connection, request, end)?;
            let kills = crate::kill_events::kills(
                &connection,
                request.match_id.context("Missing match")?,
                end.context("Missing packet")?,
                Some((from, to)),
                61,
            )?;
            let hero_kills = named_kills(
                &kills[..kills.len().min(60)],
                &pinned["state"]["player_slot_roster"],
            );
            Ok(
                json!({"match_id":request.match_id,"requested_clock_range":[from,to],"matching_packets":count,"scanned_latest_packets":count.min(1000),"truncated":count>1000||events_count>60||kills.len()>60,"events":events,"hero_kills":hero_kills,"economy_samples":samples,"limits":"Only observed changes; inventory change is not necessarily a purchase. Missing interval data is unknown. Cooldown ticks are not treated as inventory/skill changes. Narrow the interval when truncated."}),
            )
        }
        _ => anyhow::bail!("Unknown local tool: {name}"),
    }
}

fn loadout_signature(raw: &Value, section: &str) -> Value {
    let mut result = serde_json::Map::new();
    if let Some(map) = raw.get(section).and_then(Value::as_object) {
        for (slot, value) in map {
            let value = if section == "items" {
                json!({"name":value.get("name"),"charges":value.get("charges")})
            } else {
                json!({"name":value.get("name"),"level":value.get("level")})
            };
            result.insert(slot.clone(), value);
        }
    }
    Value::Object(result)
}

/// Initial prompt only; full observed state remains available through typed tools and SQLite.
pub fn prompt_snapshot(context: &Value, live: bool) -> Value {
    if !live {
        return context.clone();
    }
    let state = &context["state"];
    let mut items = serde_json::Map::new();
    if let Some(slots) = state["items"].as_object() {
        for (slot, item) in slots.iter().take(20) {
            items.insert(
                slot.clone(),
                json!({"name":item["name"],"charges":item["charges"],"cooldown":item["cooldown"]}),
            );
        }
    }
    let mut prompt = json!({"match_id":context["match_id"],"clock_seconds":context["clock_seconds"],"teammates":context["teammates"],"recent_hero_kills":context["recent_hero_kills"],"state":{
        "hero":state["hero"],"player":state["player"],"map":state["map"],"items":items,"owned_shop_items":state["owned_shop_items"],
        "visible_heroes":state["visible_heroes"].as_array().map(|a|a.iter().take(10).map(|v|json!({"name":v["name"],"team":v["team"]})).collect::<Vec<_>>()),
        "limits":"Observed data only. Roles and unobserved enemies unknown. Full abilities, draft, buildings and history available through tools; do not mention irrelevant spells."
    }});
    if let Some(metrics) = context.get("metrics") {
        prompt["metrics"] = metrics.clone();
    }
    prompt
}
