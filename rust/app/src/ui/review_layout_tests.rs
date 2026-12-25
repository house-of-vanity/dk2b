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
pub(super) fn archived_app() -> (BuddyApp, Receiver<ClientCommand>, tempfile::TempDir) {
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
        offline_replay: Default::default(),
        offline_replay_progress: None,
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
        dev_mode: true,
        protocol_version: crate::model::PROTOCOL_VERSION,
        overlay_ai_enabled: true,
        ai_requests: vec![job],
        matches: vec![summary.clone()],
        selected: Some(MatchDetail {
            analytics_pending: false,
            offline_stats: None,
            offline_chat: None,
            recommendation_history: Default::default(),
            activity: Default::default(),
            death_analytics: Default::default(),
            graphs: Default::default(),
            combat: Default::default(),
            snapshot_bytes: Some(12_300_000),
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
        browsing_matches: false,
        seek_pending: false,
        last_seek: Instant::now(),
        raw_snapshot_open: false,
        archive_overlay: None,
        pending_questions: vec![],
        last_refresh: Instant::now(),
        toasts: Default::default(),
        hotkeys: None,
        tray: None,
        menu_events: mpsc::channel().1,
        exit_requested: Default::default(),
        icons: crate::icons::Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        }),
        chat_text: crate::chat_text::ChatText::new(directory.path().into()),
        prefs: OverlayPrefs {
            scale_percent: [100, 100],
            ..Default::default()
        },
        saved_prefs: OverlayPrefs::default(),
        prefs_path: directory.path().join("ui.json"),
        prefs_checked: Instant::now(),
        prefs_write: None,
        pause_review: Default::default(),
        overlay_chat: false,
        overlay_size: egui::vec2(360.0, 300.0),
        overlay_spell_slots: 4,
        visual_proof: false,
        test_preview: false,
        native_opacity: Default::default(),
        dev_note: Default::default(),
        overlay_editor: Default::default(),
        last_overlay_tasks: None,
        vulkan: vulkan::State::new(crate::config::Config {
            port: 0,
            ..Default::default()
        }),
    };
    (app, commands, directory)
}

struct Label {
    text: String,
    rect: Rect,
    clip: Rect,
}

#[test]
fn desktop_version_stays_beside_title_and_header_controls_fit() {
    for width in [640.0, 1120.0] {
        for language in [Language::English, Language::Russian, Language::Japanese] {
            let (mut app, _commands, _directory) = archived_app();
            app.tab = Tab::Settings;
            let ctx = egui::Context::default();
            app.apply_language(&ctx, language);
            let size = egui::vec2(width, 480.0);
            let mut labels = Vec::new();
            for _ in 0..2 {
                labels = frame_labels(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::TopBottomPanel::top("header").show(ctx, |ui| app.top_bar(ui));
                    },
                ));
            }
            let title = visible(&labels, "DK2B", size);
            let version = visible(&labels, concat!("v", env!("CARGO_PKG_VERSION")), size);
            assert!(version.rect.left() > title.rect.right());
            assert!((version.rect.center().y - title.rect.center().y).abs() < 5.0);
            for label in &labels {
                assert!(
                    label
                        .clip
                        .intersect(Rect::from_min_size(Pos2::ZERO, size))
                        .expand(1.0)
                        .contains_rect(label.rect),
                    "Header label clipped: {} in {width}px",
                    label.text
                );
            }
        }
    }
}

fn frame(
    ctx: &egui::Context,
    app: &mut BuddyApp,
    size: Vec2,
    events: Vec<egui::Event>,
) -> Vec<Label> {
    frame_at(ctx, app, size, events, None)
}

fn frame_at(
    ctx: &egui::Context,
    app: &mut BuddyApp,
    size: Vec2,
    events: Vec<egui::Event>,
    time: Option<f64>,
) -> Vec<Label> {
    let output = ctx.run(
        egui::RawInput {
            time,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        },
        |ctx| {
            egui::TopBottomPanel::top("header").show(ctx, |ui| app.top_bar(ui));
            app.status_bar(ctx);
            if let Some(snapshot) = app.snapshot.clone()
                && let Some(command) = app.party_ui.footer(ctx, &snapshot.party, &mut app.icons)
            {
                app.send(ClientCommand::Party(command));
            }
            egui::CentralPanel::default().show(ctx, |ui| match app.tab {
                Tab::OverlayEditor => app.overlay_editor_page(ui),
                Tab::History => app.history(ui),
                Tab::Live => app.shared_live(ui),
                Tab::Settings => {
                    app.settings(ui);
                }
            });
        },
    );
    frame_labels(output)
}

fn floating_chat_rects(ctx: &egui::Context) -> (Rect, Rect, bool, f32) {
    ctx.data(|d| d.get_temp(egui::Id::new("floating-chat-bounds")))
        .unwrap()
}
fn settle_chat(ctx: &egui::Context, app: &mut BuddyApp, size: Vec2) -> Vec<Label> {
    let mut labels = Vec::new();
    for _ in 0..15 {
        labels = frame(ctx, app, size, vec![]);
    }
    labels
}
fn open_floating_chat(ctx: &egui::Context, app: &mut BuddyApp, size: Vec2) -> Vec<Label> {
    let (icon, _, expanded, _) = floating_chat_rects(ctx);
    assert!(!expanded);
    click(ctx, app, size, icon.center());
    let labels = settle_chat(ctx, app, size);
    assert!(floating_chat_rects(ctx).2, "floating button did not open");
    labels
}

#[test]
fn live_overview_has_floating_chat_and_preserves_draft() {
    use crate::model::{OverlayPlan, PurchaseOption};
    for size in [egui::vec2(640., 480.), egui::vec2(1200., 760.)] {
        let (mut app, _commands, _dir) = archived_app();
        app.tab = Tab::Live;
        let s = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
        s.live = Some(s.selected.as_ref().unwrap().latest.clone());
        s.live_match_id = Some(MATCH);
        s.overlay_plan = Some(OverlayPlan {
            hero: "sniper".into(),
            purchases: ["blink", "black_king_bar", "refresher", "force_staff"]
                .into_iter()
                .map(|item| PurchaseOption {
                    item: item.into(),
                    cost: 2250,
                    reason: "A long explanation. ".repeat(50),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        });
        let ctx = egui::Context::default();
        frame(&ctx, &mut app, size, vec![]);
        let base = frame(&ctx, &mut app, size, vec![]);
        assert!(!base.iter().any(|l| l.text == "Ask about this match…"));
        visible(&base, "Sniper", size);
        assert!(!base.iter().any(|label| label.text == "Assistant"));
        if size.x > 1000. {
            for name in ["Blink", "Black King Bar", "Refresher", "Force Staff"] {
                visible(&base, name, size);
            }
        }
        let open = open_floating_chat(&ctx, &mut app, size);
        visible(&open, "Assistant", size);
        let input = visible(&open, "Ask about this match…", size).rect;
        assert!(floating_chat_rects(&ctx).1.contains_rect(input));
        click(&ctx, &mut app, size, input.center());
        frame(
            &ctx,
            &mut app,
            size,
            vec![egui::Event::Text("live draft".into())],
        );
        assert_eq!(app.question, "live draft");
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
        let closed = settle_chat(&ctx, &mut app, size);
        assert!(!closed.iter().any(|l| l.text == "Assistant"));
        assert!(!closed.iter().any(|l| l.text == "Ask about this match…"));
        assert_eq!(app.question, "live draft");
        visible(&closed, "Sniper", size);
    }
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

#[test]
fn purchase_card_descenders_and_prices_fit_at_fractional_dpi() {
    use crate::model::{OverlayPlan, PurchaseOption};
    let (mut app, _commands, _dir) = archived_app();
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    let raw = snapshot.selected.as_ref().unwrap().latest.clone();
    snapshot.overlay_plan = Some(OverlayPlan {
        hero: "sniper".into(),
        purchases: ["kaya", "null_talisman", "aether_lens", "dagon"]
            .into_iter()
            .map(|item| PurchaseOption {
                item: item.into(),
                cost: 2000,
                reason: "detail".into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    });
    let ctx = egui::Context::default();
    install_font(&ctx);
    for dpi in [1., 1.25, 1.5, 2.] {
        for width in [620., 1180.] {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 360.))),
                ..Default::default()
            };
            input
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(dpi);
            let result = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let grid = crate::overlay_dashboard::desktop_shop::Grid::new(ui);
                    crate::overlay_dashboard::desktop_shop::show(
                        ui,
                        &grid,
                        snapshot,
                        &raw,
                        &mut app.icons,
                        &app.chat_text,
                        true,
                    );
                });
            });
            let mut names = Vec::new();
            let mut prices = Vec::new();
            let mut details = Vec::new();
            for shape in result.shapes {
                if let Shape::Text(text) = shape.shape {
                    let ink = text.galley.mesh_bounds.translate(text.pos.to_vec2());
                    let label = text.galley.job.text.as_str();
                    if ["Kaya", "Null Talisman", "Aether Lens", "Dagon"].contains(&label) {
                        assert!(
                            shape.clip_rect.contains_rect(ink),
                            "{label}: {ink:?} vs {:?} at {dpi}x",
                            shape.clip_rect
                        );
                        names.push(ink);
                    } else if label.starts_with(crate::phosphor::glyph("coins"))
                        && label.contains("2000")
                    {
                        prices.push(ink);
                    } else if label == "detail" {
                        details.push(ink);
                    }
                }
            }
            assert_eq!((names.len(), prices.len(), details.len()), (4, 4, 4));
            for ((name, price), detail) in names.into_iter().zip(prices).zip(details) {
                assert!(
                    name.bottom() <= price.top() && price.bottom() <= detail.top(),
                    "overlapping lines at {dpi}x"
                );
            }
        }
    }
}

#[test]
fn desktop_percent_fields_drag_in_both_directions_without_reflow() {
    let (mut app, _commands, _dir) = archived_app();
    app.tab = Tab::Settings;
    let ctx = egui::Context::default();
    install_font(&ctx);
    let size = egui::vec2(640., 480.);
    frame(&ctx, &mut app, size, vec![]);
    for (icon, label, dx) in [("drop", "22%", 18.), ("arrows-out", "100%", -18.)] {
        let labels = frame(&ctx, &mut app, size, vec![]);
        let prefix = format!("{}  ", crate::phosphor::glyph(icon));
        // Transparency has a second shortcut in the window toolbar.
        let pos = labels
            .iter()
            .rev()
            .find(|l| l.text == format!("{prefix}{label}"))
            .unwrap()
            .rect
            .center();
        let dest = pos + egui::vec2(dx, 0.);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(
            &ctx,
            &mut app,
            size,
            vec![egui::Event::PointerMoved(pos), press(pos, true)],
        );
        frame(&ctx, &mut app, size, vec![egui::Event::PointerMoved(dest)]);
        frame(&ctx, &mut app, size, vec![press(dest, false)]);
        let after = frame(&ctx, &mut app, size, vec![]);
        assert_eq!(
            visible(&labels, "Scale", size).rect,
            visible(&after, "Scale", size).rect
        );
    }
    assert!(app.prefs.opacity < 0.78);
    assert!(app.prefs.scale_percent[0] < 100);
    assert_eq!(app.prefs.scale_percent[1], 100);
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
        .unwrap_or_else(|| {
            panic!(
                "{name:?} missing or clipped at {size:?}, found {:?}",
                labels
                    .iter()
                    .filter(|l| l.text == name)
                    .map(|l| (l.rect, l.clip))
                    .collect::<Vec<_>>()
            )
        })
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

#[test]
fn developer_badge_and_note_popup_preserve_overlay_geometry_and_cancel_the_mark() {
    for vulkan in [false, true] {
        let (mut app, commands, _dir) = archived_app();
        app.interactive = true;
        app.prefs.scale_percent = [100, 100];
        let s = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
        s.live_match_id = Some(MATCH);
        s.live = Some(s.selected.as_ref().unwrap().latest.clone());
        s.dev_mode = false;
        let ctx = egui::Context::default();
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("vulkan_backend"), vulkan));
        let size = egui::vec2(480., 600.);
        let before = overlay_layout(&ctx, &mut app, size, vec![]);
        std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).dev_mode = true;
        let marked = overlay_layout(&ctx, &mut app, size, vec![]);
        assert_eq!(before.height, marked.height);
        for label in &before.labels {
            assert!(
                marked
                    .labels
                    .iter()
                    .any(|l| l.text == label.text && l.rect == label.rect),
                "Dev mode moved {}",
                label.text
            );
        }
        let beta = visible(&marked.labels, "β", size).rect.center();
        let beta_target = Rect::from_center_size(beta, egui::vec2(18., 16.));
        let tp = visible(&marked.labels, crate::phosphor::glyph("minus"), size).rect;
        let draft = visible(&marked.labels, crate::phosphor::glyph("users"), size).rect;
        assert!(beta_target.top() > tp.bottom());
        assert!(
            beta_target.right() < draft.left() && beta_target.y_range().contains(draft.center().y),
            "Note {beta_target:?}, draft {draft:?}, teleport {tp:?}, Vulkan {vulkan}"
        );
        for pressed in [true, false] {
            overlay_layout(
                &ctx,
                &mut app,
                size,
                vec![
                    egui::Event::PointerMoved(beta),
                    egui::Event::PointerButton {
                        pos: beta,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        let pending = commands
            .try_iter()
            .find_map(|cmd| {
                if let ClientCommand::SaveDevNote {
                    id,
                    match_id,
                    clock,
                    comment,
                } = cmd
                {
                    Some((id, match_id, clock, comment))
                } else {
                    None
                }
            })
            .expect("Click must create a note immediately");
        assert_eq!(pending.1, MATCH);
        assert_eq!(pending.2, Some(760.));
        assert!(pending.3.is_empty());
        let popup = overlay_layout(&ctx, &mut app, size, vec![]);
        assert_eq!(popup.height, marked.height);
        let cancel = visible(&popup.labels, "Cancel note", size).rect.center();
        for pressed in [true, false] {
            overlay_layout(
                &ctx,
                &mut app,
                size,
                vec![
                    egui::Event::PointerMoved(cancel),
                    egui::Event::PointerButton {
                        pos: cancel,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        assert!(
            commands
                .try_iter()
                .any(|cmd| matches!(cmd,ClientCommand::DeleteDevNote(id) if id==pending.0))
        );
        // A second click on the open badge must finish the same mark, not create a duplicate.
        let click = |app: &mut BuddyApp| {
            for pressed in [true, false] {
                overlay_layout(
                    &ctx,
                    app,
                    size,
                    vec![
                        egui::Event::PointerMoved(beta),
                        egui::Event::PointerButton {
                            pos: beta,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
        };
        overlay_layout(&ctx, &mut app, size, vec![]);
        click(&mut app);
        overlay_layout(&ctx, &mut app, size, vec![]);
        overlay_layout(&ctx, &mut app, size, vec![egui::Event::Text("ward".into())]);
        click(&mut app);
        let updates: Vec<_> = commands.try_iter().collect();
        let id = updates
            .iter()
            .find_map(|cmd| match cmd {
                ClientCommand::SaveDevNote { id, comment, .. } if comment.is_empty() => Some(id),
                _ => None,
            })
            .unwrap();
        assert!(updates.iter().any(|cmd| matches!(cmd, ClientCommand::SaveDevNote { id: saved, comment, .. } if saved == id && comment == "ward")));
        assert!(
            updates
                .iter()
                .any(|cmd| matches!(cmd, ClientCommand::FinishDevNote(saved) if saved == id))
        );
        assert_eq!(updates.iter().filter(|cmd| matches!(cmd, ClientCommand::SaveDevNote { comment, .. } if comment.is_empty())).count(), 1, "{updates:?}");
    }
}

#[test]
fn developer_controls_expand_together_and_normal_history_hides_diagnostics() {
    for size in [egui::vec2(640., 480.), egui::vec2(1120., 780.)] {
        let (mut app, _commands, _dir) = archived_app();
        app.tab = Tab::Settings;
        let ctx = egui::Context::default();
        frame(&ctx, &mut app, size, vec![]);
        let enabled = frame(&ctx, &mut app, size, vec![]);
        for key in ["History limit", "Record matches"] {
            visible(&enabled, key, size);
        }
        let stable = visible(&enabled, "Scale", size).rect;
        // The standalone Dota settings intentionally scroll at short heights;
        // the host-owned General layout is checked separately without scrolling.
        if size.y < 500. {
            let scroll = |dy| {
                vec![
                    egui::Event::PointerMoved(egui::pos2(size.x * 0.75, size.y * 0.6)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0., dy),
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            };
            frame(&ctx, &mut app, size, scroll(-500.));
            let mut bottom = vec![];
            for _ in 0..24 {
                bottom = frame(&ctx, &mut app, size, vec![]);
            }
            visible(&bottom, "Report Server Endpoint", size);
            frame(&ctx, &mut app, size, scroll(500.));
            for _ in 0..24 {
                frame(&ctx, &mut app, size, vec![]);
            }
        } else {
            visible(&enabled, "Report Server Endpoint", size);
        }
        assert!(
            !enabled
                .iter()
                .any(|l| l.text == "Waiting for Dota Vulkan · restart Dota")
        );
        std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).dev_mode = false;
        let mut off = vec![];
        for _ in 0..24 {
            off = frame(&ctx, &mut app, size, vec![]);
        }
        assert_eq!(visible(&off, "Scale", size).rect, stable);
        assert!(!off.iter().any(|l| l.text == "Report Server Endpoint"));
        visible(&off, "Record matches", size);
        visible(&off, "History limit", size);
        app.tab = Tab::History;
        let normal = frame(&ctx, &mut app, size, vec![]);
        assert!(
            normal
                .iter()
                .any(|l| l.text == crate::phosphor::glyph("desktop"))
        );
        assert!(!app.raw_snapshot_open);
    }
}

fn overlay_layout(
    ctx: &egui::Context,
    app: &mut BuddyApp,
    size: Vec2,
    events: Vec<egui::Event>,
) -> OverlayLayout {
    let overlay = egui::ViewportId::from_hash_of("doka_overlay");
    crate::overlay_scale::configure(ctx, overlay, app.prefs.scale());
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
    let output = ctx.run(input, |ctx| height = app.overlay_panel(ctx).y);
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
fn vulkan_recommendation_icons_show_each_category_on_hover() {
    use crate::model::{BuildPurpose, OverlayPlan};
    let (mut app, _commands, _dir) = archived_app();
    app.interactive = true;
    app.prefs.shop_expanded = true;
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    snapshot.live_match_id = Some(MATCH);
    snapshot.live = Some(snapshot.selected.as_ref().unwrap().latest.clone());
    snapshot.overlay_plan = Some(OverlayPlan {
        selected_intent: "self".into(),
        ..Default::default()
    });
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(true);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("vulkan_backend"), true));
    crate::i18n::install(&ctx, Language::Russian);
    let size = egui::vec2(1280., 720.);
    let mut time = 0.;
    let mut frame = |events| {
        time += 0.2;
        frame_labels(ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events,
                time: Some(time),
                ..Default::default()
            },
            |ctx| {
                app.overlay_panel(ctx);
            },
        ))
    };
    frame(vec![]);
    let hud = frame(vec![]);
    for purpose in BuildPurpose::SHOP_FOCUSES {
        let icon = visible(&hud, crate::phosphor::glyph(purpose.icon()), size).rect;
        frame(vec![egui::Event::PointerMoved(icon.center())]);
        frame(vec![]);
        let labels = frame(vec![]);
        let name = purpose.label(Language::Russian);
        let tip = visible(&labels, name, size).rect;
        assert!(tip.distance_to_pos(icon.center()) < 36., "{name}");
        assert_eq!(labels.iter().filter(|l| l.text == name).count(), 1);
    }
}

#[test]
fn vulkan_farm_hover_has_an_opaque_compact_card_outside_the_hud() {
    let (mut app, _commands, _dir) = archived_app();
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    snapshot.live_match_id = Some(MATCH);
    snapshot.live = Some(snapshot.selected.as_ref().unwrap().latest.clone());
    snapshot.metrics.gpm = Some(130.);
    app.prefs.opacity = 0.4;
    app.interactive = true;
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(true);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("vulkan_backend"), true));
    let size = egui::vec2(1280., 720.);
    let mut draw = |events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ctx| {
                app.overlay_panel(ctx);
            },
        )
    };
    let _ = draw(vec![]);
    let labels = frame_labels(draw(vec![]));
    let source = visible(&labels, "GPM 130", size).rect.center();
    let _ = draw(vec![egui::Event::PointerMoved(source)]);
    let mut output = draw(vec![]);
    for _ in 0..15 {
        output = draw(vec![]);
    }
    let frame = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Rect(r) if r.fill == Color32::from_rgb(16, 23, 32) => Some(r.rect),
            _ => None,
        })
        .expect("opaque HUD tooltip");
    let hud = ctx
        .data(|d| d.get_temp::<Rect>(egui::Id::new(("hud_bounds", egui::ViewportId::ROOT))))
        .unwrap();
    assert!(!hud.intersects(frame));
    assert!((frame.width() - 196.).abs() < 1.);
    let labels = frame_labels(output);
    for title in ["Per minute", "Gold", "XP", "You"] {
        assert!(frame.contains_rect(visible(&labels, title, size).rect));
    }
}

#[test]
fn hud_last_players_mana_clears_the_purchase_heading() {
    use crate::team_state::{TeamFrame, TeamMember};
    let (mut app, _commands, _dir) = archived_app();
    let size = egui::vec2(900., 800.);
    for compact in [true, false] {
        app.prefs.compact = compact;
        for scale in [100, 150, 250] {
            app.prefs.scale_percent = [scale, scale];
            let ctx = egui::Context::default();
            for players in [3, 5] {
                let s = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
                s.live_match_id = Some(MATCH);
                s.live = Some(s.selected.as_ref().unwrap().latest.clone());
                s.teammates = (1..players)
                    .map(|i| TeamMember {
                        endpoint_id: i.to_string(),
                        nickname: format!("P{i}"),
                        stale: false,
                        proximity_trend: None,
                        frame: TeamFrame::from_gsi(
                            &json!({"map":{"matchid":"123","clock_time":760},
                        "player":{"steamid":i+10,"team_name":"radiant"},
                        "hero":{"name":"npc_dota_hero_lion","mana":210+i,"max_mana":500}}),
                        )
                        .unwrap(),
                    })
                    .collect();
                let hud = overlay_layout(&ctx, &mut app, size, vec![]);
                let mana = visible(&hud.labels, &(210 + players - 1).to_string(), size);
                let heading = visible(&hud.labels, "Recommendations", size);
                assert!(mana.clip.expand(0.5).contains_rect(mana.rect));
                assert!(mana.rect.bottom() < heading.rect.top());
            }
        }
    }
}

#[test]
fn idle_hud_lists_self_first_without_redundant_labels_or_offline_contacts() {
    use crate::model::PartyPeer;
    let (mut app, _commands, _dir) = archived_app();
    for compact in [true, false] {
        app.prefs.compact = compact;
        let s = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
        s.live = None;
        s.party.endpoint_id = "self".into();
        s.party.nickname = "Local".into();
        s.party.invisible = true;
        s.party.contacts = [("Other", true), ("Hidden", false)]
            .map(|(name, online)| PartyPeer {
                endpoint_id: name.into(),
                nickname: name.into(),
                online,
                ..Default::default()
            })
            .into();
        let size = egui::vec2(480., 400.);
        let hud = overlay_layout(&egui::Context::default(), &mut app, size, vec![]);
        let me = visible(&hud.labels, "Local", size).rect;
        let peer = visible(&hud.labels, "Other", size).rect;
        assert!(me.bottom() < peer.top());
        assert!(
            !hud.labels
                .iter()
                .any(|l| l.text.contains("Online contacts") || l.text.contains("· You"))
        );
        assert!((me.left() - peer.left()).abs() < 1.);
        assert!((peer.center().y - me.center().y - 24.).abs() < 1.);
        assert!(!hud.labels.iter().any(|l| l.text.contains("Hidden")));
    }
}

#[test]
fn teammate_cooldown_repaints_without_a_plan_and_archive_uses_its_own_view() {
    use crate::team_state::{TeamFrame, TeamMember};
    let (mut app, _commands, _dir) = archived_app();
    let teammate = |cd: f64| {
        TeamMember {
        proximity_trend: None,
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
        assert!(!labels.iter().any(|label| label.text == "Purple"));
        let mana = visible(labels, "600", size);
        let timer = labels
            .iter()
            .filter(|label| {
                label.text == expected && (label.rect.center().y - mana.rect.center().y).abs() <= 9.
            })
            .max_by(|a, b| a.rect.right().total_cmp(&b.rect.right()))
            .expect("Right-hand player timer");
        assert_eq!(timer.text, expected);
        assert!(timer.clip.expand(1.).contains_rect(timer.rect));
    };
    expect_timer(&initial, OVERLAY_SIZE, "120");
    assert!(
        !initial
            .iter()
            .any(|l| l.text == "Black Hole" || l.text == "Ultimate only")
    );
    std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).teammates = vec![teammate(30.0)];
    expect_timer(&overlay_frame(&ctx, &mut app, vec![]).0, OVERLAY_SIZE, "30");
    std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).teammates[0].stale = true;
    let stale = overlay_frame(&ctx, &mut app, vec![]).0;
    let peer_timer = visible(&initial, "120", OVERLAY_SIZE);
    assert!(
        stale
            .iter()
            .any(|l| l.text == "—" && (l.rect.center().y - peer_timer.rect.center().y).abs() < 9.)
    );
    assert!(!stale.iter().any(|l| l.text == "30"));
    let size = egui::vec2(1200.0, 820.0);
    let ctx = egui::Context::default();
    frame(&ctx, &mut app, size, vec![]);
    let archive = frame(&ctx, &mut app, size, vec![]);
    let header_y = visible(&archive, crate::phosphor::glyph("code"), size)
        .rect
        .center()
        .y;
    let team_icon = archive
        .iter()
        .find(|l| {
            l.text == crate::phosphor::glyph("users") && (l.rect.center().y - header_y).abs() < 4.
        })
        .unwrap();
    click(&ctx, &mut app, size, team_icon.rect.center());
    frame(&ctx, &mut app, size, vec![]);
    expect_timer(
        &frame(&ctx, &mut app, size, vec![]),
        size,
        crate::phosphor::glyph("check"),
    );
}

#[test]
fn overlay_drag_starts_on_dashboard_text_empty_space_and_frame_padding() {
    use egui::PointerButton::{Primary, Secondary};
    let (mut app, _commands, _directory) = archived_app();
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    snapshot.live = Some(snapshot.selected.as_ref().unwrap().latest.clone());
    snapshot.live_match_id = Some(MATCH);
    snapshot.party.nickname = "Test".into();
    app.interactive = true;
    let ctx = egui::Context::default();
    let layout = overlay_layout(&ctx, &mut app, OVERLAY_SIZE, vec![]);
    let farm = visible(&layout.labels, "745", OVERLAY_SIZE).rect.center();
    let panel = layout
        .rectangles
        .iter()
        .find(|rect| rect.left() < 3.0 && rect.top() < 3.0 && rect.contains(farm))
        .expect("Missing painted overlay frame");
    let margin = egui::pos2(panel.left() + 1.0, farm.y);
    let stats = layout
        .labels
        .iter()
        .find(|l| l.text.starts_with("GPM "))
        .unwrap();
    let empty = egui::pos2(panel.center().x, stats.rect.top() - 7.);
    assert!(panel.contains(margin) && panel.contains(empty));
    assert!(
        layout
            .labels
            .iter()
            .all(|label| !label.rect.contains(empty))
    );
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
fn compact_network_footer_accepts_contacts_and_hides_invisible_match_members() {
    use crate::model::{NetworkGame, PartyCommand, PartyPeer};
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
    let page = frame(&ctx, &mut app, size, vec![]);
    let inbox = format!("{}  Contacts", crate::phosphor::glyph("users"));
    click(
        &ctx,
        &mut app,
        size,
        visible(&page, &inbox, size).rect.center(),
    );
    let popup = frame(&ctx, &mut app, size, vec![]);
    visible(&popup, "Nova", size);
    click(
        &ctx,
        &mut app,
        size,
        visible(&popup, crate::phosphor::glyph("check"), size)
            .rect
            .center(),
    );
    assert!(commands.try_iter().any(
        |cmd| matches!(cmd,ClientCommand::Party(PartyCommand::AcceptContact(id)) if id=="peer-b")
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
    p.contacts.push(peer.clone());
    p.match_members.push(peer);
    p.contacts.push(PartyPeer {
        endpoint_id: "hidden".into(),
        nickname: "HiddenPlayer".into(),
        online: false,
        game: Some(NetworkGame {
            match_id: "123".into(),
            hero: "npc_dota_hero_axe".into(),
            ..Default::default()
        }),
        ..Default::default()
    });
    frame(&ctx, &mut app, size, vec![]);
    let footer = frame(&ctx, &mut app, size, vec![]);
    visible(&footer, "1/2", size);
    assert!(
        !footer
            .iter()
            .any(|l| l.text.contains("HiddenPlayer") || l.text == "2/5" || l.text == "Leave party")
    );
}

#[test]
fn contact_rows_remove_the_selected_online_or_offline_id() {
    use crate::model::{PartyCommand, PartyPeer};
    let (mut app, commands, _directory) = archived_app();
    let size = egui::vec2(640., 480.);
    let ctx = egui::Context::default();
    let party = &mut std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).party;
    for (id, online) in [("Nova", true), ("Atlas", false)] {
        party.contacts.push(PartyPeer {
            endpoint_id: id.into(),
            nickname: id.into(),
            online,
            ..Default::default()
        });
    }
    frame(&ctx, &mut app, size, vec![]);
    let page = frame(&ctx, &mut app, size, vec![]);
    let contacts = format!("{}  Contacts", crate::phosphor::glyph("users"));
    click(
        &ctx,
        &mut app,
        size,
        visible(&page, &contacts, size).rect.center(),
    );
    let delete = crate::phosphor::glyph("trash");
    for id in ["Nova", "Atlas"] {
        frame(&ctx, &mut app, size, vec![]);
        let popup = frame(&ctx, &mut app, size, vec![]);
        let name = visible(&popup, id, size).rect;
        let action = popup
            .iter()
            .filter(|l| l.text == delete && l.clip.contains_rect(l.rect))
            .min_by(|a, b| {
                (a.rect.center().y - name.center().y)
                    .abs()
                    .total_cmp(&(b.rect.center().y - name.center().y).abs())
            })
            .unwrap();
        click(&ctx, &mut app, size, action.rect.center());
        assert!(
            matches!(commands.try_recv(), Ok(ClientCommand::Party(PartyCommand::ForgetContact(peer))) if peer == id)
        );
        std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap())
            .party
            .contacts
            .retain(|p| p.endpoint_id != id);
        assert!(
            !frame(&ctx, &mut app, size, vec![])
                .iter()
                .any(|l| l.text == id)
        );
    }
}

#[test]
fn visibility_changes_before_network_ack_and_keeps_the_control_in_place() {
    let (mut app, commands, _directory) = archived_app();
    let ctx = egui::Context::default();
    let size = egui::vec2(640., 480.);
    frame(&ctx, &mut app, size, vec![]);
    let first = frame(&ctx, &mut app, size, vec![]);
    let count = visible(&first, "0/0", size).rect;
    let eye = first
        .iter()
        .find(|r| {
            r.text == crate::phosphor::glyph("eye")
                && (r.rect.center().y - count.center().y).abs() < 4.
        })
        .unwrap()
        .rect;
    click(&ctx, &mut app, size, eye.center());
    assert!(commands.try_iter().any(|c| matches!(
        c,
        ClientCommand::Party(crate::model::PartyCommand::SetInvisible(true))
    )));
    let pending = frame(&ctx, &mut app, size, vec![]);
    let hidden = visible(&pending, crate::phosphor::glyph("eye-slash"), size).rect;
    assert_eq!(hidden.center(), eye.center());
    assert_eq!(
        visible(&first, "0/0", size).rect,
        visible(&pending, "0/0", size).rect
    );
    std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap())
        .party
        .invisible = true;
    app.party_ui.observe_presence(true, false);
    let confirmed = frame(&ctx, &mut app, size, vec![]);
    assert_eq!(
        visible(&confirmed, crate::phosphor::glyph("eye-slash"), size).rect,
        hidden
    );
}

#[test]
fn live_network_cards_filter_offline_peers_and_keep_footer_and_card_dimensions_stable() {
    for size in [egui::vec2(640., 480.), egui::vec2(1120., 780.)] {
        for language in [Language::English, Language::Russian] {
            let (mut app, _, _dir) = archived_app();
            let ctx = egui::Context::default();
            app.apply_language(&ctx, language);
            let game = crate::model::NetworkGame {
                match_id: "123456".into(),
                hero: "npc_dota_hero_axe".into(),
                team: "radiant".into(),
                mode: "All Pick".into(),
                clock: 123,
                ..Default::default()
            };
            let network = &mut std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).party;
            network.endpoint_id = "viewer".into();
            for (name, online) in [("Alpha", true), ("Bravo", true), ("Invisible", false)] {
                network.contacts.push(crate::model::PartyPeer {
                    endpoint_id: name.into(),
                    nickname: name.into(),
                    online,
                    game: Some(game.clone()),
                    ..Default::default()
                });
            }
            frame(&ctx, &mut app, size, vec![]);
            let before = frame(&ctx, &mut app, size, vec![]);
            let games = visible(
                &before,
                &format!(
                    "{}  {}",
                    crate::phosphor::glyph("game-controller"),
                    language.text("Live matches")
                ),
                size,
            )
            .rect;
            click(&ctx, &mut app, size, games.center());
            let cards = frame(&ctx, &mut app, size, vec![]);
            visible(&cards, "Alpha", size);
            visible(&cards, "Bravo", size);
            visible(
                &cards,
                &format!("2 {}", language.text("contacts in game")),
                size,
            );
            assert!(!cards.iter().any(|l| l.text.contains("Invisible")));
            let title = format!("{} #123456", language.text("Match"));
            let title_rect = visible(&cards, &title, size).rect;
            let footer_rect = visible(
                &cards,
                &format!(
                    "{}  {}",
                    crate::phosphor::glyph("users"),
                    language.text("Contacts")
                ),
                size,
            )
            .rect;
            let network = &mut std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).party;
            network.contacts.push(crate::model::PartyPeer {
                endpoint_id: "charlie".into(),
                nickname: "Charlie".into(),
                online: true,
                game: Some(game),
                ..Default::default()
            });
            let updated = frame(&ctx, &mut app, size, vec![]);
            visible(
                &updated,
                &format!("3 {}", language.text("contacts in game")),
                size,
            );
            assert_eq!(visible(&updated, &title, size).rect, title_rect);
            assert_eq!(
                visible(
                    &updated,
                    &format!(
                        "{}  {}",
                        crate::phosphor::glyph("users"),
                        language.text("Contacts")
                    ),
                    size
                )
                .rect,
                footer_rect
            );
        }
    }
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
    visible(&settings, "Интерфейс", size);
    app.tab = Tab::History;
    frame(&ctx, &mut app, size, vec![]);
    let history = frame(&ctx, &mut app, size, vec![]);
    for label in [
        "Sniper",
        crate::phosphor::glyph("desktop"),
        crate::phosphor::glyph("code"),
    ] {
        visible(&history, label, size);
    }
    let chat = open_floating_chat(&ctx, &mut app, size);
    visible(&chat, "Вопрос об этом матче…", size);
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
    let size = egui::vec2(640., 480.);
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
        visible(&page, "Thinking", size);
        for key in [
            "Interface",
            "Language",
            "AI coach",
            "Token limit",
            "Save",
            "Network profile",
            crate::phosphor::glyph("sparkle"),
            "Scale",
            "Developer mode",
            "Record matches",
        ] {
            visible(&page, locale.text(key), size);
        }
    }
}

#[test]
fn settings_reflow_without_clipping_and_keep_cli_drafts_separate() {
    use crate::model::AiProvider;
    for width in [640., 1120.] {
        let (mut app, _commands, _directory) = archived_app();
        app.tab = Tab::Settings;
        let ctx = egui::Context::default();
        let size = egui::vec2(width, 480.);
        frame(&ctx, &mut app, size, vec![]);
        let page = frame(&ctx, &mut app, size, vec![]);
        assert!(!page.iter().any(|l| l.text == "Save"));
        for key in [
            "AI coach",
            "Network profile",
            "Interface",
            "Scale",
            "History limit",
            "Record matches",
            &format!("{}  Apply setup", crate::phosphor::glyph("floppy-disk")),
            "Developer mode",
            "Token limit",
            "Thinking",
            "History and reference",
        ] {
            visible(&page, key, size);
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
fn friend_invite_popovers_keep_inputs_out_of_the_profile() {
    for width in [640., 1120.] {
        let (mut app, commands, _dir) = archived_app();
        app.tab = Tab::Settings;
        std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap())
            .party
            .endpoint_id = "test-endpoint".into();
        let ctx = egui::Context::default();
        let size = egui::vec2(width, 480.);
        frame(&ctx, &mut app, size, vec![]);
        let closed = frame(&ctx, &mut app, size, vec![]);
        assert!(!closed.iter().any(|l| matches!(
            l.text.as_str(),
            "Invite friend" | "Add friend" | "ABCD-EFGH"
        )));
        let anchor = visible(&closed, crate::phosphor::glyph("user-plus"), size).rect;
        click(&ctx, &mut app, size, anchor.center());
        let opened = frame(&ctx, &mut app, size, vec![]);
        visible(&opened, "Add friend", size);
        visible(&opened, "ABCD-EFGH", size);
        assert!(
            opened
                .iter()
                .any(|l| l.text == crate::phosphor::glyph("user-plus") && l.rect == anchor)
        );
        assert!(
            commands.try_recv().is_err(),
            "Opening a popover must not publish or add friends"
        );
    }
}
#[test]
fn identity_confirmation_stays_anchored_and_does_not_apply_the_ai_draft() {
    for width in [640., 1120.] {
        let (mut app, commands, _directory) = archived_app();
        app.tab = Tab::Settings;
        app.config.model = "unsaved".into();
        std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap())
            .party
            .endpoint_id = "test-endpoint".into();
        let ctx = egui::Context::default();
        let size = egui::vec2(width, 480.);
        frame(&ctx, &mut app, size, vec![]);
        let closed = frame(&ctx, &mut app, size, vec![]);
        click(
            &ctx,
            &mut app,
            size,
            visible(&closed, crate::phosphor::glyph("sparkle"), size)
                .rect
                .center(),
        );
        let popup = frame(&ctx, &mut app, size, vec![]);
        for label in [
            crate::phosphor::glyph("sparkle"),
            "Network profile",
            &format!("{}  Apply setup", crate::phosphor::glyph("floppy-disk")),
            "Save",
        ] {
            assert_eq!(
                visible(&closed, label, size).rect,
                visible(&popup, label, size).rect
            );
        }
        visible(&popup, "Generate new ID", size);
        click(
            &ctx,
            &mut app,
            size,
            visible(&popup, "Cancel", size).rect.center(),
        );
        let closed = frame(&ctx, &mut app, size, vec![]);
        assert!(!closed.iter().any(|label| label.text == "Generate new ID"));
        assert!(commands.try_recv().is_err());
        assert_eq!(app.config.model, "unsaved");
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
        visible(&labels, crate::phosphor::glyph("arrow-clockwise"), size)
            .rect
            .center(),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    let labels = loop {
        let labels = frame(&ctx, &mut app, size, vec![]);
        if labels
            .iter()
            .any(|label| label.text == crate::phosphor::glyph("arrow-clockwise"))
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
    let picker = egui::pos2(
        visible(&labels, crate::phosphor::glyph("arrow-clockwise"), size)
            .rect
            .center()
            .x,
        visible(&labels, "Model", size).rect.center().y,
    );
    click(&ctx, &mut app, size, picker);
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
        visible(&labels, "Save", size).rect.center(),
    );
    assert!(
        matches!(commands.try_recv().unwrap(), ClientCommand::SaveAi(cfg) if cfg.model=="fixture/chat" && cfg.base_url==base)
    );
    let pending = frame(&ctx, &mut app, size, vec![]);
    visible(&pending, "Saving…", size);
    app.config.model = "next-draft".into();
    app.settings_ui.observe_save(&UiSnapshot {
        ai_settings_saved: true,
        ..Default::default()
    });
    let edited = frame(&ctx, &mut app, size, vec![]);
    visible(&edited, "Save", size);
    assert_eq!(app.config.model, "next-draft");
    app.config.model = "fixture/chat".into();
    let acknowledged = frame(&ctx, &mut app, size, vec![]);
    assert!(!acknowledged.iter().any(|label| matches!(
        label.text.as_str(),
        "Save" | "Saving…" | "Unsaved changes" | "Changes saved"
    )));
    assert_eq!(
        visible(&acknowledged, "Network profile", size).rect,
        visible(&edited, "Network profile", size).rect
    );
    worker.join().unwrap();
}

#[test]
fn toast_does_not_reflow_settings_and_can_be_dismissed() {
    let (mut app, _, _directory) = archived_app();
    app.config.model = "unsaved model".into();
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
    let before = visible(&draw(&mut app, vec![]), "Save", size).rect;
    app.toasts.success("Settings saved");
    draw(&mut app, vec![]);
    let labels = draw(&mut app, vec![]);
    assert_eq!(visible(&labels, "Save", size).rect, before);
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
fn archive_overview_floating_chat_sends_at_selected_time() {
    let (mut app, commands, _dir) = archived_app();
    let ctx = egui::Context::default();
    install_font(&ctx);
    for size in [
        egui::vec2(640., 480.),
        egui::vec2(1100., 820.),
        egui::vec2(1600., 960.),
    ] {
        frame(&ctx, &mut app, size, vec![]);
        let labels = frame(&ctx, &mut app, size, vec![]);
        assert!(
            !labels
                .iter()
                .any(|l| l.text == "Assistant" || l.text == "Ask about this match…")
        );
        for name in ["HP", "MP", "3/0/2", "796", "382", "667"] {
            visible(&labels, name, size);
        }
        let open = open_floating_chat(&ctx, &mut app, size);
        visible(&open, "Assistant", size);
        let composer = visible(&open, "Ask about this match…", size).rect;
        assert!(floating_chat_rects(&ctx).1.contains_rect(composer));
        assert!(
            open.iter()
                .any(|l| l.text.contains("Observation from the recording."))
        );
        if size.x == 1600. {
            app.question = "What happened here?".into();
            let labels = frame(&ctx, &mut app, size, vec![]);
            let send = visible(&labels, crate::phosphor::glyph("arrow-up"), size)
                .rect
                .center();
            click(&ctx, &mut app, size, send);
        }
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
        let closed = settle_chat(&ctx, &mut app, size);
        assert!(!closed.iter().any(|l| l.text == "Assistant"));
    }
    assert!(commands.try_iter().any(|cmd|matches!(cmd,ClientCommand::AskAi{match_id:Some(MATCH),cursor:Some(ReviewCursor{packet_id:25,requested_clock:Some(t)}),question,..} if t==REQUESTED && question=="What happened here?")));
}

#[test]
fn archive_discussion_keeps_rail_and_draft_while_floating() {
    for size in [egui::vec2(640., 480.), egui::vec2(1280., 780.)] {
        let (mut app, _commands, _dir) = archived_app();
        let ctx = egui::Context::default();
        frame(&ctx, &mut app, size, vec![]);
        let before = frame(&ctx, &mut app, size, vec![]);
        let (_, panel, _, _) = floating_chat_rects(&ctx);
        assert!(panel.width() < size.x * 0.8);
        let open = open_floating_chat(&ctx, &mut app, size);
        visible(&open, "Assistant", size);
        for label in ["0:06", "14:40"] {
            assert_eq!(
                visible(&open, label, size).rect,
                visible(&before, label, size).rect
            );
        }
        app.question = "Saved draft".into();
        click(
            &ctx,
            &mut app,
            size,
            visible(&open, "Match #15", size).rect.center(),
        );
        let closed = settle_chat(&ctx, &mut app, size);
        assert!(
            !closed
                .iter()
                .any(|l| l.text == "Assistant" || l.text == "Ask about this match…")
        );
        assert_eq!(app.question, "Saved draft");
        visible(&closed, "HP", size);
        open_floating_chat(&ctx, &mut app, size);
        assert_eq!(app.question, "Saved draft");
    }
}

#[test]
fn dota_setup_has_one_explanation_per_hover() {
    let (mut app, _commands, _dir) = archived_app();
    app.tab = Tab::Settings;
    let size = egui::vec2(920., 750.);
    let ctx = egui::Context::default();
    ctx.style_mut(|s| {
        s.interaction.tooltip_delay = 0.;
        s.interaction.show_tooltips_only_when_still = false;
    });
    frame(&ctx, &mut app, size, vec![]);
    let page = frame(&ctx, &mut app, size, vec![]);
    let save = format!("{}  Apply setup", crate::phosphor::glyph("floppy-disk"));
    for (control, expected) in [
        (
            save.as_str(),
            "Save installs GSI and updates Steam launch options. Close Steam first if options need changing.",
        ),
        (
            "Use mouse in overlay",
            "Turn off to use the mouse in Dota. Alt+I switches between game and overlay.",
        ),
    ] {
        let pos = visible(&page, control, size).rect.center();
        frame(&ctx, &mut app, size, vec![egui::Event::PointerMoved(pos)]);
        let mut hover = Vec::new();
        for _ in 0..45 {
            hover = frame(&ctx, &mut app, size, vec![]);
        }
        assert_eq!(
            hover.iter().filter(|l| l.text == expected).count(),
            1,
            "{control} at {pos:?}: {:?}",
            hover
                .iter()
                .filter(|l| !page.iter().any(|p| p.text == l.text))
                .map(|l| &l.text)
                .collect::<Vec<_>>()
        );
        assert_eq!(hover.iter().filter(|l| l.text == control).count(), 1);
    }
}

#[test]
fn archived_draft_tooltips_identify_contacts_and_public_heroes() {
    use crate::model::{ArchivedParticipant, PartyPeer};
    for size in [egui::vec2(640., 480.), egui::vec2(1200., 820.)] {
        let (mut app, _commands, _dir) = archived_app();
        let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
        snapshot.party.contacts.push(PartyPeer {
            endpoint_id: "peer".into(),
            nickname: "My contact".into(),
            online: false,
            avatar_hash: None,
            game: None,
            probe: None,
        });
        let combat = &mut snapshot.selected.as_mut().unwrap().combat;
        combat.heroes[0] = Some("axe".into());
        combat.heroes[5] = Some("lich".into());
        combat.party_slots[0] = Some(ArchivedParticipant::Peer {
            endpoint_id: "peer".into(),
            nickname: "Archived name".into(),
        });
        let ctx = egui::Context::default();
        ctx.style_mut(|s| {
            s.interaction.tooltip_delay = 0.;
            s.interaction.show_tooltips_only_when_still = false;
        });
        frame(&ctx, &mut app, size, vec![]);
        let page = frame(&ctx, &mut app, size, vec![]);
        for (team, hero, is_contact) in [("Radiant", "Axe", true), ("Dire", "Lich", false)] {
            let label = visible(&page, team, size).rect;
            let tile = egui::pos2(label.left() + 46., label.center().y);
            frame(&ctx, &mut app, size, vec![egui::Event::PointerMoved(tile)]);
            frame(&ctx, &mut app, size, vec![]);
            let hovered = frame(&ctx, &mut app, size, vec![]);
            visible(&hovered, hero, size);
            assert_eq!(
                hovered.iter().any(|label| label.text == "My contact"),
                is_contact
            );
        }
    }
}

#[test]
fn history_kill_feed_labels_both_players_and_seeks_from_the_list() {
    use crate::model::HeroKill;
    for size in [egui::vec2(640., 480.), egui::vec2(1200., 820.)] {
        let (mut app, commands, _dir) = archived_app();
        let detail = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap())
            .selected
            .as_mut()
            .unwrap();
        detail.combat.heroes[2] = Some("lion".into());
        detail.combat.heroes[7] = Some("axe".into());
        detail.combat.kills = vec![
            HeroKill {
                clock: 715.,
                killer: Some(7),
                victim: Some(2),
            },
            HeroKill {
                clock: 511.,
                killer: None,
                victim: Some(1),
            },
            HeroKill {
                clock: 511.,
                killer: Some(2),
                victim: Some(9),
            },
        ];
        let ctx = egui::Context::default();
        install_font(&ctx);
        frame(&ctx, &mut app, size, vec![]);
        let labels = frame(&ctx, &mut app, size, vec![]);
        assert!(
            visible(&labels, "Axe", size).rect.right() < visible(&labels, "Lion", size).rect.left()
        );
        let button = format!("{}  3", crate::phosphor::glyph("sword"));
        click(
            &ctx,
            &mut app,
            size,
            visible(&labels, &button, size).rect.center(),
        );
        frame(&ctx, &mut app, size, vec![]);
        let menu = frame(&ctx, &mut app, size, vec![]);
        visible(&menu, "Unknown player", size);
        visible(&menu, "Radiant 2", size);
        click(
            &ctx,
            &mut app,
            size,
            menu.iter()
                .rev()
                .find(|l| l.text == "Radiant 2" && l.clip.expand(1.).contains_rect(l.rect))
                .unwrap()
                .rect
                .center(),
        );
        assert!(commands.try_iter().any(|c| matches!(c,ClientCommand::SeekMatch { match_id:MATCH, clock_seconds } if clock_seconds==511.)));
        let menu = frame(&ctx, &mut app, size, vec![]);
        click(
            &ctx,
            &mut app,
            size,
            menu.iter()
                .rev()
                .find(|l| l.text == "Dire 5" && l.clip.expand(1.).contains_rect(l.rect))
                .unwrap()
                .rect
                .center(),
        );
        let menu = frame(&ctx, &mut app, size, vec![]);
        let feed_y = visible(&menu, &button, size).rect.center().y;
        assert!(
            menu.iter()
                .any(|l| l.text == "Dire 5" && (l.rect.center().y - feed_y).abs() < 6.),
            "The summary must follow the chosen kill even at the same timestamp"
        );
        let selected = visible(&menu, &clock_label(715.), size);
        click(&ctx, &mut app, size, selected.rect.center());
        assert!(commands.try_iter().any(|c| matches!(c,ClientCommand::SeekMatch { match_id:MATCH, clock_seconds } if clock_seconds==715.)));
    }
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
        assert!(!labels.iter().any(|l| l.text == "Ask about this match…"));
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
    let first = clock_label(201.25);
    let second = clock_label(202.25);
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
    frame(&ctx, &mut app, size, vec![]);
    let before = open_floating_chat(&ctx, &mut app, size);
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
        visible(&before, crate::phosphor::glyph("code"), size)
            .rect
            .center(),
    );
    assert!(app.raw_snapshot_open);
    frame(&ctx, &mut app, size, vec![]);
    let after = frame(&ctx, &mut app, size, vec![]);
    assert!(
        after.iter().any(|l| l.text.contains("\"abilities\"")),
        "Inspector did not display packet JSON"
    );
    assert!(
        !settle_chat(&ctx, &mut app, size)
            .iter()
            .any(|l| l.text == "Assistant")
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

#[test]
fn legacy_dev_exit_confirmation_cannot_offer_deletion() {
    let (mut app, commands, _dir) = archived_app();
    let ctx = egui::Context::default();
    let size = egui::vec2(640., 480.);
    app.tab = Tab::Settings;
    std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).history_confirmation =
        Some(("obsolete-token".into(), 7));
    frame(&ctx, &mut app, size, vec![]);
    let page = frame(&ctx, &mut app, size, vec![]);
    assert!(
        !page
            .iter()
            .any(|label| label.text.contains("Oldest matches to delete")
                || label.text == "Return to 1 GB?")
    );
    visible(&page, "Record matches", size);
    visible(&page, "History limit", size);
    assert!(commands.try_recv().is_err());
}

#[test]
fn recommendation_history_shows_real_items_and_seeks_to_application_time() {
    let (mut app, commands, _dir) = archived_app();
    let detail = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap())
        .selected
        .as_mut()
        .unwrap();
    detail
        .recommendation_history
        .entries
        .push(crate::replay::RecommendationRevision {
            id: 8,
            packet_id: 22,
            clock: Some(137.),
            intent: "farm".into(),
            purchases: vec![crate::model::PurchaseOption {
                item: "fixture".into(),
                reason: "Saved reason".into(),
                cost: 500,
                ..Default::default()
            }],
        });
    let ctx = egui::Context::default();
    let size = egui::vec2(1400., 950.);
    frame(&ctx, &mut app, size, vec![]);
    let page = frame(&ctx, &mut app, size, vec![]);
    visible(&page, "AI recommendation history", size);
    visible(&page, "fixture", size);
    let stamp = visible(&page, "2:17", size).rect.center();
    click(&ctx, &mut app, size, stamp);
    assert!(commands.try_iter().any(|cmd| matches!(
        cmd,
        ClientCommand::SeekMatch {
            match_id: MATCH,
            clock_seconds: 137.
        }
    )));
}
#[test]
fn recommendation_history_scrolls_inside_transformed_overview_without_moving_dashboard() {
    let (mut app, _commands, _dir) = archived_app();
    let detail = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap())
        .selected
        .as_mut()
        .unwrap();
    detail.recommendation_history.entries = (0..35)
        .map(|id| crate::replay::RecommendationRevision {
            id,
            packet_id: id,
            clock: Some(id as f64 * 8.),
            intent: "farm".into(),
            purchases: (0..4)
                .map(|i| crate::model::PurchaseOption {
                    item: format!("item_{i}"),
                    reason: "Saved reason".into(),
                    cost: 500,
                    ..Default::default()
                })
                .collect(),
        })
        .collect();
    let ctx = egui::Context::default();
    let size = egui::vec2(1400., 950.);
    for _ in 0..4 {
        frame(&ctx, &mut app, size, vec![]);
    }
    let state = || {
        ctx.data(|d| {
            d.get_temp::<(Rect, f32, f32)>(egui::Id::new("recommendation-log-scroll-test"))
        })
        .unwrap()
    };
    let (region, offset, max_offset) = state();
    assert!(max_offset > 50.);
    frame(&ctx, &mut app, size, vec![]);
    let overview = || {
        ctx.data(|d| {
            d.get_temp::<(Rect, Rect, egui::emath::TSTransform)>(egui::Id::new(
                "overview-fit-bounds",
            ))
        })
        .unwrap()
    };
    let (area_before, _, transform_before) = overview();
    frame(
        &ctx,
        &mut app,
        size,
        vec![
            egui::Event::PointerMoved(region.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., -180.),
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    for _ in 0..6 {
        frame(&ctx, &mut app, size, vec![]);
    }
    assert!(
        state().1 > offset + 10.,
        "recommendation list did not scroll"
    );
    let (area_after, _, transform_after) = overview();
    assert_eq!(area_before, area_after);
    assert_eq!(transform_before, transform_after);
    let at = state().1;
    frame(
        &ctx,
        &mut app,
        size,
        vec![
            egui::Event::PointerMoved(egui::pos2(330., 130.)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., -100.),
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert_eq!(state().1, at, "wheel outside log moved it");
}
#[test]
fn archive_follows_history_and_renders_the_game_widget_without_network_commands() {
    let (mut app, commands, _dir) = archived_app();
    let ctx = egui::Context::default();
    let first = app
        .snapshot
        .as_ref()
        .unwrap()
        .selected
        .as_ref()
        .unwrap()
        .clone();
    app.open_archive_overlay(&ctx, &first);
    replay_frame(&ctx, &mut app, vec![]);
    let labels = replay_frame(&ctx, &mut app, vec![]);
    assert!(labels.iter().any(|l| l.text.starts_with("GPM ")));
    assert!(
        !labels
            .iter()
            .any(|l| l.text == "Simulation" || l.text.contains("Refresh"))
    );
    let live = app.snapshot.as_ref().unwrap().live_match_id;
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    let next = snapshot.selected.as_mut().unwrap();
    next.packet_id += 10;
    next.replay.metrics.gpm = Some(637.);
    next.replay.recorded = Some(crate::model::OverlayPlan {
        hero: "sniper".into(),
        ..Default::default()
    });
    next.replay.simulated = Some(crate::model::OverlayPlan {
        hero: "unrecorded".into(),
        ..Default::default()
    });
    next.summary.id = 777;
    app.review_target = None;
    let labels = replay_frame(&ctx, &mut app, vec![]);
    assert!(labels.iter().any(|l| l.text == "GPM 637"));
    let window = app.archive_overlay.as_ref().unwrap();
    assert_eq!(window.view.live_match_id, Some(777));
    assert_eq!(window.view.overlay_plan.as_ref().unwrap().hero, "sniper");
    assert_eq!(app.snapshot.as_ref().unwrap().live_match_id, live);
    assert!(commands.try_recv().is_err());
}

#[test]
fn archive_actions_fit_both_languages_at_the_minimum_window_width() {
    let (mut app, _commands, _dir) = archived_app();
    let ctx = egui::Context::default();
    let size = egui::vec2(640., 480.);
    for (language, raw, overlay) in [
        (
            Language::English,
            crate::phosphor::glyph("code"),
            crate::phosphor::glyph("desktop"),
        ),
        (
            Language::Russian,
            crate::phosphor::glyph("code"),
            crate::phosphor::glyph("desktop"),
        ),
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
            visible(&initial, crate::phosphor::glyph("warning"), size)
                .rect
                .center(),
        );
        frame(&ctx, &mut app, size, vec![]);
        let form = frame(&ctx, &mut app, size, vec![]);
        let hint = visible(&form, "Optional comment", size);
        if !include_chat {
            click(
                &ctx,
                &mut app,
                size,
                visible(&form, "Include game chat and my AI chat", size)
                    .rect
                    .center(),
            );
        }
        if include_chat {
            click(&ctx, &mut app, size, hint.rect.center());
            frame(
                &ctx,
                &mut app,
                size,
                vec![egui::Event::Text("Why this item?".into())],
            );
        }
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
        assert_eq!(
            draft.comment,
            if include_chat { "Why this item?" } else { "" }
        );
        assert_eq!(draft.include_chat, include_chat);
    }
}

#[test]
fn pause_review_dismisses_for_this_pause_and_rearms_after_resume() {
    let (mut app, _commands, _directory) = archived_app();
    let ctx = egui::Context::default();
    let mut snapshot = app.snapshot.take().unwrap();
    let set_pause = |snapshot: &mut std::sync::Arc<UiSnapshot>, paused| {
        let state = std::sync::Arc::make_mut(snapshot);
        state.live_match_id = Some(MATCH);
        state.live = Some(
            json!({"map":{"paused":paused,"clock_time":420},"player":{"kills":2,"deaths":1,"assists":3}}),
        );
    };
    let mut state = pause_review::PauseReview::default();
    set_pause(&mut snapshot, true);
    state.observe(&snapshot, &ctx, &app.chat_text);
    assert!(state.test_wait_for_review());
    state.test_dismiss();
    state.observe(&snapshot, &ctx, &app.chat_text);
    assert!(!state.test_wait_for_review());
    set_pause(&mut snapshot, false);
    state.observe(&snapshot, &ctx, &app.chat_text);
    set_pause(&mut snapshot, true);
    state.observe(&snapshot, &ctx, &app.chat_text);
    assert!(state.test_wait_for_review());
}

#[test]
fn compact_friend_invite_is_opt_in_and_displays_only_short_code() {
    use crate::model::PartyCommand;
    let (mut app, commands, _dir) = archived_app();
    let size = egui::vec2(640., 480.);
    let ctx = egui::Context::default();
    let full_id = iroh::SecretKey::generate().public().to_string();
    std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap())
        .party
        .endpoint_id = full_id.clone();
    frame(&ctx, &mut app, size, vec![]);
    let page = frame(&ctx, &mut app, size, vec![]);
    let contacts = format!("{}  Contacts", crate::phosphor::glyph("users"));
    click(
        &ctx,
        &mut app,
        size,
        visible(&page, &contacts, size).rect.center(),
    );
    let popup = frame(&ctx, &mut app, size, vec![]);
    visible(&popup, "Invite friend", size);
    assert!(!popup.iter().any(|label| label.text == "ID"));
    assert!(
        !commands
            .try_iter()
            .any(|cmd| matches!(cmd, ClientCommand::Party(PartyCommand::PublishInviteCode)))
    );
    click(
        &ctx,
        &mut app,
        size,
        visible(&popup, crate::phosphor::glyph("arrow-clockwise"), size)
            .rect
            .center(),
    );
    assert!(
        commands
            .try_iter()
            .any(|cmd| matches!(cmd, ClientCommand::Party(PartyCommand::PublishInviteCode)))
    );
    let network = &mut std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap()).party;
    network.invite_code = Some("AB7K-2M9Q".into());
    network.invite_expires = crate::party_transport::invites::now() + 300;
    let popup = frame(&ctx, &mut app, size, vec![]);
    visible(&popup, "AB7K-2M9Q", size);
    assert!(!popup.iter().any(|label| label.text.contains(&full_id)));
}

#[test]
fn dota_theme_keeps_hosted_navigation_and_history_search_readable() {
    let (mut app, _commands, _dir) = archived_app();
    let ctx = egui::Context::default();
    install_font(&ctx);
    BuddyApp::apply_theme(&ctx);
    for language in [Language::English, Language::Russian, Language::Japanese] {
        app.apply_language(&ctx, language);
        for size in [egui::vec2(640., 480.), egui::vec2(1400., 950.)] {
            let mut labels = Vec::new();
            for _ in 0..2 {
                labels = frame_labels(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| {
                        ctx.fonts_mut(|f| {
                            for c in language.text("History").chars() {
                                assert!(
                                    f.has_glyph(&desktop::display(18.), c),
                                    "Missing glyph {c}"
                                );
                            }
                        });
                        egui::TopBottomPanel::top("test-game-header")
                            .frame(desktop::header_frame(ctx))
                            .show(ctx, |ui| {
                                app.hosted_top_bar(
                                    ui,
                                    Some(&mut |ui| {
                                        ui.allocate_exact_size(
                                            egui::vec2(44., 34.),
                                            egui::Sense::hover(),
                                        );
                                    }),
                                );
                            });
                    },
                ));
            }
            let a = visible(&labels, language.text("Game"), size);
            let b = visible(&labels, language.text("History"), size);
            assert!(a.rect.right() < b.rect.left());
        }
    }
    app.apply_language(&ctx, Language::English);
    app.browsing_matches = true;
    let size = egui::vec2(640., 480.);
    for (term, expected) in [("not_a_hero", false), ("sniper", true)] {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("history_hero_search"), term.to_owned()));
        let labels = frame(&ctx, &mut app, size, vec![]);
        assert_eq!(labels.iter().any(|label| label.text == "Sniper"), expected);
    }
}

#[test]
fn desktop_match_dashboard_fits_without_scrolling() {
    let (mut app, commands, _dir) = archived_app();
    let snapshot = std::sync::Arc::make_mut(app.snapshot.as_mut().unwrap());
    let detail = snapshot.selected.as_mut().unwrap();
    detail.latest["player"]["team_name"] = json!("radiant");
    detail.latest["player"]["team_slot"] = json!(0);
    detail.latest["player"]["team2"]["player1"] =
        json!({"team_name":"radiant","team_slot":1,"gpm":361,"xpm":546});
    detail.latest["hero"]["team2"]["player1"] = json!({"name":"npc_dota_hero_axe"});
    detail.latest["dk2b_game_version"] =
        json!({"client":"7052","server":"7052","revision":"11365878"});
    detail.timeline.events = (0..100)
        .map(|i| crate::model::LocalCombatEvent {
            clock: 10. + i as f64 * 8.,
            kind: if i % 2 == 0 {
                crate::model::LocalCombatKind::Kill
            } else {
                crate::model::LocalCombatKind::Death
            },
            other_slot: Some(5),
        })
        .collect();
    detail.graphs = vec![
        crate::model::GraphSample {
            clock: 0.,
            gpm: Some(100.),
            kill_lead: Some(0.),
            ..Default::default()
        },
        crate::model::GraphSample {
            clock: 760.,
            gpm: Some(382.),
            kill_lead: Some(5.),
            ..Default::default()
        },
    ];
    detail.activity = serde_json::from_value(json!({
        "route": [{"clock": 100., "x": 400., "y": -400., "alive":true, "death":false, "connected":true}],
        "zones": [{"zone":"mid","seconds": 300.}],
        "items": (0..12).map(|i| json!({"clock": 60. * i as f64, "item":"item_blink"})).collect::<Vec<_>>(),
        "presence": [{"x":0,"y":0,"until":120.,"seconds":10.}]
    })).unwrap();
    let ctx = egui::Context::default();
    for size in [
        egui::vec2(1398., 950.),
        egui::vec2(1920., 720.),
        egui::vec2(1100., 1250.),
        egui::vec2(1280., 720.),
        egui::vec2(1024., 576.),
        egui::vec2(640., 480.),
    ] {
        frame(&ctx, &mut app, size, vec![]);
        let labels = frame(&ctx, &mut app, size, vec![]);
        assert!(!labels.iter().any(|l| l.text == "Ask about this match…"));
        let (area, actual, transform) = ctx
            .data(|d| {
                d.get_temp::<(Rect, Rect, egui::emath::TSTransform)>(egui::Id::new(
                    "overview-fit-bounds",
                ))
            })
            .unwrap();
        assert!(
            area.expand(1.).contains_rect(actual),
            "dashboard overflow at {size:?}: {actual:?} vs {area:?}"
        );
        for label in [
            "Radiant",
            "Dire",
            "Match graphs",
            "Team kill lead",
            "Item appearance",
            "Alive time by location",
        ] {
            let widget = visible(&labels, label, size);
            assert!(
                widget.rect.bottom() <= area.bottom() + 1.,
                "{label} below dashboard at {size:?}"
            );
        }
        let map = transform
            * ctx
                .data(|d| d.get_temp::<Rect>(egui::Id::new("activity-map-rect")))
                .unwrap();
        assert!(
            (map.width() - map.height()).abs() < 1.,
            "map aspect ratio changed"
        );
        if let Some(log) = ctx
            .data(|d| d.get_temp::<Option<Rect>>(egui::Id::new("overview-log-column")))
            .flatten()
        {
            let log = transform * log;
            assert!(
                map.right() <= log.left() + 1. && log.left() - map.right() < 12.,
                "map must fill middle column before AI recommendations: {map:?} vs {log:?}"
            );
            assert!(
                (log.right() - actual.right()).abs() < 4.
                    && (log.right() - area.right()).abs() < 4.,
                "AI recommendation history must reach right edge"
            );
        } else {
            assert!(
                (area.right() - map.right()).abs() < 4.
                    && (actual.right() - map.right()).abs() < 4.,
                "map must reach window edge in compact layout: {map:?} vs {area:?}"
            );
        }
        assert!(
            map.bottom() < visible(&labels, "Alive time by location", size).rect.top(),
            "legend must be under the map"
        );
        let ally_gpm = visible(&labels, "361", size).rect;
        let ally_xpm = visible(&labels, "546", size).rect;
        assert!(
            ally_gpm.right() < ally_xpm.left(),
            "rate columns overlap at {size:?}"
        );
        assert!((ally_gpm.center().y - ally_xpm.center().y).abs() < 1.);
        let title = visible(&labels, "Item appearance", size).rect;
        assert!(map.left() > visible(&labels, "Match graphs", size).rect.left());
        let points = vec![
            egui::Event::PointerMoved(area.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., -500.),
                modifiers: Default::default(),
            },
        ];
        frame(&ctx, &mut app, size, points);
        let after = frame(&ctx, &mut app, size, vec![]);
        assert_eq!(
            visible(&after, "Item appearance", size).rect,
            title,
            "wheel moved fixed dashboard at {size:?}"
        );
        // A fitted scene must also transform hit testing, not just pixels.
        if size.x < 700. {
            let graph = ctx
                .data(|d| d.get_temp::<Rect>(egui::Id::new("graph-test-rect")))
                .unwrap();
            let at = transform * graph.center();
            click(&ctx, &mut app, size, at);
            assert!(commands.try_iter().any(|cmd| matches!(cmd,
                ClientCommand::SeekMatch { match_id: MATCH, clock_seconds } if (clock_seconds - 380.).abs() < 5.
            )), "scaled graph did not seek");
        }
    }
}
