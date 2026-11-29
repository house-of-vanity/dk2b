use super::*;
use crate::model::{AiRequest, MatchSummary};
use egui::{Pos2, Rect, Vec2, epaint::Shape};
use serde_json::{Value, json};
use std::sync::mpsc;

const MATCH: i64 = 15;
const REQUESTED: f64 = 762.0;

#[path = "compact_overlay_tests.rs"]
mod compact_overlay_tests;

/// Uses the desktop layout and a real chat with an archived cursor, without native windows.
fn archived_app() -> (BuddyApp, Receiver<ClientCommand>, tempfile::TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let summary = MatchSummary {
        id: MATCH,
        dota_match_id: "12345".into(),
        hero: "npc_dota_hero_sniper".into(),
        result: "Win".into(),
        mode: "All Pick".into(),
        first_seen: 0,
        last_seen: 50_000,
        packets: 805,
        last_game_clock: Some(880.0),
    };
    let mut raw = json!({
        "map": {"clock_time":760, "radiant_score":5, "dire_score":4},
        "player":{"kills":3,"deaths":0,"assists":2,"gold":796,"last_hits":60,
                  "denies":1,"gpm":382,"xpm":667},
        "hero":{"name":"npc_dota_hero_sniper","level":10,"health":745,"max_health":962,
                "mana":318,"max_mana":487,"alive":true},
        "abilities":{}, "items":{}
    });
    for i in 0..8 {
        raw["abilities"][format!("ability{i}")] =
            json!({"name": format!("spell_{i}"),"level":2,"can_cast":true});
    }
    for i in 0..6 {
        raw["items"][format!("slot{i}")] = json!({"name": "item_branches","can_cast":true});
    }
    raw["items"]["neutral0"] = json!({"name":"item_broom_handle","can_cast":true});
    let job = AiRequest {
        id: "first".into(),
        match_id: Some(MATCH),
        question: "What changed?".into(),
        answer: "Observation from the recording.\n".repeat(100),
        status: "completed".into(),
        created_at: 10,
        updated_at: 20,
        requested_clock: Some(740.0),
        anchor_clock: Some(740.0),
        anchor_packet_id: Some(20),
        history_end_packet_id: Some(30),
        retry_of: None,
        progress: String::new(),
        finish_reason: None,
        tool_trace: Value::Null,
        error: None,
    };
    let snapshot = UiSnapshot {
        protocol_version: crate::model::PROTOCOL_VERSION,
        overlay_ai_enabled: true,
        ai_requests: vec![job],
        matches: vec![summary.clone()],
        selected: Some(MatchDetail {
            summary,
            replay: Default::default(),
            latest: raw,
            teammates: Vec::new(),
            clock_bounds: Some([6.0, 880.0]),
            requested_clock: Some(REQUESTED),
            packet_id: 25,
            timeline: Default::default(),
            clock: Some(760.0),
        }),
        ..Default::default()
    };
    let (tx, commands) = mpsc::channel();
    let app = BuddyApp {
        rx: Default::default(),
        tx,
        snapshot: Some(std::sync::Arc::new(snapshot)),
        config: AiConfig::default(),
        tab: Tab::History,
        party_ui: Default::default(),
        pending_language: None,
        overlay: false,
        overlay_viewport: None,
        game_focus: Default::default(),
        interactive: false,
        quitting: false,
        question: String::new(),
        settings_ui: Default::default(),
        report_ui: Default::default(),
        live_chat_match: None,
        review_target: None,
        seek_pending: false,
        last_seek: Instant::now(),
        raw_snapshot_open: false,
        archive_overlay: None,
        pending_questions: vec![],
        last_refresh: Instant::now(),
        toasts: Default::default(),
        _hotkeys: None,
        overlay_key: 0,
        interact_key: 0,
        tray: None,
        menu_events: mpsc::channel().1,
        exit_requested: Default::default(),
        icons: crate::icons::Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        }),
        chat_text: crate::chat_text::ChatText::new(directory.path().into()),
        prefs: OverlayPrefs::default(),
        saved_prefs: OverlayPrefs::default(),
        prefs_path: directory.path().join("ui.json"),
        prefs_checked: Instant::now(),
        overlay_controls: false,
        overlay_chat: false,
        overlay_size: egui::vec2(360.0, 300.0),
        visual_proof: false,
        test_preview: false,
        native_opacity: Default::default(),
    };
    (app, commands, directory)
}

struct Label {
    text: String,
    rect: Rect,
    clip: Rect,
}

fn frame(
    ctx: &egui::Context,
    app: &mut BuddyApp,
    size: Vec2,
    events: Vec<egui::Event>,
) -> Vec<Label> {
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        },
        |ctx| {
            egui::TopBottomPanel::top("header").show(ctx, |ui| app.top_bar(ui));
            if let Some(snapshot) = app.snapshot.clone()
                && let Some(command) = app.party_ui.footer(ctx, &snapshot.party, &mut app.icons)
            {
                app.send(ClientCommand::Party(command));
            }
            egui::CentralPanel::default().show(ctx, |ui| match app.tab {
                Tab::History => app.history(ui),
                Tab::Live => app.shared_live(ui),
                Tab::Settings => {
                    egui::ScrollArea::vertical().show(ui, |ui| app.settings(ui));
                }
            });
        },
    );
    frame_labels(output)
}

fn frame_labels(output: egui::FullOutput) -> Vec<Label> {
    output
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            Shape::Text(text) => Some(Label {
                text: text.galley.job.text.clone(),
                rect: text.galley.rect.translate(text.pos.to_vec2()),
                clip: s.clip_rect,
            }),
            _ => None,
        })
        .collect()
}

fn visible<'a>(labels: &'a [Label], name: &str, size: Vec2) -> &'a Label {
    labels
        .iter()
        .find(|label| {
            label.text == name
                && label
                    .clip
                    .intersect(Rect::from_min_size(Pos2::ZERO, size))
                    .expand(1.0)
                    .contains_rect(label.rect)
        })
        .unwrap_or_else(|| panic!("{name:?} missing or clipped at {size:?}"))
}

fn click(ctx: &egui::Context, app: &mut BuddyApp, size: Vec2, at: Pos2) {
    for pressed in [true, false] {
        frame(
            ctx,
            app,
            size,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ],
        );
    }
}

const OVERLAY_SIZE: Vec2 = Vec2::new(360.0, 560.0);

fn overlay_frame(
    ctx: &egui::Context,
    app: &mut BuddyApp,
    events: Vec<egui::Event>,
) -> (Vec<Label>, bool) {
    let frame = overlay_layout(ctx, app, OVERLAY_SIZE, events);
    (frame.labels, frame.start_drag)
}

struct OverlayLayout {
    labels: Vec<Label>,
    rectangles: Vec<Rect>,
    height: f32,
    start_drag: bool,
}

fn events_empty(input: &egui::RawInput) -> bool {
    input.events.is_empty()
}

fn overlay_layout(
    ctx: &egui::Context,
    app: &mut BuddyApp,
    size: Vec2,
    events: Vec<egui::Event>,
) -> OverlayLayout {
    let overlay = egui::ViewportId::from_hash_of("doka_overlay");
    let mut input = egui::RawInput {
        viewport_id: overlay,
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events,
        ..Default::default()
    };
    input.viewports.insert(
        overlay,
        egui::ViewportInfo {
            parent: Some(egui::ViewportId::ROOT),
            focused: Some(true),
            ..Default::default()
        },
    );
    let mut height = 0.;
    if events_empty(&input) {
        let _ = ctx.run(input.clone(), |ctx| {
            app.overlay_panel(ctx);
        });
    }
    let output = ctx.run(input, |ctx| height = app.overlay_panel(ctx));
    let mut start_drag = false;
    for (id, viewport) in &output.viewport_output {
        for command in &viewport.commands {
            if matches!(command, egui::ViewportCommand::StartDrag) {
                assert_eq!(*id, overlay, "drag command must target the overlay");
                assert!(!start_drag, "duplicate native drag command");
                start_drag = true;
            }
        }
    }
    let rectangles = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r) => Some(r.rect),
            _ => None,
        })
        .collect();
    OverlayLayout {
        labels: frame_labels(output),
        rectangles,
        height,
        start_drag,
    }
}

/// Observe the native command on press, move and release independently.
fn overlay_gesture(
    ctx: &egui::Context,
    app: &mut BuddyApp,
    button: egui::PointerButton,
    from: Pos2,
    to: Pos2,
) -> [bool; 3] {
    let button_event = |pos, pressed| egui::Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Default::default(),
    };
    [
        vec![egui::Event::PointerMoved(from), button_event(from, true)],
        vec![egui::Event::PointerMoved(to)],
        vec![button_event(to, false)],
    ]
    .map(|events| overlay_frame(ctx, app, events).1)
}

#[test]
fn teammate_cooldown_repaints_without_a_plan_and_archive_uses_its_own_view() {
    use crate::team_state::{TeamFrame, TeamMember};
    let (mut app, _commands, _dir) = archived_app();
    let teammate = |cd: f64| {
        TeamMember {
        endpoint_id:"test-ally".into(),nickname:"Purple".into(),stale:false,
        frame:TeamFrame::from_gsi(&json!({"map":{"matchid":"123","clock_time":760},
            "player":{"steamid":"222","team_name":"radiant"},"hero":{"name":"npc_dota_hero_enigma","alive":true,"mana":600},
            "abilities":{"ability3":{"name":"enigma_black_hole","level":1,"ultimate":true,"cooldown":cd,"can_cast":cd == 0.0}}})).unwrap(),
    }
    };
    let snap = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    let detail = snap.selected.as_mut().unwrap();
    detail.teammates = vec![teammate(0.0)];
    snap.live = Some(detail.latest.clone());
    snap.live_match_id = Some(MATCH);
    snap.teammates = vec![teammate(120.0)];
    snap.overlay_ai_enabled = false;
    let ctx = egui::Context::default();
    let initial = overlay_frame(&ctx, &mut app, vec![]).0;
    let expect_timer = |labels: &[Label], size: Vec2, expected: &str| {
        let identity = visible(labels, "Purple", size);
        let timer = labels
            .iter()
            .filter(|label| {
                label.text == expected
                    && label.rect.center().y >= identity.rect.center().y
                    && label.rect.center().y <= identity.rect.center().y + 15.
            })
            .max_by(|a, b| a.rect.right().total_cmp(&b.rect.right()))
            .expect("Right-hand player timer");
        assert_eq!(timer.text, expected);
        assert!(timer.clip.expand(1.).contains_rect(timer.rect));
    };
    expect_timer(&initial, OVERLAY_SIZE, "2:00");
    assert!(
        !initial
            .iter()
            .any(|l| l.text == "Black Hole" || l.text == "Ultimate only")
    );
    std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).teammates = vec![teammate(30.0)];
    expect_timer(&overlay_frame(&ctx, &mut app, vec![]).0, OVERLAY_SIZE, "30");
    std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).teammates[0].stale = true;
    let stale = overlay_frame(&ctx, &mut app, vec![]).0;
    assert!(!stale.iter().any(|l| l.text == "Purple"));
    assert!(!stale.iter().any(|l| l.text == "30"));
    let size = egui::vec2(1200.0, 820.0);
    let ctx = egui::Context::default();
    frame(&ctx, &mut app, size, vec![]);
    let archive = frame(&ctx, &mut app, size, vec![]);
    expect_timer(&archive, size, "0");
}

#[test]
fn overlay_drag_starts_on_dashboard_text_empty_space_and_frame_padding() {
    use egui::PointerButton::{Primary, Secondary};
    let (mut app, _commands, _directory) = archived_app();
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    snapshot.live = Some(snapshot.selected.as_ref().unwrap().latest.clone());
    snapshot.live_match_id = Some(MATCH);
    app.interactive = true;
    let ctx = egui::Context::default();
    let labels = overlay_frame(&ctx, &mut app, vec![]).0;
    let farm = visible(&labels, "dk2b", OVERLAY_SIZE).rect.center();
    let margin = egui::pos2(4.0, farm.y);
    let empty = egui::pos2(85.0, farm.y);
    for from in [farm, margin, empty] {
        assert_eq!(
            overlay_gesture(&ctx, &mut app, Primary, from, from + egui::vec2(15.0, 8.0)),
            [true, false, false],
            "one drag from {from:?}"
        );
    }
    assert_eq!(
        overlay_gesture(&ctx, &mut app, Secondary, empty, margin),
        [false; 3]
    );
    app.interactive = false;
    overlay_frame(&ctx, &mut app, vec![]);
    assert_eq!(
        overlay_gesture(&ctx, &mut app, Primary, farm, margin),
        [false; 3]
    );
}

#[test]
fn overlay_drag_respects_buttons_opacity_slider_and_chat_input() {
    use egui::PointerButton::Primary;
    let (mut app, _commands, _directory) = archived_app();
    app.interactive = true;
    let ctx = egui::Context::default();
    let labels = overlay_frame(&ctx, &mut app, vec![]).0;
    let settings = visible(&labels, crate::phosphor::glyph("gear"), OVERLAY_SIZE)
        .rect
        .center();
    // Moving off a pressed button must not hand the gesture to the window.
    assert_eq!(
        overlay_gesture(
            &ctx,
            &mut app,
            Primary,
            settings,
            settings - egui::vec2(100.0, 0.0)
        ),
        [false; 3]
    );
    assert!(!app.overlay_controls);
    assert_eq!(
        overlay_gesture(&ctx, &mut app, Primary, settings, settings),
        [false; 3]
    );
    assert!(app.overlay_controls);
    overlay_frame(&ctx, &mut app, vec![]);
    let menu = overlay_layout(&ctx, &mut app, OVERLAY_SIZE, vec![]);
    let track = visible(&menu.labels, "22%", OVERLAY_SIZE).rect;
    let previous_opacity = app.prefs.opacity;
    assert_eq!(
        overlay_gesture(
            &ctx,
            &mut app,
            Primary,
            track.lerp_inside(egui::vec2(0.1, 0.5)),
            track.lerp_inside(egui::vec2(
                if previous_opacity > 0.5 { 0.95 } else { 0.05 },
                0.5
            ))
        ),
        [false; 3]
    );
    assert!((previous_opacity - app.prefs.opacity).abs() > 0.1);

    assert!(
        app.overlay_controls,
        "Slider interaction dismissed the menu"
    );
    overlay_gesture(&ctx, &mut app, Primary, settings, settings);
    assert!(
        !app.overlay_controls,
        "The menu button must also dismiss the menu"
    );
    let labels = overlay_frame(&ctx, &mut app, vec![]).0;
    let chat = visible(&labels, crate::phosphor::glyph("chat-circle"), OVERLAY_SIZE)
        .rect
        .center();
    assert_eq!(
        overlay_gesture(&ctx, &mut app, Primary, chat, chat),
        [false; 3]
    );
    assert!(app.overlay_chat);
    let labels = overlay_frame(&ctx, &mut app, vec![]).0;
    let transcript = visible(&labels, "Ask about this match", OVERLAY_SIZE)
        .rect
        .center();
    assert_eq!(
        overlay_gesture(
            &ctx,
            &mut app,
            Primary,
            transcript,
            transcript + egui::vec2(12.0, 4.0)
        ),
        [true, false, false]
    );
    let composer = visible(&labels, "Ask about this match…", OVERLAY_SIZE)
        .rect
        .center();
    assert_eq!(
        overlay_gesture(&ctx, &mut app, Primary, composer, composer),
        [false; 3]
    );
    overlay_frame(&ctx, &mut app, vec![egui::Event::Text("hello".into())]);
    assert_eq!(app.question, "hello");
}

#[test]
fn overlay_options_anchor_below_settings_without_reflowing_and_close_on_dismissal() {
    let (mut app, _commands, _dir) = archived_app();
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    snapshot.live = Some(snapshot.selected.as_ref().unwrap().latest.clone());
    snapshot.live_match_id = Some(MATCH);
    app.interactive = true;
    let ctx = egui::Context::default();
    let size = OVERLAY_SIZE;
    let base = overlay_layout(&ctx, &mut app, size, vec![]);
    let trigger = visible(&base.labels, crate::phosphor::glyph("gear"), size).rect;
    let farm = visible(&base.labels, "dk2b", size).rect;
    let open = |app: &mut BuddyApp| {
        click_overlay_at(&ctx, app, size, trigger.center());
        overlay_layout(&ctx, app, size, vec![]);
        assert!(app.overlay_controls);
        overlay_layout(&ctx, app, size, vec![])
    };
    let menu = open(&mut app);
    assert_eq!(
        menu.height, base.height,
        "Options resized the native overlay"
    );
    assert_eq!(visible(&menu.labels, "dk2b", size).rect, farm);
    let action = overlay_menu_action(&menu.labels, "Return mouse to game", size);
    let popup = menu
        .rectangles
        .iter()
        .filter(|area| area.contains_rect(action) && !area.contains(trigger.center()))
        .max_by(|a, b| a.area().total_cmp(&b.area()))
        .expect("The menu must have its own background");
    assert!(popup.top() >= trigger.bottom() - 1.);
    assert!(
        (popup.right() - trigger.right()).abs() < 35.,
        "Popup {popup:?}, trigger {trigger:?}"
    );
    assert!(popup.left() > 0. && popup.left() < trigger.left());

    overlay_frame(
        &ctx,
        &mut app,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }],
    );
    assert!(!app.overlay_controls, "Escape left the menu open");
    assert!(app.interactive);
    open(&mut app);
    let outside = egui::pos2(popup.left() * 0.5, action.center().y);
    assert!(!popup.contains(outside));
    click_overlay_at(&ctx, &mut app, size, outside);
    assert!(!app.overlay_controls, "Clicking outside left the menu open");
    assert!(app.interactive);
}

fn click_overlay_at(ctx: &egui::Context, app: &mut BuddyApp, size: Vec2, at: Pos2) {
    for pressed in [true, false] {
        overlay_layout(
            ctx,
            app,
            size,
            vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: Default::default(),
                },
            ],
        );
    }
}

fn overlay_menu_action(labels: &[Label], name: &str, size: Vec2) -> Rect {
    let label = labels
        .iter()
        .find(|label| label.text.contains(name))
        .unwrap_or_else(|| panic!("Missing menu action {name:?}"));
    assert!(
        label
            .clip
            .intersect(Rect::from_min_size(Pos2::ZERO, size))
            .expand(1.)
            .contains_rect(label.rect),
        "{:?} at {:?} clipped to {:?} with screen {:?}",
        label.text,
        label.rect,
        label.clip,
        size
    );
    label.rect
}

#[test]
fn overlay_menu_returns_input_in_both_languages_and_stays_closed_after_alt_i() {
    for (language, action, size) in [
        (Language::English, "Return mouse to game", OVERLAY_SIZE),
        (
            Language::Russian,
            "Вернуть мышь в игру",
            egui::vec2(304., 200.),
        ),
    ] {
        let (mut app, _commands, _dir) = archived_app();
        app.interactive = true;
        app.overlay = true;
        let ctx = egui::Context::default();
        app.apply_language(&ctx, language);
        let page = overlay_layout(&ctx, &mut app, size, vec![]);
        let trigger = visible(&page.labels, crate::phosphor::glyph("gear"), size)
            .rect
            .center();
        click_overlay_at(&ctx, &mut app, size, trigger);
        overlay_layout(&ctx, &mut app, size, vec![]);
        let menu = overlay_layout(&ctx, &mut app, size, vec![]);
        let button = overlay_menu_action(&menu.labels, action, size);
        assert!(app.interactive && app.overlay_controls);
        click_overlay_at(&ctx, &mut app, size, button.center());
        assert!(app.overlay && !app.interactive && !app.overlay_controls);
        let passive = overlay_layout(&ctx, &mut app, size, vec![]);
        overlay_menu_action(&passive.labels, "Alt+I", size);
        app.toggle_overlay_input();
        let interactive = overlay_layout(&ctx, &mut app, size, vec![]);
        visible(&interactive.labels, crate::phosphor::glyph("gear"), size);
        assert!(app.interactive && !app.overlay_controls);
        assert!(!interactive.labels.iter().any(|l| l.text.contains(action)));
    }
}

#[test]
fn compact_party_footer_accepts_invites_and_shows_only_acknowledged_pings() {
    use crate::model::{PartyCommand, PartyPeer, PartyProbe, now_ms};
    let (mut app, commands, _directory) = archived_app();
    let size = egui::vec2(640., 480.);
    let ctx = egui::Context::default();
    let peer = PartyPeer {
        endpoint_id: "peer-b".into(),
        nickname: "Nova".into(),
        online: true,
        ..Default::default()
    };
    let p = &mut std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).party;
    p.endpoint_id = "peer-a".into();
    p.nickname = "Atlas".into();
    p.incoming.push(peer.clone());
    frame(&ctx, &mut app, size, vec![]);
    let labels = frame(&ctx, &mut app, size, vec![]);
    let inbox = format!("{} 1", crate::phosphor::glyph("chat-circle"));
    click(
        &ctx,
        &mut app,
        size,
        visible(&labels, &inbox, size).rect.center(),
    );
    let labels = frame(&ctx, &mut app, size, vec![]);
    visible(&labels, "Nova", size);
    click(
        &ctx,
        &mut app,
        size,
        visible(&labels, "Accept", size).rect.center(),
    );
    assert!(commands.try_iter().any(
        |cmd| matches!(cmd, ClientCommand::Party(PartyCommand::Accept(id)) if id == "peer-b")
    ));
    frame(
        &ctx,
        &mut app,
        size,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }],
    );
    let p = &mut std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).party;
    p.incoming.clear();
    p.party_id = Some("party-ab".into());
    p.members.push(peer);
    frame(&ctx, &mut app, size, vec![]);
    let labels = frame(&ctx, &mut app, size, vec![]);
    visible(&labels, "2/5", size);
    let ping = visible(&labels, crate::phosphor::glyph("target"), size);
    click(&ctx, &mut app, size, ping.rect.center());
    assert!(
        commands.try_iter().any(
            |cmd| matches!(cmd, ClientCommand::Party(PartyCommand::Ping(id)) if id == "peer-b")
        )
    );
    let now = now_ms();
    std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap())
        .party
        .members[0]
        .probe = Some(PartyProbe {
        requested_at: now,
        ..Default::default()
    });
    let labels = frame(&ctx, &mut app, size, vec![]);
    visible(&labels, crate::phosphor::glyph("hourglass"), size);
    std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap())
        .party
        .members[0]
        .probe = Some(PartyProbe {
        requested_at: now,
        completed_at: Some(now),
        version: Some("0.1.0".into()),
        rtt_ms: Some(1),
        error: None,
    });
    let labels = frame(&ctx, &mut app, size, vec![]);
    let ack = visible(&labels, crate::phosphor::glyph("check"), size)
        .rect
        .center();
    ctx.style_mut(|s| {
        s.interaction.tooltip_delay = 0.;
        s.interaction.show_tooltips_only_when_still = false;
    });
    frame(&ctx, &mut app, size, vec![egui::Event::PointerMoved(ack)]);
    let labels = frame(&ctx, &mut app, size, vec![]);
    visible(&labels, "Last reply · dk2b 0.1.0 · 1 ms", size);

    let p = &mut std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).party;
    for i in 2..=4 {
        p.members.push(PartyPeer {
            endpoint_id: format!("peer-{i}"),
            nickname: format!("Partner-with-a-long-name-{i}"),
            ..Default::default()
        });
    }
    frame(&ctx, &mut app, size, vec![]);
    let labels = frame(&ctx, &mut app, size, vec![]);
    let add = visible(&labels, "+", size);
    let leave = visible(&labels, crate::phosphor::glyph("sign-out"), size);
    assert!(visible(&labels, "5/5", size).rect.right() < add.rect.left());
    assert!(add.rect.right() < leave.rect.left());
    click(&ctx, &mut app, size, add.rect.center());
    frame(&ctx, &mut app, size, vec![]);
    let expanded = frame(&ctx, &mut app, size, vec![]);
    visible(&expanded, "Partner’s Endpoint ID", size);
    visible(&expanded, "Copy my ID", size);
    click(&ctx, &mut app, size, add.rect.center());
    click(&ctx, &mut app, size, leave.rect.center());
    assert!(
        commands
            .try_iter()
            .any(|cmd| matches!(cmd, ClientCommand::Party(PartyCommand::Leave)))
    );
}

#[test]
fn language_dropdown_updates_settings_archive_and_chart_without_applying_provider_draft() {
    let (mut app, commands, _directory) = archived_app();
    app.tab = Tab::Settings;
    app.config.model = "unsaved model".into();
    let ctx = egui::Context::default();
    let size = egui::vec2(1280., 960.);
    frame(&ctx, &mut app, size, vec![]);
    let settings = frame(&ctx, &mut app, size, vec![]);
    click(
        &ctx,
        &mut app,
        size,
        visible(&settings, "English", size).rect.center(),
    );
    let menu = frame(&ctx, &mut app, size, vec![]);
    click(
        &ctx,
        &mut app,
        size,
        visible(&menu, "Русский", size).rect.center(),
    );
    assert_eq!(i18n::current(&ctx), Language::Russian);
    assert!(matches!(
        commands.try_recv().unwrap(),
        ClientCommand::SetLanguage(Language::Russian)
    ));
    assert!(commands.try_recv().is_err());
    let settings = frame(&ctx, &mut app, size, vec![]);
    visible(&settings, "Подключение ИИ", size);
    visible(&settings, "Сохранить настройки ИИ", size);
    app.tab = Tab::History;
    frame(&ctx, &mut app, size, vec![]);
    let history = frame(&ctx, &mut app, size, vec![]);
    for label in [
        "Sniper",
        "Время матча",
        "Исходные данные",
        "Вопрос об этом матче…",
    ] {
        visible(&history, label, size);
    }
    app.tab = Tab::Settings;
    let settings = frame(&ctx, &mut app, size, vec![]);
    click(
        &ctx,
        &mut app,
        size,
        visible(&settings, "Русский", size).rect.center(),
    );
    let menu = frame(&ctx, &mut app, size, vec![]);
    click(
        &ctx,
        &mut app,
        size,
        visible(&menu, "English", size).rect.center(),
    );
    assert_eq!(i18n::current(&ctx), Language::English);
    assert_eq!(app.config.model, "unsaved model");
    assert!(matches!(
        commands.try_recv().unwrap(),
        ClientCommand::SetLanguage(Language::English)
    ));
}

#[test]
fn every_registered_locale_switches_at_runtime_without_saving_provider_drafts() {
    let (mut app, commands, _directory) = archived_app();
    app.tab = Tab::Settings;
    app.config.model = "unsaved draft".into();
    let ctx = egui::Context::default();
    super::install_font(&ctx);
    let size = egui::vec2(640., 960.);
    for locale in crate::i18n::LOCALES
        .iter()
        .skip(1)
        .chain(crate::i18n::LOCALES.iter().take(1))
    {
        frame(&ctx, &mut app, size, vec![]);
        let page = frame(&ctx, &mut app, size, vec![]);
        let selected = i18n::current(&ctx).locale().name;
        click(
            &ctx,
            &mut app,
            size,
            visible(&page, selected, size).rect.center(),
        );
        let menu = frame(&ctx, &mut app, size, vec![]);
        click(
            &ctx,
            &mut app,
            size,
            visible(&menu, locale.name, size).rect.center(),
        );
        assert_eq!(i18n::current(&ctx), locale.language());
        assert!(std::ptr::eq(i18n::locale(&ctx), locale));
        assert!(
            matches!(commands.try_recv(),Ok(ClientCommand::SetLanguage(l)) if l==locale.language())
        );
        assert_eq!(app.config.model, "unsaved draft");
        let page = frame(&ctx, &mut app, size, vec![]);
        visible(&page, locale.text("Interface"), size);
    }
}

#[test]
fn settings_reflow_without_clipping_and_keep_cli_drafts_separate() {
    use crate::model::AiProvider;
    for (width, wide) in [(360., false), (1120., true)] {
        let (mut app, _commands, _directory) = archived_app();
        app.tab = Tab::Settings;
        let ctx = egui::Context::default();
        let size = egui::vec2(width, 1400.);
        frame(&ctx, &mut app, size, vec![]);
        let labels = frame(&ctx, &mut app, size, vec![]);
        let ai = visible(&labels, "AI connection", size).rect;
        let iface = visible(&labels, "Interface", size).rect;
        assert_eq!(iface.left() > ai.right(), wide);
        for name in [
            "Check",
            "Save AI settings",
            "Party profile",
            "Diagnostics",
            "Install / repair GSI",
        ] {
            visible(&labels, name, size);
        }
        app.config.model = "http-model".into();
        app.config.codex_model = "codex-model".into();
        app.config.claude_model = "claude-model".into();
        for (tab, provider, text) in [
            ("Codex CLI", AiProvider::Codex, "codex-model"),
            ("Claude CLI", AiProvider::Claude, "claude-model"),
            ("OpenAI API", AiProvider::Openai, "http-model"),
        ] {
            let labels = frame(&ctx, &mut app, size, vec![]);
            click(
                &ctx,
                &mut app,
                size,
                visible(&labels, tab, size).rect.center(),
            );
            let labels = frame(&ctx, &mut app, size, vec![]);
            assert_eq!(app.config.provider, provider);
            visible(&labels, text, size);
        }
    }
}

#[test]
fn model_check_and_selection_apply_only_on_save() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let first = BufReader::new(&socket).lines().next().unwrap().unwrap();
        assert_eq!(first, "GET /v1/models HTTP/1.1");
        let body = r#"{"data":[{"id":"fixture/chat"},{"id":"fixture/instruct"}]}"#;
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let (mut app, commands, _directory) = archived_app();
    app.tab = Tab::Settings;
    app.config.base_url.clone_from(&base);
    app.config.model = "manual-before-check".to_owned();
    let ctx = egui::Context::default();
    let size = egui::vec2(960., 800.);
    frame(&ctx, &mut app, size, vec![]);
    let labels = frame(&ctx, &mut app, size, vec![]);
    click(
        &ctx,
        &mut app,
        size,
        visible(&labels, "Check", size).rect.center(),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let labels = loop {
        let labels = frame(&ctx, &mut app, size, vec![]);
        if labels
            .iter()
            .any(|label| label.text.contains("Models available: 2"))
        {
            break labels;
        }
        assert!(
            Instant::now() < deadline,
            "Timed out waiting for localhost model list"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(app.config.model, "manual-before-check");
    click(
        &ctx,
        &mut app,
        size,
        visible(&labels, "manual-before-check", size).rect.center(),
    );
    let labels = frame(&ctx, &mut app, size, vec![]);
    click(
        &ctx,
        &mut app,
        size,
        visible(&labels, "fixture/chat", size).rect.center(),
    );
    assert_eq!(app.config.model, "fixture/chat");
    assert!(commands.try_recv().is_err());
    let labels = frame(&ctx, &mut app, size, vec![]);
    click(
        &ctx,
        &mut app,
        size,
        visible(&labels, "Save AI settings", size).rect.center(),
    );
    assert!(
        matches!(commands.try_recv().unwrap(), ClientCommand::SaveAi(cfg) if cfg.model=="fixture/chat" && cfg.base_url==base)
    );
    worker.join().unwrap();
}

#[test]
fn toast_does_not_reflow_settings_and_can_be_dismissed() {
    let (mut app, _, _directory) = archived_app();
    let ctx = egui::Context::default();
    let size = egui::vec2(700., 730.);
    let draw = |app: &mut BuddyApp, events| {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.settings(ui));
                app.toasts.show(ctx);
            },
        );
        frame_labels(output)
    };
    let before = visible(&draw(&mut app, vec![]), "Save AI settings", size).rect;
    app.toasts.success("Settings saved");
    draw(&mut app, vec![]);
    let labels = draw(&mut app, vec![]);
    assert_eq!(visible(&labels, "Save AI settings", size).rect, before);
    let message = visible(&labels, "Settings saved", size);
    let close = labels
        .iter()
        .find(|lbl| {
            lbl.text == crate::phosphor::glyph("x")
                && (lbl.rect.center().y - message.rect.center().y).abs() < 10.
        })
        .unwrap()
        .rect
        .center();
    for pressed in [true, false] {
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(close),
                egui::Event::PointerButton {
                    pos: close,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ],
        );
    }
    assert!(
        !draw(&mut app, vec![])
            .iter()
            .any(|lbl| lbl.text == "Settings saved")
    );
}

#[test]
fn archive_snapshot_stays_above_scrollable_chat_and_sends_at_selected_time() {
    let (mut app, commands, _directory) = archived_app();
    let ctx = egui::Context::default();
    install_font(&ctx);
    ctx.style_mut(|s| s.spacing.item_spacing = egui::vec2(10.0, 8.0));
    let mut chat_heights = vec![];
    let mut send = Pos2::ZERO;
    for (width, height) in [(640., 480.), (1100., 820.), (1600., 960.)] {
        let size = egui::vec2(width, height);
        // Scroll areas and text edit resolve their geometry over successive passes.
        frame(&ctx, &mut app, size, vec![]);
        let labels = frame(&ctx, &mut app, size, vec![]);
        let chat = visible(&labels, "AI", size);
        for name in [
            "HP", "MP", "3/0/2", "796", "382", "A1 · 2", "A8 · 2", "1", "6", "N", "XPM 667",
        ] {
            assert!(
                visible(&labels, name, size).rect.bottom() < chat.rect.top(),
                "{name:?} must be above the chat, {size:?}"
            );
        }
        let composer = visible(&labels, "Ask about this match…", size);
        let footer = visible(&labels, "1/5", size);
        assert!(
            composer.rect.bottom() >= footer.rect.top() - 30.
                && composer.rect.bottom() <= footer.rect.top(),
            "Unused space below input at {size:?}"
        );
        let answer = labels
            .iter()
            .find(|l| l.text.contains("Observation from the recording."))
            .unwrap();
        assert!(answer.clip.top() >= chat.rect.bottom() - 2.);
        assert!(answer.clip.bottom() <= composer.rect.top() + 2.);
        chat_heights.push(answer.clip.height());
        send = visible(&labels, crate::phosphor::glyph("arrow-up"), size)
            .rect
            .center();
        assert!(
            !labels.iter().any(|l| l.text.ends_with("Retry")),
            "A completed reply offered Retry"
        );
    }
    assert!(
        chat_heights[0] >= 24.,
        "No readable message at minimum size: {chat_heights:?}"
    );
    assert!(
        chat_heights[1] > chat_heights[0] + 170. && chat_heights[2] > chat_heights[1] + 80.,
        "Unused space did not reach the transcript: {chat_heights:?}"
    );

    app.question = "What happened here?".into();
    let size = egui::vec2(1600., 960.);
    click(&ctx, &mut app, size, send);
    assert!(commands.try_iter().any(|cmd| matches!(cmd, ClientCommand::AskAi {
        match_id: Some(MATCH), cursor: Some(ReviewCursor { packet_id: 25, requested_clock: Some(t) }),
        question, ..
    } if t == REQUESTED && question == "What happened here?")));
    app.pending_questions[0].question = "Unacknowledged question line\n".repeat(100);
    let size = egui::vec2(640., 480.);
    frame(&ctx, &mut app, size, vec![]);
    let labels = frame(&ctx, &mut app, size, vec![]);
    visible(&labels, "Ask about this match…", size);
    visible(&labels, "N", size);
}

#[test]
fn clicking_combat_markers_seeks_the_correct_match_and_clock() {
    use crate::model::{LocalCombatEvent, LocalCombatKind, TavernInterval};
    let (mut app, commands, _directory) = archived_app();
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    let trace = &mut snapshot.selected.as_mut().unwrap().timeline;
    trace.events = vec![
        LocalCombatEvent {
            clock: 201.25,
            kind: LocalCombatKind::Kill,
            other_slot: Some(7),
        },
        LocalCombatEvent {
            clock: 506.5,
            kind: LocalCombatKind::Death,
            other_slot: None,
        },
    ];
    trace.tavern = vec![TavernInterval {
        start: 506.5,
        end: 525.0,
    }];
    let ctx = egui::Context::default();
    install_font(&ctx);
    for size in [egui::vec2(640., 480.), egui::vec2(1200., 820.)] {
        frame(&ctx, &mut app, size, vec![]);
        let labels = frame(&ctx, &mut app, size, vec![]);
        let kill = visible(&labels, crate::phosphor::glyph("sword"), size).rect;
        let death = visible(&labels, crate::phosphor::glyph("skull"), size).rect;
        assert!(kill.right() < death.left());
        visible(&labels, "Ask about this match…", size);
        for (button, clock) in [(kill, 201.25), (death, 506.5)] {
            click(&ctx, &mut app, size, button.center());
            assert!(
                commands
                    .try_iter()
                    .any(|c| matches!(c, ClientCommand::SeekMatch {
                match_id: MATCH, clock_seconds } if clock_seconds == clock))
            );
        }
    }
}

#[test]
fn close_combat_markers_open_a_menu_and_seek_the_chosen_event() {
    use crate::model::{LocalCombatEvent, LocalCombatKind};
    let (mut app, commands, _directory) = archived_app();
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    snapshot.selected.as_mut().unwrap().timeline.events = vec![
        LocalCombatEvent {
            clock: 201.25,
            kind: LocalCombatKind::Kill,
            other_slot: Some(7),
        },
        LocalCombatEvent {
            clock: 202.25,
            kind: LocalCombatKind::Death,
            other_slot: Some(8),
        },
    ];
    let ctx = egui::Context::default();
    install_font(&ctx);
    let size = egui::vec2(640., 480.);
    frame(&ctx, &mut app, size, vec![]);
    let labels = frame(&ctx, &mut app, size, vec![]);
    let group = visible(&labels, crate::phosphor::glyph("sword"), size)
        .rect
        .center();
    click(&ctx, &mut app, size, group);
    assert!(
        !commands
            .try_iter()
            .any(|cmd| matches!(cmd, ClientCommand::SeekMatch { .. }))
    );
    frame(&ctx, &mut app, size, vec![]);
    let menu = frame(&ctx, &mut app, size, vec![]);
    let first = format!(
        "{}  {}  Killed player in slot 7",
        crate::phosphor::glyph("sword"),
        clock_label(201.25)
    );
    let second = format!(
        "{}  {}  Killed by player in slot 8",
        crate::phosphor::glyph("skull"),
        clock_label(202.25)
    );
    assert!(visible(&menu, &first, size).rect.bottom() <= visible(&menu, &second, size).rect.top());
    click(
        &ctx,
        &mut app,
        size,
        visible(&menu, &second, size).rect.center(),
    );
    assert!(commands.try_iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SeekMatch {
            match_id: MATCH,
            clock_seconds: 202.25
        }
    )));
}

#[test]
fn failed_reply_keeps_partial_text_error_and_retry_when_raw_snapshot_is_opened() {
    let (mut app, commands, _directory) = archived_app();
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    let job = &mut snapshot.ai_requests[0];
    job.answer = "Partial response".into();
    job.error = Some("Connection interrupted".into());
    job.status = "failed".into();
    let ctx = egui::Context::default();
    let size = egui::vec2(1100., 820.);
    frame(&ctx, &mut app, size, vec![]);
    let before = frame(&ctx, &mut app, size, vec![]);
    visible(&before, "Partial response", size);
    visible(&before, "Connection interrupted", size);
    let retry = format!("{} Retry", crate::phosphor::glyph("arrow-clockwise"));
    click(
        &ctx,
        &mut app,
        size,
        visible(&before, &retry, size).rect.center(),
    );
    assert!(
        commands.try_iter().any(
            |cmd| matches!(cmd, ClientCommand::RetryAi { request_id } if request_id == "first")
        )
    );
    click(
        &ctx,
        &mut app,
        size,
        visible(&before, "Raw snapshot", size).rect.center(),
    );
    assert!(app.raw_snapshot_open);
    frame(&ctx, &mut app, size, vec![]);
    let after = frame(&ctx, &mut app, size, vec![]);
    assert!(
        after.iter().any(|l| l.text.contains("\"abilities\"")),
        "Inspector did not display packet JSON"
    );
    assert_eq!(
        visible(&before, "Ask about this match…", size).rect,
        visible(&after, "Ask about this match…", size).rect
    );
}

fn replay_frame(ctx: &egui::Context, app: &mut BuddyApp, events: Vec<egui::Event>) -> Vec<Label> {
    let id = egui::ViewportId::from_hash_of("dk2b_archive");
    let mut input = egui::RawInput {
        viewport_id: id,
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(430., 680.))),
        events,
        ..Default::default()
    };
    input.viewports.insert(
        id,
        egui::ViewportInfo {
            parent: Some(egui::ViewportId::ROOT),
            ..Default::default()
        },
    );
    frame_labels(ctx.run(input, |ctx| app.archive_panel(ctx)))
}

fn replay_click(ctx: &egui::Context, app: &mut BuddyApp, label: &str) {
    let size = egui::vec2(430., 680.);
    let labels = replay_frame(ctx, app, vec![]);
    let pos = visible(&labels, label, size).rect.center();
    for pressed in [true, false] {
        replay_frame(
            ctx,
            app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ],
        );
    }
}

#[test]
fn archive_overlay_refresh_pins_its_cursor_ignores_other_replies_and_preserves_recorded_plan() {
    use crate::model::{OverlayPlan, PurchaseOption, ReplayRun};
    let (mut app, commands, _dir) = archived_app();
    let plan = |reason: &str| OverlayPlan {
        hero: "sniper".into(),
        purchases: vec![PurchaseOption {
            item: "blink".into(),
            reason: reason.into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let snap = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    snap.overlay_plan = Some(plan("Live plan"));
    snap.live_match_id = Some(999);
    let detail = snap.selected.as_mut().unwrap();
    detail.replay.recorded = Some(plan("Recorded at the first cursor"));
    let ctx = egui::Context::default();
    let desktop = egui::vec2(1200., 820.);
    let size = egui::vec2(430., 680.);
    frame(&ctx, &mut app, desktop, vec![]);
    let labels = frame(&ctx, &mut app, desktop, vec![]);
    click(
        &ctx,
        &mut app,
        desktop,
        visible(&labels, "Archive overlay", desktop).rect.center(),
    );
    assert!(app.archive_overlay.is_some());
    assert!(
        commands.try_recv().is_err(),
        "Opening the recorded view contacted AI"
    );
    let first = replay_frame(&ctx, &mut app, vec![]);
    visible(&first, "Recorded at the first cursor", size);
    assert!(!first.iter().any(|l| l.text == "Live plan"));
    let refresh = format!("{} Refresh", crate::phosphor::glyph("arrow-clockwise"));

    app.review_target = Some(MatchSelection {
        id: MATCH,
        clock: Some(800.),
    });
    replay_click(&ctx, &mut app, &refresh);
    assert!(
        commands.try_recv().is_err(),
        "Refresh consumed the old packet while a seek was in flight"
    );
    let snap = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    let selected = snap.selected.as_mut().unwrap();
    selected.packet_id = 45;
    selected.clock = Some(799.);
    selected.requested_clock = Some(800.);
    selected.replay.recorded = Some(plan("Recorded at the second cursor"));
    let before = replay_frame(&ctx, &mut app, vec![]);
    visible(&before, "Recorded at the first cursor", size);
    replay_click(&ctx, &mut app, &refresh);
    let ClientCommand::SimulateOverlay {
        match_id,
        request_id,
        cursor,
    } = commands.try_recv().unwrap()
    else {
        panic!("Archive sent a live command");
    };
    assert_eq!(
        (match_id, cursor.packet_id, cursor.requested_clock),
        (MATCH, 45, Some(800.))
    );
    assert!(commands.try_recv().is_err());
    let mut result = ReplayRun {
        request_id: "another window".into(),
        match_id,
        cursor,
        pending: false,
        plan: Some(plan("Recalculated at the second cursor")),
        error: None,
    };
    app.archive_overlay.as_mut().unwrap().receive(&result);
    let waiting = replay_frame(&ctx, &mut app, vec![]);
    assert!(!waiting.iter().any(|l| l.text.starts_with("Recalculated")));
    // A seek in the main window during inference must not replace the frozen inputs.
    app.review_target.as_mut().unwrap().clock = Some(811.);
    result.request_id = request_id;
    app.archive_overlay.as_mut().unwrap().receive(&result);
    visible(
        &replay_frame(&ctx, &mut app, vec![]),
        "Recalculated at the second cursor",
        size,
    );
    replay_click(&ctx, &mut app, "Recorded");
    visible(
        &replay_frame(&ctx, &mut app, vec![]),
        "Recorded at the second cursor",
        size,
    );
    assert_eq!(
        app.snapshot.as_ref().unwrap().overlay_plan,
        Some(plan("Live plan"))
    );
    assert!(commands.try_recv().is_err());
}

#[test]
fn archive_refresh_without_ai_still_updates_rust_metrics_and_failed_simulation_can_retry() {
    let (mut app, commands, _dir) = archived_app();
    let ctx = egui::Context::default();
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    snapshot.overlay_ai_enabled = false;
    let first = snapshot.selected.as_ref().unwrap().clone();
    app.open_archive_overlay(&ctx, &first);
    let size = egui::vec2(430., 680.);
    let refresh = format!("{} Refresh", crate::phosphor::glyph("arrow-clockwise"));
    let next = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap())
        .selected
        .as_mut()
        .unwrap();
    next.packet_id += 1;
    next.replay.farm.gpm = Some(637.);
    replay_click(&ctx, &mut app, &refresh);
    let labels = replay_frame(&ctx, &mut app, vec![]);
    visible(&labels, "637", size);
    visible(&labels, "AI is off in Settings.", size);
    assert!(commands.try_recv().is_err());
    std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).overlay_ai_enabled = true;
    replay_click(&ctx, &mut app, &refresh);
    let ClientCommand::SimulateOverlay {
        request_id,
        match_id,
        cursor,
    } = commands.try_recv().unwrap()
    else {
        panic!("Not a simulation")
    };
    let failed = crate::model::ReplayRun {
        request_id: request_id.clone(),
        match_id,
        cursor,
        pending: false,
        plan: None,
        error: Some("Provider unavailable".into()),
    };
    app.archive_overlay.as_mut().unwrap().receive(&failed);
    visible(
        &replay_frame(&ctx, &mut app, vec![]),
        "Provider unavailable",
        size,
    );
    replay_click(&ctx, &mut app, &refresh);
    assert!(
        matches!(commands.try_recv(),Ok(ClientCommand::SimulateOverlay{request_id:id,cursor:retry,..}) if id!=request_id && retry==cursor)
    );
}

#[test]
fn archive_actions_fit_both_languages_at_the_minimum_window_width() {
    let (mut app, _commands, _dir) = archived_app();
    let ctx = egui::Context::default();
    let size = egui::vec2(640., 480.);
    for (language, raw, overlay) in [
        (Language::English, "Raw snapshot", "Archive overlay"),
        (Language::Russian, "Исходные данные", "Архивный оверлей"),
    ] {
        app.apply_language(&ctx, language);
        frame(&ctx, &mut app, size, vec![]);
        let page = frame(&ctx, &mut app, size, vec![]);
        let raw = visible(&page, raw, size).rect;
        let overlay = visible(&page, overlay, size).rect;
        assert!(!raw.intersects(overlay));
    }
}

#[test]
fn sending_report_from_history_freezes_the_displayed_packet_and_chat_choice() {
    let size = egui::vec2(1280., 780.);
    for include_chat in [true, false] {
        let (mut app, commands, _dir) = archived_app();
        let ctx = egui::Context::default();
        std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).report_endpoint =
            iroh::SecretKey::generate().public().to_string();
        frame(&ctx, &mut app, size, vec![]);
        let initial = frame(&ctx, &mut app, size, vec![]);
        click(
            &ctx,
            &mut app,
            size,
            visible(&initial, "Report", size).rect.center(),
        );
        frame(&ctx, &mut app, size, vec![]);
        let form = frame(&ctx, &mut app, size, vec![]);
        let hint = visible(&form, "What happened at this moment?", size);
        if !include_chat {
            click(
                &ctx,
                &mut app,
                size,
                visible(&form, "Include my AI chat for this match", size)
                    .rect
                    .center(),
            );
        }
        click(&ctx, &mut app, size, hint.rect.center());
        frame(
            &ctx,
            &mut app,
            size,
            vec![egui::Event::Text("Why this item?".into())],
        );
        // A refreshed selection arrived while the player was writing.
        let newer = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap())
            .selected
            .as_mut()
            .unwrap();
        newer.packet_id = 26;
        newer.requested_clock = Some(REQUESTED + 1.);
        let ready = frame(&ctx, &mut app, size, vec![]);
        click(
            &ctx,
            &mut app,
            size,
            visible(&ready, "Send report", size).rect.center(),
        );
        let ClientCommand::SendReport(draft) = commands.try_recv().unwrap() else {
            panic!("expected report")
        };
        assert_eq!(draft.match_id, MATCH);
        assert_eq!(
            draft.cursor,
            ReviewCursor {
                packet_id: 25,
                requested_clock: Some(REQUESTED)
            }
        );
        assert_eq!(draft.comment, "Why this item?");
        assert_eq!(draft.include_chat, include_chat);
    }
}
