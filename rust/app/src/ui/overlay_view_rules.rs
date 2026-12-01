//! Declarative view selection shared by native, archive and Vulkan overlays.
use super::{UiSnapshot, overlay_document::Window};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameEvent {
    Fallback,
    NoData,
    Menu,
    Init,
    MapLoading,
    WaitingForPlayers,
    HeroSelection,
    Strategy,
    Showcase,
    PreGame,
    Live,
    Paused,
    PostGame,
    Disconnect,
    CustomSetup,
    HeroDead,
    LowHealth,
    Day,
    Night,
}
impl GameEvent {
    pub const ALL: [Self; 19] = [
        Self::Fallback,
        Self::NoData,
        Self::Menu,
        Self::Init,
        Self::MapLoading,
        Self::WaitingForPlayers,
        Self::HeroSelection,
        Self::Strategy,
        Self::Showcase,
        Self::PreGame,
        Self::Live,
        Self::Paused,
        Self::PostGame,
        Self::Disconnect,
        Self::CustomSetup,
        Self::HeroDead,
        Self::LowHealth,
        Self::Day,
        Self::Night,
    ];
    pub fn title(self) -> &'static str {
        match self {
            Self::Fallback => "Fallback view",
            Self::NoData => "No game data",
            Self::Menu => "Main menu",
            Self::Init => "Loading match",
            Self::MapLoading => "Loading map",
            Self::WaitingForPlayers => "Waiting for players",
            Self::HeroSelection => "Hero selection",
            Self::Strategy => "Strategy time",
            Self::Showcase => "Team showcase",
            Self::PreGame => "Before horn",
            Self::Live => "Match in progress",
            Self::Paused => "Game paused",
            Self::PostGame => "Match finished",
            Self::Disconnect => "Match disconnecting",
            Self::CustomSetup => "Custom game setup",
            Self::HeroDead => "Hero dead",
            Self::LowHealth => "Health below 25%",
            Self::Day => "Daytime",
            Self::Night => "Nighttime",
        }
    }
    fn matches(self, raw: Option<&serde_json::Value>, paused: bool) -> bool {
        let Some(raw) = raw else {
            return matches!(self, Self::NoData | Self::Fallback | Self::Menu);
        };
        let phase = raw["map"]["game_state"].as_str().unwrap_or("");
        let live = matches!(
            phase,
            "DOTA_GAMERULES_STATE_PRE_GAME" | "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS"
        ) || (phase.is_empty()
            && raw["hero"]["name"].as_str().is_some_and(|s| !s.is_empty()));
        match self {
            Self::Fallback => true,
            Self::NoData => false,
            Self::Menu => matches!(phase, "" | "DOTA_GAMERULES_STATE_DISCONNECT") && !live,
            Self::Init => phase == "DOTA_GAMERULES_STATE_INIT",
            Self::MapLoading => phase == "DOTA_GAMERULES_STATE_WAIT_FOR_MAP_TO_LOAD",
            Self::WaitingForPlayers => phase == "DOTA_GAMERULES_STATE_WAIT_FOR_PLAYERS_TO_LOAD",
            Self::HeroSelection => phase == "DOTA_GAMERULES_STATE_HERO_SELECTION",
            Self::Strategy => phase == "DOTA_GAMERULES_STATE_STRATEGY_TIME",
            Self::Showcase => phase == "DOTA_GAMERULES_STATE_TEAM_SHOWCASE",
            Self::PreGame => phase == "DOTA_GAMERULES_STATE_PRE_GAME",
            Self::Live => {
                phase == "DOTA_GAMERULES_STATE_GAME_IN_PROGRESS" || (phase.is_empty() && live)
            }
            Self::Paused => live && paused,
            Self::PostGame => phase == "DOTA_GAMERULES_STATE_POST_GAME",
            Self::Disconnect => phase == "DOTA_GAMERULES_STATE_DISCONNECT",
            Self::CustomSetup => phase == "DOTA_GAMERULES_STATE_CUSTOM_GAME_SETUP",
            Self::HeroDead => live && raw["hero"]["alive"].as_bool() == Some(false),
            Self::LowHealth => {
                live && raw["hero"]["alive"].as_bool() != Some(false)
                    && raw["hero"]["health"]
                        .as_f64()
                        .zip(raw["hero"]["max_health"].as_f64())
                        .is_some_and(|(hp, max)| hp > 0. && max > 0. && hp / max < 0.25)
            }
            Self::Day => live && raw["map"]["daytime"].as_bool() == Some(true),
            Self::Night => live && raw["map"]["daytime"].as_bool() == Some(false),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewRule {
    pub name: String,
    pub events: Vec<GameEvent>,
    pub priority: i32,
}
pub fn defaults() -> BTreeMap<String, ViewRule> {
    use GameEvent::*;
    [
        ("party", "Party", vec![Fallback], -100),
        (
            "draft",
            "Draft",
            vec![HeroSelection, Strategy, Showcase],
            50,
        ),
        ("match", "Match", vec![PreGame, Live], 10),
        ("pause", "Pause review", vec![Paused], 100),
    ]
    .into_iter()
    .map(|(id, name, events, priority)| {
        (
            id.into(),
            ViewRule {
                name: name.into(),
                events,
                priority,
            },
        )
    })
    .collect()
}
pub fn title<'a>(window: &'a Window, id: &'a str) -> &'a str {
    window
        .view_rules
        .get(id)
        .map(|v| v.name.as_str())
        .unwrap_or(id)
}
pub fn select<'a>(
    window: &'a Window,
    snapshot: Option<&UiSnapshot>,
    paused: bool,
) -> Option<&'a str> {
    let raw = snapshot.and_then(|s| s.live.as_ref());
    let choose = |fallback: bool| {
        window
            .view_rules
            .iter()
            .filter(|(id, rule)| {
                window.scenes.contains_key(*id)
                    && rule.events.iter().any(|e| {
                        (*e == GameEvent::Fallback) == fallback
                            && e.matches(
                                raw,
                                if id.as_str() == "pause" {
                                    paused
                                } else {
                                    raw.is_some_and(|r| r["map"]["paused"].as_bool() == Some(true))
                                },
                            )
                    })
            })
            .max_by(|(a, ar), (b, br)| ar.priority.cmp(&br.priority).then_with(|| b.cmp(a)))
            .map(|(id, _)| id.as_str())
    };
    choose(false).or_else(|| choose(true))
}

#[cfg(test)]
mod tests {
    use super::super::overlay_document::{Node, Workspace};
    use super::*;
    use serde_json::json;
    #[test]
    fn default_and_custom_views_follow_events_with_deterministic_priority_and_fallback() {
        let mut workspace = Workspace::default();
        let window = &mut workspace.profiles[0].windows[0];
        let mut snapshot = UiSnapshot::default();
        assert_eq!(select(window, None, false), Some("party"));
        for (phase, expected) in [
            ("INIT", "party"),
            ("WAIT_FOR_MAP_TO_LOAD", "party"),
            ("HERO_SELECTION", "draft"),
            ("STRATEGY_TIME", "draft"),
            ("TEAM_SHOWCASE", "draft"),
            ("PRE_GAME", "match"),
            ("GAME_IN_PROGRESS", "match"),
            ("POST_GAME", "party"),
            ("DISCONNECT", "party"),
        ] {
            snapshot.live =
                Some(json!({"map":{"game_state":format!("DOTA_GAMERULES_STATE_{phase}")}}));
            assert_eq!(select(window, Some(&snapshot), false), Some(expected));
        }
        snapshot.live = Some(
            json!({"map":{"game_state":"DOTA_GAMERULES_STATE_GAME_IN_PROGRESS","daytime":false},"hero":{"alive":false}}),
        );
        assert_eq!(select(window, Some(&snapshot), true), Some("pause"));
        assert_eq!(select(window, Some(&snapshot), false), Some("match"));
        window.scenes.insert(
            "death".into(),
            vec![Node::new(
                "death_text",
                "text",
                json!({"text":"Respawning"}),
            )],
        );
        window.view_rules.insert(
            "death".into(),
            ViewRule {
                name: "While dead".into(),
                events: vec![GameEvent::HeroDead, GameEvent::LowHealth],
                priority: 200,
            },
        );
        assert_eq!(select(window, Some(&snapshot), true), Some("death"));
        window.view_rules.get_mut("death").unwrap().events.clear();
        assert_eq!(select(window, Some(&snapshot), true), Some("pause"));
        // A custom pause view reacts to the game flag immediately, independently
        // of the built-in report's loading, fade and dismissal state.
        snapshot.live.as_mut().unwrap()["map"]["paused"]=json!(true);
        window.view_rules.get_mut("death").unwrap().events=vec![GameEvent::Paused];
        assert_eq!(select(window,Some(&snapshot),false),Some("death"));
        window.view_rules.get_mut("death").unwrap().events.clear();
        window.view_rules.get_mut("party").unwrap().priority = 999;
        assert_eq!(
            select(window, Some(&snapshot), false),
            Some("match"),
            "Fallback never masks a matching event"
        );
        snapshot.live.as_mut().unwrap()["map"]["game_state"] =
            json!("DOTA_GAMERULES_STATE_POST_GAME");
        assert!(!GameEvent::HeroDead.matches(snapshot.live.as_ref(), false));
        assert_eq!(select(window, Some(&snapshot), false), Some("party"));
        assert!(workspace.validate().is_ok());
        let saved = serde_json::to_string(&workspace).unwrap();
        assert_eq!(
            serde_json::from_str::<Workspace>(&saved).unwrap(),
            workspace
        );
    }
}
