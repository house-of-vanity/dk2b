use dota_review::vision_actions::{VisionActions, Ward};
use source2_demo::{prelude::*, proto::CDotaUserMsgSpectatorPlayerUnitOrders};
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct Capture {
    data: VisionActions,
    active: HashMap<u32, usize>,
    orders_seen: HashMap<u8, (i32, i32)>,
    controller_slots: HashMap<u8, u8>,
    deaths: Vec<(bool, f64, f64, f64, String)>,
}
fn n(e: &Entity, k: &str) -> Option<f64> {
    match e.get_property(k).ok()? {
        FieldValue::Float(x) => Some(*x as f64),
        FieldValue::Signed32(x) => Some(*x as f64),
        FieldValue::Unsigned32(x) => Some(*x as f64),
        FieldValue::Signed16(x) => Some(*x as f64),
        FieldValue::Unsigned16(x) => Some(*x as f64),
        FieldValue::Signed8(x) => Some(*x as f64),
        FieldValue::Unsigned8(x) => Some(*x as f64),
        _ => None,
    }
}
fn player_id(e: &Entity) -> Option<u8> {
    n(e, "m_nPlayerID")
        .or_else(|| n(e, "m_iPlayerID"))
        .filter(|v| *v >= 0. && *v < 24.)
        .map(|v| v as u8)
}
fn controller_slot(ctx: &Context, e: &Entity) -> Option<u8> {
    if e.class().name() != "CDOTAPlayerController" {
        return None;
    }
    let FieldValue::String(name) = e.get_property("m_iszPlayerName").ok()? else {
        return None;
    };
    if name.is_empty() {
        return None;
    }
    let pr = ctx
        .entities()
        .get_by_class_name("CDOTA_PlayerResource")
        .ok()?;
    let mut matches=(0..24u8).filter(|id| matches!(pr.get_property(&format!("m_vecPlayerData.{id:04}.m_iszPlayerName")), Ok(FieldValue::String(s)) if s==name) && n(pr,&format!("m_vecPlayerData.{id:04}.m_iPlayerTeam")).is_some_and(|t|t==2.||t==3.));
    let id = matches.next()?;
    matches.next().is_none().then_some(id)
}
fn coord(e: &Entity, axis: &str) -> Option<f64> {
    let prefix = "CBodyComponent.m_skeletonInstance.m_vecOrigin";
    let val = (n(e, &format!("{prefix}.m_cell{axis}"))? - 128.) * 128.
        + n(e, &format!("{prefix}.m_vec{axis}"))?;
    val.is_finite().then_some(val)
}
impl Capture {
    pub fn refresh(&mut self, ctx: &Context, clock: f64) {
        self.data.duration = self.data.duration.max(clock);
        let Ok(pr) = ctx.entities().get_by_class_name("CDOTA_PlayerResource") else {
            return;
        };
        for id in 0..24u8 {
            let Some(team) = n(pr, &format!("m_vecPlayerData.{id:04}.m_iPlayerTeam"))
                .filter(|v| *v == 2. || *v == 3.)
            else {
                continue;
            };
            let p = self.data.players.entry(id).or_default();
            p.team = Some(team as u8);
            if let Some(hero) = n(
                pr,
                &format!("m_vecPlayerTeamData.{id:04}.m_nSelectedHeroID"),
            )
            .filter(|v| *v > 0.)
            .and_then(|v| dota_review::hero_identity::hero_by_id(&serde_json::json!(v as u64)))
            {
                p.hero = Some(hero.into());
            }
        }
    }
    pub fn order(&mut self, ctx: &Context, kind: EDotaUserMessages, payload: &[u8], clock: f64) {
        if kind != EDotaUserMessages::DotaUmSpectatorPlayerUnitOrders {
            return;
        }
        let Ok(msg) = CDotaUserMsgSpectatorPlayerUnitOrders::decode(payload) else {
            return;
        };
        let Some(order) = msg.order_type.filter(|v| *v > 0) else {
            return;
        };
        let Some(e) = msg
            .entindex
            .filter(|v| *v >= 0)
            .and_then(|v| ctx.entities().get_by_index(v as usize).ok())
        else {
            return;
        };
        let Some(raw_id) = player_id(e) else { return };
        let Some(id) = self
            .controller_slots
            .get(&raw_id)
            .copied()
            .or_else(|| controller_slot(ctx, e))
        else {
            return;
        };
        self.controller_slots.insert(raw_id, id);
        if clock < 0. {
            return;
        }
        if let Some(seq) = msg.sequence_number {
            let key = (seq, order);
            if self.orders_seen.insert(id, key) == Some(key) {
                return;
            }
        }
        let p = self.data.players.entry(id).or_default();
        *p.orders.entry(order).or_default() += 1;
        *p.bins.entry((clock / 60.).floor() as i32).or_default() += 1;
    }
    pub fn entity(&mut self, ctx: &Context, event: EntityEvents, e: &Entity, clock: f64) {
        let class = e.class().name();
        if !matches!(
            class,
            "CDOTA_NPC_Observer_Ward" | "CDOTA_NPC_Observer_Ward_TrueSight"
        ) {
            return;
        }
        let handle = e.handle();
        if event == EntityEvents::Deleted {
            if let Some(i) = self.active.get(&handle).copied() {
                self.data.wards[i].removed = Some(clock);
            }
            return;
        }
        if let Some(&i) = self.active.get(&handle) {
            self.data.wards[i].removed = None;
            return;
        }
        let Some(team) = n(e, "m_iTeamNum").filter(|v| *v == 2. || *v == 3.) else {
            return;
        };
        let Some(x) = coord(e, "X") else { return };
        let Some(y) = coord(e, "Y") else { return };
        let owner = n(e, "m_nPlayerOwnerID")
            .filter(|v| *v >= 0. && *v < 24.)
            .map(|v| v as u8)
            .or_else(|| player_id(e))
            .or_else(|| {
                n(e, "m_hOwnerEntity")
                    .and_then(|h| ctx.entities().get_by_handle(h as usize).ok())
                    .and_then(player_id)
            });
        self.active.insert(handle, self.data.wards.len());
        self.data.wards.push(Ward {
            sentry: class.contains("Sentry") || class.contains("TrueSight"),
            team: team as u8,
            owner,
            x,
            y,
            placed: clock,
            removed: None,
            killer: None,
        });
    }
    pub fn death(&mut self, clock: f64, entry: &CombatLogEntry) {
        if entry.r#type() != source2_demo::proto::DotaCombatlogTypes::DotaCombatlogDeath {
            return;
        }
        let Ok(target) = entry.target_name() else {
            return;
        };
        let sentry = match target {
            "npc_dota_observer_wards" => false,
            "npc_dota_sentry_wards" => true,
            _ => return,
        };
        if entry.is_attacker_illusion().unwrap_or(false) {
            return;
        }
        let Some(killer) = entry
            .attacker_name()
            .ok()
            .and_then(dota_review::hero_identity::hero)
        else {
            return;
        };
        let Some((x, y)) = entry
            .location_x()
            .ok()
            .zip(entry.location_y().ok())
            .filter(|(x, y)| x.is_finite() && y.is_finite())
        else {
            return;
        };
        self.deaths
            .push((sentry, clock, x as f64, y as f64, killer.into()));
    }
    pub fn finish(mut self) -> VisionActions {
        for (sentry, t, x, y, killer) in self.deaths {
            let mut candidates = self.data.wards.iter_mut().filter(|w| {
                w.sentry == sentry
                    && w.placed <= t
                    && w.removed.is_some_and(|r| (r - t).abs() < 3.)
                    && (w.x - x).hypot(w.y - y) < 120.
            });
            if let Some(ward) = candidates.next() {
                if candidates.next().is_none() {
                    ward.killer = Some(killer);
                }
            }
        }
        for w in &mut self.data.wards {
            w.owner = w
                .owner
                .and_then(|id| self.controller_slots.get(&id).copied())
                .filter(|id| self.data.players.get(id).and_then(|p| p.team) == Some(w.team));
        }
        self.data
    }
}
