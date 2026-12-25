//! The shell owns the two OS registrations and dispatches to the active game.
use eframe::egui::{self, *};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use std::{
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Visibility,
    Mouse,
}
const ACTIONS: [Action; 2] = [Action::Visibility, Action::Mouse];
const DEFAULTS: [&str; 2] = ["Alt+D", "Alt+I"];

fn key_name(k: Key, mods: egui::Modifiers) -> Option<String> {
    let mut name = String::new();
    if mods.ctrl {
        name.push_str("Ctrl+");
    }
    if mods.mac_cmd {
        name.push_str("Super+");
    }
    if mods.alt {
        name.push_str("Alt+");
    }
    if mods.shift {
        name.push_str("Shift+");
    }
    let code = k.name();
    if name.is_empty()
        && !code
            .strip_prefix('F')
            .is_some_and(|s| s.parse::<u8>().is_ok())
    {
        return None;
    }
    name.push_str(code);
    name.parse::<HotKey>().ok().map(|_| name)
}
fn binding(text: &str, index: usize, old: Option<HotKey>) -> Result<HotKey, String> {
    let key = text.parse::<HotKey>().map_err(|e| e.to_string())?;
    // Register the replacement before giving up a working shortcut. Win32 requires
    // an application ID below 0xc000. Other platforms use the generated ID.
    #[cfg(windows)]
    let key = {
        let first = 101 + index as u32;
        HotKey {
            id: if old.is_some_and(|h| h.id() == first) {
                first + 2
            } else {
                first
            },
            ..key
        }
    };
    #[cfg(not(windows))]
    let _ = (index, old);
    Ok(key)
}
fn same(a: HotKey, b: HotKey) -> bool {
    a.key == b.key && a.mods == b.mods
}

pub struct Keys {
    manager: Option<GlobalHotKeyManager>,
    registered: [Option<HotKey>; 2],
    events: mpsc::Receiver<u32>,
    names: [String; 2],
    capture: Option<usize>,
    path: Option<PathBuf>,
    saving: Option<mpsc::Receiver<Result<(), String>>>,
    retry: Instant,
}

impl Keys {
    pub fn new(ctx: &Context) -> Self {
        let path = if cfg!(test) {
            None
        } else {
            directories::ProjectDirs::from("io", "Buddy", "Buddy")
                .map(|d| d.data_local_dir().join("shortcuts.json"))
        };
        let names=path.as_ref().and_then(|p|std::fs::read(p).ok())
            .and_then(|v|serde_json::from_slice::<[String;2]>(&v).ok())
            .filter(|pair|matches!((binding(&pair[0],0,None),binding(&pair[1],1,None)),(Ok(a),Ok(b)) if !same(a,b)))
            .unwrap_or_else(|| DEFAULTS.map(str::to_owned));
        let (send, events) = mpsc::channel();
        let wake = ctx.clone();
        let manager = if cfg!(test) {
            None
        } else {
            GlobalHotKeyManager::new().ok()
        };
        if manager.is_some() {
            GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
                if event.state == HotKeyState::Pressed && send.send(event.id).is_ok() {
                    wake.request_repaint_of(ViewportId::ROOT);
                    dk2b::plugin::wake();
                }
            }));
        }
        let mut keys = Self {
            manager,
            registered: [None; 2],
            events,
            names,
            capture: None,
            path,
            saving: None,
            retry: Instant::now(),
        };
        keys.retry_missing();
        keys.install_labels(ctx);
        keys
    }
    fn install_labels(&self, ctx: &Context) {
        dk2b::plugin::install_controls(ctx, self.names.clone(), key_name);
    }
    fn retry_missing(&mut self) {
        if let Some(manager) = &self.manager {
            for i in 0..2 {
                if self.registered[i].is_none()
                    && let Ok(key) = binding(&self.names[i], i, None)
                    && manager.register(key).is_ok()
                {
                    self.registered[i] = Some(key);
                }
            }
        }
        self.retry = Instant::now() + Duration::from_secs(3);
    }
    fn rebind(&mut self, i: usize, name: String, ru: bool) -> Result<(), String> {
        let key = binding(&name, i, self.registered[i])?;
        if same(key, binding(&self.names[1 - i], 1 - i, None)?) {
            return Err(if ru {
                "Эта комбинация уже используется"
            } else {
                "Already assigned to the other action"
            }
            .into());
        }
        if self.registered[i].is_some_and(|old| same(old, key)) {
            return Ok(());
        }
        let manager = self.manager.as_ref().ok_or("Global hotkeys unavailable")?;
        let path = self.path.clone().ok_or("Settings directory unavailable")?;
        manager.register(key).map_err(|e| format!("{name} · {e}"))?;
        if let Some(old) = self.registered[i]
            && let Err(e) = manager.unregister(old)
        {
            let _ = manager.unregister(key);
            return Err(e.to_string());
        }
        self.registered[i] = Some(key);
        self.names[i] = name;
        let names = self.names.clone();
        let (tx, rx) = mpsc::channel();
        self.saving = Some(rx);
        std::thread::spawn(move || {
            let save = || -> anyhow::Result<()> {
                let dir = path.parent().unwrap();
                std::fs::create_dir_all(dir)?;
                let mut file = tempfile::NamedTempFile::new_in(dir)?;
                serde_json::to_writer(&mut file, &names)?;
                file.as_file().sync_all()?;
                file.persist(&path)?;
                Ok(())
            };
            let _ = tx.send(save().map_err(|e| e.to_string()));
        });
        Ok(())
    }
    fn finish(&mut self, ctx: &Context, name: Option<String>, ru: bool) {
        let Some(i) = self.capture.take() else { return };
        let result = match name {
            None => Err(if ru {
                "Нажми клавишу с модификатором или F1–F24"
            } else {
                "Use a modifier and a key, or F1–F24"
            }
            .into()),
            Some(name) => self.rebind(i, name, ru),
        };
        if let Err(e) = result {
            crate::platform::toast(ctx, e, true);
        }
        self.install_labels(ctx);
    }
    pub fn poll(&mut self, ctx: &Context, ru: bool) -> Vec<Action> {
        if self.retry <= Instant::now() && self.registered.contains(&None) {
            self.retry_missing();
        }
        if let Some(rx) = &self.saving
            && let Ok(result) = rx.try_recv()
        {
            match result {
                Ok(()) => {
                    crate::platform::toast(ctx, if ru { "Сохранено" } else { "Saved" }, false)
                }
                Err(message) => crate::platform::toast(ctx, message, true),
            }
            self.saving = None;
        }
        let mut actions = vec![];
        let mut capture = None;
        let listening = self.capture.is_some();
        while let Ok(id) = self.events.try_recv() {
            if let Some(i) = self
                .registered
                .iter()
                .position(|k| k.is_some_and(|k| k.id() == id))
            {
                if self.capture.is_some() {
                    capture = Some(Some(self.names[i].clone()));
                } else {
                    actions.push(ACTIONS[i]);
                }
            }
        }
        ctx.input_mut(|input| {
            if !input.focused {
                self.capture = None;
                return;
            }
            input.events.retain(|evt| {
                let Event::Key {
                    key,
                    physical_key,
                    modifiers,
                    pressed: true,
                    repeat,
                    ..
                } = evt
                else {
                    return !listening
                        || !matches!(
                            evt,
                            Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut
                        );
                };
                if self.capture.is_some() && *key == Key::Escape {
                    self.capture = None;
                    return false;
                }
                let name = key_name(physical_key.unwrap_or(*key), *modifiers);
                if self.capture.is_some() {
                    if !repeat && capture.is_none() {
                        capture = Some(name);
                    }
                    return false;
                }
                if let Some(i) = self.names.iter().position(|k| Some(k) == name.as_ref()) {
                    if !repeat && self.registered[i].is_none() {
                        actions.push(ACTIONS[i]);
                    }
                    return false;
                }
                true
            });
        });
        if let Some(name) = capture {
            self.finish(ctx, name, ru);
        }
        actions
    }
    #[cfg(test)]
    pub fn listening(&self) -> bool {
        self.capture.is_some()
    }
    pub fn cancel(&mut self) {
        self.capture = None;
    }
    pub fn panel(&mut self, ui: &mut Ui, ru: bool) {
        Frame::group(ui.style()).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong(if ru {
                "Клавиши оверлея"
            } else {
                "Overlay shortcuts"
            });
            for (i, label) in (if ru {
                ["Видимость", "Мышь"]
            } else {
                ["Visibility", "Mouse"]
            })
            .into_iter()
            .enumerate()
            {
                ui.horizontal(|ui| {
                    ui.colored_label(
                        Color32::from_rgb(235, 193, 118),
                        dk2b::plugin::glyph(if i == 0 { "eye" } else { "arrows-out" }),
                    );
                    ui.label(label);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let listening = self.capture == Some(i);
                        let text = if listening {
                            if ru {
                                "Нажми клавиши…"
                            } else {
                                "Press keys…"
                            }
                        } else {
                            &self.names[i]
                        };
                        let response = ui.add_enabled(
                            self.saving.is_none(),
                            Button::new(RichText::new(text).monospace().size(12.))
                                .min_size(vec2(123., 27.))
                                .stroke(Stroke::new(
                                    1_f32,
                                    if self.registered[i].is_none() {
                                        Color32::from_rgb(181, 131, 64)
                                    } else {
                                        Color32::from_rgb(75, 95, 107)
                                    },
                                ))
                                .selected(listening),
                        );
                        #[cfg(test)]
                        {
                            let rect = ui
                                .ctx()
                                .layer_transform_to_global(response.layer_id)
                                .map_or(response.rect, |t| t * response.rect);
                            ui.ctx()
                                .data_mut(|d| d.insert_temp(Id::new(("binding", i)), rect));
                        }
                        if response.clicked() {
                            self.capture = (!listening).then_some(i);
                        }
                        response.on_hover_text(if self.registered[i].is_none() {
                            if ru {
                                "Глобальная комбинация занята. Работает только в окне."
                            } else {
                                "Unavailable globally. Works in this window only."
                            }
                        } else if ru {
                            "Нажми для замены"
                        } else {
                            "Click to rebind"
                        });
                    });
                });
            }
            let note = if self.capture.is_some() {
                if ru {
                    "Esc для отмены"
                } else {
                    "Esc to cancel"
                }
            } else if ru {
                "Нажми сочетание для замены"
            } else {
                "Click a shortcut to change it"
            };
            ui.add_sized(
                [ui.available_width(), 21.],
                Label::new(RichText::new(note).small()).truncate(),
            )
            .on_hover_text(note);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn press(keys: &mut Keys, ctx: &Context, key: Key, mods: egui::Modifiers) -> Vec<Action> {
        let mut actions = vec![];
        let events = vec![true, false]
            .into_iter()
            .map(|pressed| Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers: mods,
            })
            .collect();
        let _ = ctx.run(
            RawInput {
                focused: true,
                events,
                ..Default::default()
            },
            |ctx| {
                actions.extend(keys.poll(ctx, false));
            },
        );
        actions
    }
    #[test]
    fn focused_bindings_capture_cancel_and_reject_duplicates() {
        let ctx = Context::default();
        let mut keys = Keys::new(&ctx);
        assert_eq!(
            press(&mut keys, &ctx, Key::D, egui::Modifiers::ALT),
            [Action::Visibility]
        );
        assert_eq!(
            press(&mut keys, &ctx, Key::I, egui::Modifiers::ALT),
            [Action::Mouse]
        );
        keys.capture = Some(0);
        assert!(press(&mut keys, &ctx, Key::I, egui::Modifiers::ALT).is_empty());
        assert_eq!(keys.names, DEFAULTS);
        let (_, message, error) = ctx.data(|d| {
            d.get_temp::<(Instant, String, bool)>(Id::new("buddy-toast"))
                .unwrap()
        });
        assert!(error && message.contains("assigned"));
        keys.capture = Some(1);
        assert!(press(&mut keys, &ctx, Key::Escape, egui::Modifiers::NONE).is_empty());
        assert!(!keys.listening());
        assert!(key_name(Key::W, egui::Modifiers::NONE).is_none());
        assert_eq!(
            key_name(Key::F10, egui::Modifiers::NONE).as_deref(),
            Some("F10")
        );
    }
    #[cfg(windows)]
    #[test]
    fn native_rebind_keeps_previous_on_conflict_and_persists_both() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut keys = Keys::new(&ctx);
        let path = dir.path().join("test.json");
        keys.path = Some(path.clone());
        keys.manager = Some(GlobalHotKeyManager::new().unwrap());
        let keys_mod = egui::Modifiers::CTRL | egui::Modifiers::SHIFT | egui::Modifiers::ALT;
        for (i, key) in [(0, Key::F16), (1, Key::F17), (0, Key::F18)] {
            keys.capture = Some(i);
            assert!(press(&mut keys, &ctx, key, keys_mod).is_empty());
            keys.saving
                .take()
                .expect("registered shortcut")
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap();
            assert!(keys.registered[i].is_some());
        }
        let stored: [String; 2] = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(stored, ["Ctrl+Alt+Shift+F18", "Ctrl+Alt+Shift+F17"]);
        let blocker = GlobalHotKeyManager::new().unwrap();
        let occupied = binding("Ctrl+Alt+Shift+F19", 0, None).unwrap();
        blocker.register(occupied).unwrap();
        assert!(keys.rebind(0, "Ctrl+Alt+Shift+F19".into(), false).is_err());
        assert_eq!(keys.names, stored);
        assert!(
            blocker
                .register(binding(&stored[0], 1, None).unwrap())
                .is_err()
        );
    }
}
