//! Adapter for the out-of-process recorder. The game supplies RGBA pixels,
//! the host publishes them via the same Vulkan bridge as the Dota HUD.
use crate::{platform::Game, shortcuts::Action};
use dk2b::plugin::{Bridge, register_raven};
use eframe::egui::*;
use ravenswatch_buddy::plugin::{Control, Desktop, Paint};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

pub struct Raven {
    app: Desktop,
    control: Control,
    commands: mpsc::Sender<Control>,
    suspended: bool,
    results: mpsc::Receiver<Result<(), String>>,
    report_access: dk2b::plugin::reports::ReportAccess,
    report_result: Option<mpsc::Receiver<Result<(), String>>>,
    report_name: String,
}
fn toggle(control: &mut Control, action: Action) {
    match action {
        Action::Visibility => control.visible = !control.visible,
        Action::Mouse => {
            control.visible = true;
            control.mouse = !control.mouse;
        }
    }
}

impl Raven {
    pub fn new(app: Desktop, mut control: Control) -> Self {
        control.mouse = false;
        control.suspended = false;
        control.opacity = control.opacity.clamp(20, 100);
        let (commands, rx) = mpsc::channel::<Control>();
        let (tx, results) = mpsc::channel();
        if !cfg!(test) {
            std::thread::spawn(move || {
                let mut applied = None;
                while let Ok(mut next) = rx.recv() {
                    for last in rx.try_iter() {
                        next = last;
                    }
                    let save = || -> Result<(), String> {
                        if applied != Some(next.vulkan) && (next.vulkan || applied.is_some()) {
                            register_raven(next.vulkan).map_err(|e| e.to_string())?;
                        }
                        next.write().map_err(|e| e.to_string())
                    };
                    let result = save();
                    if result.is_ok() {
                        applied = Some(next.vulkan);
                    }
                    let _ = tx.send(result);
                }
            });
        }
        let this = Self {
            app,
            control,
            commands,
            results,
            suspended: false,
            report_access: Default::default(),
            report_result: None,
            report_name: buddy_net::device_identity::default_name(),
        };
        this.sync();
        this
    }
    fn sync(&self) {
        let _ = self.commands.send(Control {
            suspended: self.suspended,
            ..self.control
        });
    }
    pub fn apply_renderer(&mut self, mode: crate::overlay_renderer::Mode) {
        use crate::overlay_renderer::{Capabilities, Mode};
        let before = self.control;
        match if mode == Mode::Auto {
            Some(Mode::Auto)
        } else {
            mode.resolve(Capabilities::raven())
        } {
            Some(Mode::Vulkan) => {
                self.control.vulkan = true;
                self.control.gamescope = Some(false);
            }
            Some(Mode::Gamescope) => {
                self.control.vulkan = false;
                self.control.gamescope = Some(true);
            }
            Some(Mode::Window) | None => {
                self.control.vulkan = false;
                self.control.gamescope = Some(false);
            }
            Some(Mode::Auto) => {
                self.control.vulkan = false;
                self.control.gamescope = None;
            }
        }
        if before != self.control {
            self.sync();
        }
    }

    pub fn overlay_controls_hosted(&mut self, ui: &mut Ui) {
        let ru = dk2b::plugin::russian(ui.ctx());
        let tr = |en, rus| if ru { rus } else { en };
        let before = self.control;
        ui.horizontal(|ui| {
            ui.strong(tr("Overlay", "Оверлей"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.checkbox(&mut self.control.visible, tr("Show", "Показать"));
            });
        });
        ui.separator();
        let mut opacity = self.control.opacity;
        ui.horizontal(|ui| {
            ui.label(tr("Opacity", "Непрозрачность"));
            ui.spacing_mut().slider_width = (ui.available_width() - 66.).clamp(70., 160.);
            ui.add(Slider::new(&mut opacity, 20..=100).suffix("%"));
        });
        self.control.opacity = opacity;
        if ui
            .checkbox(
                &mut self.control.mouse,
                tr("Drag with mouse", "Перемещать мышью"),
            )
            .changed()
            && self.control.mouse
        {
            self.control.visible = true;
        }
        let (rect, preview) =
            ui.allocate_exact_size(vec2(ui.available_width(), 42.), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 6., Color32::from_rgb(16, 21, 28));
        let ink = if self.control.visible {
            self.control.opacity as f32 / 100.
        } else {
            0.
        };
        let gold = Color32::from_rgb(236, 191, 113).gamma_multiply(ink);
        let card = rect.shrink2(vec2(12., 7.));
        p.rect_filled(card, 4., Color32::from_rgb(48, 51, 60).gamma_multiply(ink));
        let mark = card.left_center() + vec2(16., 0.);
        for radius in [8., 4.] {
            p.add(Shape::closed_line(
                [
                    vec2(0., -radius),
                    vec2(radius, 0.),
                    vec2(0., radius),
                    vec2(-radius, 0.),
                ]
                .map(|v| mark + v)
                .to_vec(),
                Stroke::new(1.5_f32, gold),
            ));
        }
        for (dy, len) in [(-4., 0.68), (4., 0.41)] {
            p.rect_filled(
                Rect::from_min_size(
                    mark + vec2(18., dy - 1.5),
                    vec2((card.width() - 78.) * len, 3.),
                ),
                2.,
                gold,
            );
        }
        if self.control.mouse {
            p.text(
                card.right_center() - vec2(12., 0.),
                Align2::RIGHT_CENTER,
                dk2b::plugin::glyph("arrows-out"),
                FontId::proportional(17.),
                gold,
            );
        }
        if !self.control.visible {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                tr("Hidden", "Скрыт"),
                FontId::proportional(13.),
                Color32::GRAY,
            );
        }
        preview.on_hover_text(tr("Opacity preview", "Пример непрозрачности"));
        if before != self.control {
            self.sync();
        }
    }
}
impl eframe::App for Raven {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.app.update(ctx, frame);
    }
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        self.app.raw_input_hook(ctx, input);
    }
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.control.mouse = false;
        self.sync();
        self.app.on_exit(gl);
    }
}
impl Game for Raven {
    fn sync_device_names(
        &mut self,
        local: &str,
        names: &std::collections::BTreeMap<String, String>,
    ) {
        self.app.set_device_names(local, names);
        self.report_name = local.to_owned();
    }
    fn sync_report_access(&mut self, reports: &dk2b::plugin::reports::ReportAccess) {
        self.report_access = reports.clone();
        self.app.report_enabled(self.report_access.enabled());
    }
    fn apply_renderer(&mut self, mode: crate::overlay_renderer::Mode) {
        Raven::apply_renderer(self, mode);
    }
    fn overlay_controls(&mut self, ui: &mut Ui) {
        self.overlay_controls_hosted(ui);
    }
    fn draw_game(&mut self, ctx: &Context, switch: &mut dyn FnMut(&mut Ui)) {
        while let Ok(result) = self.results.try_recv() {
            if let Err(e) = result {
                crate::platform::toast(ctx, e, true);
                if self.control.vulkan {
                    self.control.vulkan = false;
                    self.sync();
                }
            }
        }
        self.poll_report(ctx);
        self.app.draw(ctx, Some(switch));
        if let Some(request) = self.app.take_report_request() {
            if self.report_result.is_some() {
                crate::platform::toast(ctx, "A recording is already being uploaded", false);
            } else if let Some(target) = self.report_access.target() {
                self.start_report(ctx, target, request);
            }
        }
    }
    fn suspend_game(&mut self, _: &Context) {
        self.suspended = true;
        self.control.mouse = false;
        self.sync();
    }
    fn resume_game(&mut self) {
        self.suspended = false;
        self.sync();
    }
    fn background_tick(&mut self, ctx: &Context) {
        self.poll_report(ctx);
        self.app.background();
    }
    fn game_settings(&mut self, ui: &mut Ui) {
        let _ = ui; // Overlay controls are presented by the shared host.
    }
    fn library_settings(&mut self, ui: &mut Ui) -> bool {
        self.app.game_settings(ui, dk2b::plugin::russian(ui.ctx()));
        false
    }
    fn overlay_action(&mut self, action: Action) {
        toggle(&mut self.control, action);
        self.sync();
    }
    fn all_devices(&mut self) {
        self.app.show_all_devices();
    }
    fn settings_requested(&mut self) -> bool {
        self.app.take_settings_request()
    }
    fn can_leave(&self) -> bool {
        self.app.can_switch()
    }
}

impl Raven {
    fn start_report(
        &mut self,
        ctx: &Context,
        target: dk2b::plugin::reports::ReportTarget,
        request: ravenswatch_buddy::plugin::ReportRequest,
    ) {
        let (send, receive) = mpsc::channel();
        self.report_result = Some(receive);
        let nickname = self.report_name.clone();
        let wake = ctx.clone();
        crate::platform::toast(ctx, "Preparing Ravenswatch report…", false);
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<()> {
                let recording = request
                    .prepare()
                    .map_err(|e| anyhow::anyhow!(e.to_string()))?;
                let report = raven_report(recording, nickname)?;
                let bytes = dk2b::plugin::reports::encode(&report)?;
                let dir = directories::ProjectDirs::from("io", "Buddy", "Buddy")
                    .ok_or_else(|| anyhow::anyhow!("No local data directory"))?
                    .data_local_dir()
                    .join("report-client-v1");
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(async {
                    let endpoint = buddy_net::report_endpoint(&dir).await?;
                    let result = target
                        .upload_with_progress(&endpoint, &bytes, &report.id, |_| {})
                        .await;
                    endpoint.close().await;
                    result
                })
            })()
            .map_err(|e| e.to_string());
            let _ = send.send(result);
            wake.request_repaint();
        });
    }
    fn poll_report(&mut self, ctx: &Context) {
        if let Some(result) = self
            .report_result
            .as_ref()
            .and_then(|r| match r.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("Report worker stopped".into())),
                Err(mpsc::TryRecvError::Empty) => None,
            })
        {
            self.report_result = None;
            match result {
                Ok(()) => crate::platform::toast(ctx, "Ravenswatch report uploaded", false),
                Err(error) => crate::platform::toast(ctx, error, true),
            }
        } else if self.report_result.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}

fn raven_report(
    recording: ravenswatch_buddy::plugin::PreparedReport,
    nickname: String,
) -> anyhow::Result<dk2b_report_types::Report> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use dk2b_report_types::{Cursor, Packet, Report, Summary, VERSION};
    let clock = recording.duration_ms as f64 / 1000.;
    let count = recording.archives.len() as i64;
    let mut packets = Vec::new();
    for (i, archive) in recording.archives.into_iter().enumerate() {
        let id = (i + 1) as i64;
        let raw = serde_json::value::RawValue::from_string(serde_json::to_string(
            &serde_json::json!({"name": archive.name, "modified_ms": archive.modified_ms, "archive_b64": STANDARD.encode(archive.bytes)}),
        )?)?;
        packets.push(Packet {
            id,
            session_id: 1,
            received_ms: archive.modified_ms,
            clock: (id == count).then_some(clock),
            raw,
        });
    }
    let created_ms = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_millis(),
    )?;
    Ok(Report {
        reference: None,
        game_id: "ravenswatch".into(),
        version: VERSION,
        id: uuid::Uuid::new_v4().to_string(),
        agent_version: env!("CARGO_PKG_VERSION").into(),
        nickname,
        comment: String::new(),
        created_ms,
        summary: Summary {
            dota_match_id: recording.recording_id.clone(),
            hero: recording.hero,
            mode: "Run".into(),
            result: recording.result,
            first_seen: recording.start_ms,
            last_seen: recording.end_ms,
        },
        cursor: Cursor {
            packet_id: count,
            requested_clock: Some(clock),
        },
        packets,
        plans: vec![],
        teammates: vec![],
        chat: None,
        timeline: serde_json::json!({"recording_id": recording.recording_id, "offset_ms": recording.offset_ms}),
    })
}

struct Vulkan {
    bridge: Bridge,
    ctx: Context,
    texture: Option<TextureHandle>,
}
impl Vulkan {
    fn new() -> anyhow::Result<Self> {
        let ctx = Context::default();
        Ok(Self {
            bridge: Bridge::start_raven(ctx.clone())?,
            ctx,
            texture: None,
        })
    }
    fn draw(&mut self, cmd: Paint<'_>) -> bool {
        let input = self.bridge.take_input();
        if matches!(cmd, Paint::Hide)
            || !self.bridge.connected()
            || input.extent.contains(&0)
            || input.error.is_some()
        {
            self.bridge.hide();
            return false;
        }
        let Paint::Image {
            rgba,
            size,
            origin,
            screen,
        } = cmd
        else {
            return true;
        };
        if screen.contains(&0) {
            return false;
        }
        let image = ColorImage::from_rgba_unmultiplied(size, rgba);
        let texture = match &mut self.texture {
            Some(tex) => {
                tex.set(image, TextureOptions::LINEAR);
                tex
            }
            None => self.texture.insert(self.ctx.load_texture(
                "raven-hud",
                image,
                TextureOptions::LINEAR,
            )),
        };
        let scale = Vec2::new(
            input.extent[0] as f32 / screen[0] as f32,
            input.extent[1] as f32 / screen[1] as f32,
        );
        let size = vec2(size[0] as f32, size[1] as f32) * scale;
        let pos = vec2(origin[0] as f32, origin[1] as f32) * scale;
        let rect = Rect::from_min_size(Pos2::ZERO, size);
        let output = self.ctx.run(
            RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                ctx.layer_painter(LayerId::background()).image(
                    texture.id(),
                    rect,
                    Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                    Color32::WHITE,
                );
            },
        );
        self.bridge.publish(
            &self.ctx,
            output,
            [pos.x, pos.y],
            [size.x, size.y],
            false,
            Instant::now() + Duration::from_millis(200),
        );
        true
    }
}
pub fn paint(cmd: Paint<'_>) -> bool {
    thread_local! {static DRIVER:std::cell::RefCell<Option<Vulkan>>=const{std::cell::RefCell::new(None)};}
    DRIVER.with(|driver| {
        let mut d = driver.borrow_mut();
        if d.is_none() && !matches!(cmd, Paint::Hide) {
            match Vulkan::new() {
                Ok(v) => *d = Some(v),
                Err(e) => {
                    eprintln!("Vulkan: {e}");
                    return false;
                }
            }
        }
        d.as_mut().is_some_and(|v| v.draw(cmd))
    })
}

#[test]
fn mouse_mode_unhides_then_locks_without_hiding() {
    let mut c = Control::default();
    toggle(&mut c, Action::Visibility);
    assert!(!c.visible);
    toggle(&mut c, Action::Mouse);
    assert!(c.visible && c.mouse);
    toggle(&mut c, Action::Mouse);
    assert!(c.visible && !c.mouse);
}

#[test]
fn raster_reaches_layer_with_origin_texture_and_passive_input() -> anyhow::Result<()> {
    use dk2b_overlay_wire as wire;
    use std::net::{Ipv4Addr, TcpStream};
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("bridge.json");
    let ctx = Context::default();
    let mut driver = Vulkan {
        bridge: Bridge::start_at(ctx.clone(), path.clone())?,
        ctx,
        texture: None,
    };
    let endpoint: wire::Endpoint = serde_json::from_slice(&std::fs::read(path)?)?;
    let mut sock = TcpStream::connect((Ipv4Addr::LOCALHOST, endpoint.port))?;
    sock.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut poll = || -> std::io::Result<wire::Frame> {
        wire::write(
            &mut sock,
            &wire::Input {
                token: endpoint.token.clone(),
                version: wire::VERSION,
                extent: [1600, 1200],
                ..Default::default()
            },
        )?;
        wire::read(&mut sock)
    };
    assert!(!driver.draw(Paint::Check));
    assert!(!poll()?.visible);
    assert!(driver.draw(Paint::Check));
    let pixels = [255u8; 32 * 24 * 4];
    assert!(driver.draw(Paint::Image {
        rgba: &pixels,
        origin: [40, 30],
        size: [32, 24],
        screen: [800, 600]
    }));
    let frame = poll()?;
    assert!(frame.visible && !frame.interactive && !frame.meshes.is_empty());
    assert_eq!(frame.origin, [80., 60.]);
    assert_eq!(frame.size, [64., 48.]);
    assert!(frame.textures.iter().any(|t| t.size == [32, 24]));
    assert!(!driver.draw(Paint::Hide));
    assert!(!poll()?.visible);
    Ok(())
}

#[cfg(test)]
mod report_tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use eframe::egui;
    use ravenswatch_buddy::plugin::{PreparedReport, ReportArchive, ReportViewer};

    #[test]
    fn finished_recording_report_roundtrips_into_original_view() -> anyhow::Result<()> {
        let id = "run-20261224-184808-905610";
        let file_name = format!("{id}.jsonl.zst");
        let mut rows = Vec::new();
        for (ms, row) in [
            (
                0,
                serde_json::json!({"hero_name":"Scarlet","hp":100,"max_hp":100,"chapter":0,"level":1}),
            ),
            (
                1000,
                serde_json::json!({"hero_name":"Scarlet","hp":80,"max_hp":100,"chapter":0,"level":2}),
            ),
            (1500, serde_json::json!({"buddy_status":"defeat"})),
        ] {
            serde_json::to_writer(
                &mut rows,
                &serde_json::json!({"version":1,"elapsed_ms":ms,"snapshot":{"status":"fresh","data":row}}),
            )?;
            rows.push(b'\n');
        }
        let bytes = zstd::encode_all(rows.as_slice(), 1)?;
        let report = raven_report(
            PreparedReport {
                recording_id: id.into(),
                offset_ms: 0,
                hero: "Scarlet".into(),
                result: "Defeat".into(),
                start_ms: 1000,
                end_ms: 2500,
                duration_ms: 1000,
                archives: vec![ReportArchive {
                    name: file_name.clone(),
                    modified_ms: 2500,
                    bytes: bytes.clone(),
                }],
            },
            "Test".into(),
        )?;
        report.validate().map_err(anyhow::Error::msg)?;
        let payload = report.packets[0].state()?;
        assert_eq!(report.game_id, "ravenswatch");
        assert_eq!(
            STANDARD.decode(payload["archive_b64"].as_str().unwrap())?,
            bytes
        );
        assert_eq!(report.timeline["recording_id"], id);
        let dir = tempfile::tempdir()?;
        let recordings = dir.path().join("recordings");
        std::fs::create_dir(&recordings)?;
        let path = recordings.join(&file_name);
        std::fs::write(&path, bytes)?;
        ravenswatch_buddy::plugin::verify_archive(&mut std::fs::File::open(&path)?)
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        let value = ravenswatch_buddy::plugin::index_report(dir.path(), id, 0)
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
        assert_eq!(value["result"], "Defeat");
        assert_eq!(value["frames"].as_array().unwrap().len(), 2);
        assert!(value.get("file").is_none());
        let mut viewer =
            ReportViewer::from_index(value).map_err(|e| anyhow::anyhow!(e.to_string()))?;
        assert_eq!(viewer.clock(), 1.);
        let ctx = egui::Context::default();
        let mut fonts = egui::FontDefinitions::default();
        ravenswatch_buddy::plugin::add_fonts(&mut fonts);
        ctx.set_fonts(fonts);
        let original = ctx.style().visuals.panel_fill;
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1050., 720.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| viewer.draw(ui));
            },
        );
        assert!(!output.shapes.is_empty());
        assert_eq!(
            ctx.style().visuals.panel_fill,
            original,
            "Plugin theme escaped its pane"
        );
        Ok(())
    }
}
