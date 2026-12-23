//! Adapter for the out-of-process recorder. The game supplies RGBA pixels,
//! the host publishes them via the same Vulkan bridge as the Dota HUD.
use crate::{platform::Game, shortcuts::Action};
use dk2b::plugin::{Bridge, Mode, register_raven};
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
    fn render_settings(&mut self, ui: &mut Ui) {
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
        let mut mode = if self.control.vulkan {
            Mode::Vulkan
        } else {
            Mode::Window
        };
        ui.horizontal(|ui| {
            ui.label(tr("Renderer", "Рендер"));
            let width = ui.available_width().min(204.);
            mode.picker(ui, width);
        });
        self.control.vulkan = mode == Mode::Vulkan;
        if self.control.vulkan && !before.vulkan {
            crate::platform::toast(
                ui.ctx(),
                tr(
                    "Restart the game in Vulkan mode",
                    "Перезапусти игру в режиме Vulkan",
                ),
                false,
            );
        }
        #[cfg(target_os = "linux")]
        if !self.control.vulkan {
            let options = [
                (None, tr("Auto", "Авто")),
                (Some(false), "X11"),
                (Some(true), "Gamescope"),
            ];
            let available = std::env::var_os("STEAM_GAME_DISPLAY_0").is_some()
                || ["XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP"]
                    .iter()
                    .any(|key| std::env::var(key).as_deref() == Ok("gamescope"));
            ui.horizontal(|ui| {
                ui.label(tr("Output", "Вывод"));
                for (value, label) in options {
                    ui.add_enabled_ui(value != Some(true) || available, |ui| {
                        ui.selectable_value(&mut self.control.gamescope, value, label);
                    });
                }
            });
        }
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
        self.app.draw(ctx, Some(switch));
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
    fn background_tick(&mut self, _: &Context) {
        self.app.background();
    }
    fn game_settings(&mut self, ui: &mut Ui) {
        self.render_settings(ui);
    }
    fn library_settings(&mut self, ui: &mut Ui) {
        self.app.game_settings(ui, dk2b::plugin::russian(ui.ctx()));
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
