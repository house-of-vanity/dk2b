use crate::{model::GraphSample, store::Store};
use anyhow::Result;
use rusqlite::params;
use serde_json::Value;
fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|v| v.is_finite() && *v >= 0.)
}
fn total(raw: &Value, side: &str) -> Option<f64> {
    let team = raw["player"][side].as_object()?;
    let mut slots = [None; 5];
    let name = if side == "team2" { "radiant" } else { "dire" };
    for p in team.values() {
        if p["team_name"].as_str().is_some_and(|t| t != name) {
            continue;
        }
        let i = crate::draft::player_slot(p, Some(name)).map(|i| (i % 5) as usize)?;
        if slots[i].is_some() {
            return None;
        }
        slots[i] = number(&p["net_worth"]);
    }
    slots.into_iter().try_fold(0., |sum, v| Some(sum + v?))
}
// At the horn Dota reports cumulative income divided by near-zero elapsed
// match time. The raw rate is not useful until enough game time has elapsed.
const RATE_START: f64 = 30.;
pub(crate) fn sample(clock: f64, raw: &Value) -> GraphSample {
    let radiant_net_worth = total(raw, "team2");
    let dire_net_worth = total(raw, "team3");
    let radiant_kills = number(&raw["map"]["radiant_score"]);
    let dire_kills = number(&raw["map"]["dire_score"]);
    GraphSample {
        clock,
        gpm: (clock >= RATE_START)
            .then(|| number(&raw["player"]["gpm"]))
            .flatten(),
        xpm: (clock >= RATE_START)
            .then(|| number(&raw["player"]["xpm"]))
            .flatten(),
        gold: number(&raw["player"]["gold"]).or_else(|| {
            Some(
                number(&raw["player"]["gold_reliable"])?
                    + number(&raw["player"]["gold_unreliable"])?,
            )
        }),
        radiant_net_worth,
        dire_net_worth,
        radiant_kills,
        dire_kills,
        team_gold_lead: radiant_net_worth.zip(dire_net_worth).map(|(a, b)| a - b),
        kill_lead: radiant_kills.zip(dire_kills).map(|(a, b)| a - b),
    }
}
impl Store {
    pub(crate) fn graphs(&self, id: i64) -> Result<Vec<GraphSample>> {
        let (first, last): (Option<f64>, Option<f64>) = self.db.query_row(
            "SELECT MIN(game_clock),MAX(game_clock) FROM gsi_packets WHERE match_id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let Some((first, last)) = first.zip(last) else {
            return Ok(vec![]);
        };
        let step = ((last - first) / 180.).ceil().max(15.);
        let bucket = (last / step).floor() as i64;
        if let Some((cached_id, cached_bucket, cached_step, cached)) =
            self.graph_cache.borrow().as_ref()
        {
            if *cached_id == id && *cached_bucket == bucket && *cached_step == step {
                let mut points = cached.clone();
                // The heavy grouped query runs on bucket changes only. A cheap
                // indexed latest row keeps live ends and final archives current.
                let (time,raw):(f64,String)=self.db.query_row("SELECT game_clock,json_object('player',json_extract(raw_json,'$.player'),'map',json_extract(raw_json,'$.map')) FROM gsi_packets WHERE match_id=?1 AND game_clock IS NOT NULL ORDER BY game_clock DESC,id DESC LIMIT 1",[id],|r|Ok((r.get(0)?,r.get(1)?)))?;
                let latest = sample(time, &serde_json::from_str::<Value>(&raw)?);
                if points.last().is_some_and(|p| {
                    ((time - first) / step).floor() == ((p.clock - first) / step).floor()
                }) {
                    points.pop();
                }
                points.push(latest);
                return Ok(points);
            }
        }
        let mut query=self.db.prepare_cached("SELECT p.game_clock,json_object('player',json_extract(p.raw_json,'$.player'),'map',json_extract(p.raw_json,'$.map')) FROM gsi_packets p JOIN (SELECT MAX(id) AS id FROM gsi_packets WHERE match_id=?1 AND game_clock IS NOT NULL GROUP BY CAST((game_clock-?2)/?3 AS INTEGER)) b ON p.id=b.id ORDER BY p.game_clock")?;
        let mut rows = query.query(params![id, first, step])?;
        let mut points = Vec::new();
        while let Some(row) = rows.next()? {
            let time: f64 = row.get(0)?;
            let raw = serde_json::from_str::<Value>(row.get_ref(1)?.as_str()?)?;
            points.push(sample(time, &raw));
        }
        *self.graph_cache.borrow_mut() = Some((id, bucket, step, points.clone()));
        Ok(points)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn early_rate_artifact_is_not_plotted_but_gold_is_preserved() {
        let raw =
            json!({"player":{"gpm":17559,"xpm":10172,"gold_reliable":500,"gold_unreliable":182}});
        for clock in [-10., 0., 1., 15., 29.] {
            let p = sample(clock, &raw);
            assert_eq!(p.gpm, None);
            assert_eq!(p.xpm, None);
            assert_eq!(p.gold, Some(682.));
        }
        let p = sample(30., &json!({"player":{"gpm":495,"xpm":257,"gold":862}}));
        assert_eq!(p.gpm, Some(495.));
        assert_eq!(p.xpm, Some(257.));
        assert_eq!(p.gold, Some(862.));
    }
    #[test]
    fn team_gold_requires_all_ten_observed_net_worth_values() {
        let mut raw =
            json!({"player":{"gpm":400,"gold":123},"map":{"radiant_score":5,"dire_score":9}});
        assert_eq!(sample(10., &raw).team_gold_lead, None);
        assert_eq!(sample(10., &raw).kill_lead, Some(-4.));
        for (team, key, gold) in [("radiant", "team2", 200), ("dire", "team3", 100)] {
            for i in 0..5 {
                raw["player"][key][format!("player{i}")] =
                    json!({"team_slot":i,"team_name":team,"net_worth":gold});
            }
        }
        assert_eq!(sample(10., &raw).team_gold_lead, Some(500.));
        raw["player"]["team2"]["player4"]["net_worth"] = Value::Null;
        assert_eq!(sample(10., &raw).team_gold_lead, None);
    }
}
