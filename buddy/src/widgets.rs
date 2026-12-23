//! A basic visibility editor for games with a fixed set of HUD sections.
use buddy_widgets::Node;
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::mpsc};

#[derive(Serialize, Deserialize)]
struct Layout {
    version: u32,
    blocks: Vec<Node>,
}

pub struct Preset {
    pub path: PathBuf,
    pub blocks: &'static [(&'static str, &'static str)],
}

impl Preset {
    fn load(&self) -> anyhow::Result<Layout> {
        let mut layout = match fs::read(&self.path) {
            Ok(raw) => serde_json::from_slice::<Layout>(&raw)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Layout {
                version: 1,
                blocks: vec![],
            },
            Err(e) => return Err(e.into()),
        };
        anyhow::ensure!(layout.version == 1, "Unsupported HUD layout version");
        for &(key, title) in self.blocks {
            if !layout.blocks.iter().any(|b| b.plugin == key) {
                let mut node = Node::new(key, key, serde_json::json!({}));
                node.name = title.into();
                layout.blocks.push(node);
            }
        }
        Ok(layout)
    }

    fn save(&self, layout: &Layout) -> anyhow::Result<()> {
        let parent = self.path.parent().unwrap();
        fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut file, layout)?;
        file.as_file().sync_all()?;
        file.persist(&self.path)?;
        Ok(())
    }
}

type Loaded = anyhow::Result<(Preset, Layout)>;

pub struct Editor {
    receive: mpsc::Receiver<Loaded>,
    state: Option<Loaded>,
    saving: bool,
}

impl Editor {
    pub fn open(preset: fn() -> anyhow::Result<Preset>) -> Self {
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(preset().and_then(|p| {
                let layout = p.load()?;
                Ok((p, layout))
            }));
        });
        Self {
            receive,
            state: None,
            saving: false,
        }
    }

    pub fn show(&mut self, ctx: &Context) -> bool {
        if let Ok(result) = self.receive.try_recv() {
            if self.saving && result.is_ok() {
                return false;
            }
            self.saving = false;
            self.state = Some(result);
        }
        let mut save = false;
        let mut close = false;
        let response = Modal::new(Id::new("buddy-widget-settings")).show(ctx, |ui| {
            ui.set_width(320.);
            ui.heading("Overlay widgets");
            ui.separator();
            match &mut self.state {
                Some(Ok((preset, layout))) => {
                    for &(key, title) in preset.blocks {
                        if let Some(node) = layout.blocks.iter_mut().find(|n| n.plugin == key) {
                            ui.checkbox(&mut node.enabled, title);
                        }
                    }
                    ui.separator();
                    save = ui.button("Apply").clicked();
                }
                Some(Err(error)) => {
                    ui.label(error.to_string());
                }
                None => {
                    ui.spinner();
                }
            }
            close = ui.add_enabled(!self.saving, Button::new("Close")).clicked();
        });
        if save && let Some(Ok((preset, layout))) = self.state.take() {
            self.saving = true;
            let (send, receive) = mpsc::channel();
            self.receive = receive;
            std::thread::spawn(move || {
                let _ = send.send(preset.save(&layout).map(|_| (preset, layout)));
            });
        }
        self.saving || !(close || response.should_close())
    }
}

#[test]
fn edit_keeps_unknown_blocks_and_refuses_newer_versions() {
    let dir = tempfile::tempdir().unwrap();
    let preset = Preset {
        path: dir.path().join("hud.json"),
        blocks: &[("chapter", "Chapter")],
    };
    let mut layout = preset.load().unwrap();
    layout.blocks[0].enabled = false;
    layout.blocks.push(Node::new(
        "other",
        "future",
        serde_json::json!({"flag":true}),
    ));
    preset.save(&layout).unwrap();
    assert_eq!(preset.load().unwrap().blocks, layout.blocks);
    layout.version = 2;
    preset.save(&layout).unwrap();
    assert!(preset.load().is_err());
}
