//! Capture in-match user messages from Source 2, independently of the GSI/AI stream.
use dk2b_report_types::{ReplayChat, ReplayChatChannel as Channel, ReplayChatMessage};
use serde_json::json;
use source2_demo::{
    prelude::*,
    proto::{CDotaUserMsgChatMessage, CDotaUserMsgChatWheel, DotaChatChannelTypeT as ValveChannel},
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub(crate) struct Participant {
    pub nickname: Option<String>,
    pub hero: Option<String>,
    pub team: Option<u8>,
}
impl Participant {
    fn merge(&mut self, p: Self) {
        if p.nickname.is_some() {
            self.nickname = p.nickname;
        }
        if p.hero.is_some() {
            self.hero = p.hero;
        }
        if p.team.is_some() {
            self.team = p.team;
        }
    }
}
#[derive(Default)]
pub(crate) struct Capture {
    messages: Vec<ReplayChatMessage>,
    participants: BTreeMap<u8, Participant>,
    truncated: bool,
}
fn n(e: &Entity, k: &str) -> Option<f64> {
    let v = match e.get_property(k).ok()? {
        FieldValue::Float(x) => *x as f64,
        FieldValue::Signed8(x) => *x as f64,
        FieldValue::Signed16(x) => *x as f64,
        FieldValue::Signed32(x) => *x as f64,
        FieldValue::Signed64(x) => *x as f64,
        FieldValue::Unsigned8(x) => *x as f64,
        FieldValue::Unsigned16(x) => *x as f64,
        FieldValue::Unsigned32(x) => *x as f64,
        FieldValue::Unsigned64(x) => *x as f64,
        _ => return None,
    };
    v.is_finite().then_some(v)
}
fn bounded(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}
fn participant(ctx: &Context, id: u8) -> Option<Participant> {
    let pr = ctx
        .entities()
        .get_by_class_name("CDOTA_PlayerResource")
        .ok()?;
    let player = |k: &str| format!("m_vecPlayerData.{id:04}.{k}");
    let team_data = |k: &str| format!("m_vecPlayerTeamData.{id:04}.{k}");
    let nickname = match pr.get_property(&player("m_iszPlayerName")).ok() {
        Some(FieldValue::String(s)) if !s.trim().is_empty() => {
            Some(bounded(s.clone(), ReplayChat::MAX_NAME_BYTES))
        }
        _ => None,
    };
    let team = n(pr, &player("m_iPlayerTeam"))
        .filter(|t| *t == 2. || *t == 3.)
        .map(|t| t as u8);
    let hero = n(pr, &team_data("m_nSelectedHeroID"))
        .filter(|v| *v > 0. && *v <= u16::MAX as f64)
        .and_then(|v| dota_review::hero_identity::hero_by_id(&json!(v as u64)))
        .map(str::to_owned);
    Some(Participant {
        nickname,
        hero,
        team,
    })
}
fn net_seconds(ctx: &Context) -> Option<f64> {
    // Use the un-frozen replay clock, including messages after the end horn.
    let net = ctx.net_tick() as f64 / 30.;
    let paused = ctx
        .entities()
        .get_by_class_name("CDOTAGamerulesProxy")
        .ok()
        .and_then(|r| n(r, "m_pGameRules.m_nTotalPausedTicks"))
        .unwrap_or(0.)
        / 30.;
    let t = net - paused;
    t.is_finite().then_some(t)
}
fn slot(raw: Option<i32>) -> Option<u8> {
    raw.and_then(|v| u8::try_from(v).ok()).filter(|id| *id < 24)
}
impl Capture {
    pub(crate) fn observe(&mut self, ctx: &Context, kind: EDotaUserMessages, payload: &[u8]) {
        if !matches!(
            kind,
            EDotaUserMessages::DotaUmChatMessage | EDotaUserMessages::DotaUmChatWheel
        ) {
            return;
        }
        if self.messages.len() >= ReplayChat::MAX_MESSAGES {
            self.truncated = true;
            return;
        }
        let (id, channel, text, wheel_id, wheel_hero, emoticon_id) = match kind {
            EDotaUserMessages::DotaUmChatMessage => {
                let Ok(msg) = CDotaUserMsgChatMessage::decode(payload) else {
                    return;
                };
                let channel = match msg
                    .channel_type
                    .and_then(|v| ValveChannel::try_from(v as i32).ok())
                {
                    Some(ValveChannel::DotaChannelTypeGameAll) => Channel::All,
                    Some(ValveChannel::DotaChannelTypeGameAllies) => Channel::Allies,
                    Some(ValveChannel::DotaChannelTypePostGame) => Channel::PostGame,
                    // Do not import regional, lobby, party, whisper, private or spectator conversations.
                    _ => return,
                };
                let Some(id) = slot(msg.source_player_id) else {
                    return;
                };
                let Some(text) = msg.message_text else { return };
                if text.trim().is_empty() {
                    return;
                }
                if text.len() > ReplayChat::MAX_TEXT_BYTES {
                    self.truncated = true;
                }
                (
                    id,
                    channel,
                    Some(bounded(text, ReplayChat::MAX_TEXT_BYTES)),
                    None,
                    None,
                    None,
                )
            }
            EDotaUserMessages::DotaUmChatWheel => {
                let Ok(msg) = CDotaUserMsgChatWheel::decode(payload) else {
                    return;
                };
                let Some(id) = slot(msg.player_id) else {
                    return;
                };
                let wheel = msg.chat_message_id.filter(|v| *v != u32::MAX);
                let emoticon = msg.emoticon_id.filter(|n| *n > 0);
                if wheel.is_none() && emoticon.is_none() {
                    return;
                }
                let param = msg
                    .param_hero_id
                    .filter(|v| *v > 0)
                    .and_then(|v| dota_review::hero_identity::hero_by_id(&json!(v as u64)))
                    .map(str::to_owned);
                (id, Channel::Wheel, None, wheel, param, emoticon)
            }
            _ => return,
        };
        let identity = self.participants.entry(id).or_default();
        if let Some(p) = participant(ctx, id) {
            identity.merge(p);
        }
        let p = self.participants.get(&id).cloned().unwrap_or_default();
        self.messages.push(ReplayChatMessage {
            clock: net_seconds(ctx),
            player_id: Some(id),
            nickname: p.nickname,
            hero: p.hero,
            team: p.team,
            channel,
            text,
            wheel_id,
            wheel_hero,
            emoticon_id,
        });
    }
    pub(crate) fn refresh(&mut self, ctx: &Context) {
        // Messages sent before hero selection may acquire an identified hero later.
        // Never infer player identity from search results or the order of a hero list.
        for (&id, p) in self.participants.iter_mut() {
            if (p.hero.is_none() || p.nickname.is_none() || p.team.is_none())
                && let Some(value) = participant(ctx, id)
            {
                p.merge(value);
            }
        }
    }
    pub(crate) fn finish(mut self, start: Option<f64>, header: &[Participant]) -> ReplayChat {
        for m in &mut self.messages {
            m.clock = m
                .clock
                .zip(start)
                .map(|(net, start)| net - start)
                .filter(|t| t.is_finite() && (-1800. ..=24000.).contains(t));
            if let Some(p) = m.player_id.and_then(|i| self.participants.get(&i)) {
                if m.hero.is_none() {
                    m.hero.clone_from(&p.hero);
                }
                if m.nickname.is_none() {
                    m.nickname.clone_from(&p.nickname);
                }
                if m.team.is_none() {
                    m.team = p.team;
                }
            }
            // Header names are optional bytes. Join by exact unique hero + team only.
            if m.nickname.is_none() && m.hero.is_some() && m.team.is_some() {
                let mut names = header
                    .iter()
                    .filter(|p| p.hero == m.hero && p.team == m.team);
                if let Some(first) = names.next().filter(|_| names.next().is_none()) {
                    m.nickname.clone_from(&first.nickname);
                }
            }
        }
        // Packet order also preserves ordering for several messages in one tick and pregame unknown clocks.
        ReplayChat {
            messages: self.messages,
            truncated: self.truncated,
        }
    }
}
