use crate::config::Config;
use eframe::egui::{self, TextureHandle};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

pub(crate) use dota_review::icons::{fitted_rect, paint_fitted};
#[cfg(test)]
#[test]
fn artwork_aspect_ratio_is_preserved() {
    let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(34., 26.));
    for size in [
        egui::vec2(88., 64.),
        egui::vec2(128., 72.),
        egui::vec2(64., 64.),
    ] {
        let rect = fitted_rect(bounds, size);
        assert!(bounds.expand(0.01).contains_rect(rect));
        assert!((rect.aspect_ratio() - size.x / size.y).abs() < 0.0001);
    }
}

#[cfg(test)]
mod ability_filter_tests;
#[cfg(test)]
mod chat_hover_tests;

struct Entry {
    texture: Option<TextureHandle>,
    grayscale: Option<TextureHandle>,
    requested: Instant,
}
struct Decoded {
    color: egui::ColorImage,
    grayscale: Option<egui::ColorImage>,
}

impl Decoded {
    fn from_rgba(image: &image::RgbaImage, ability: bool) -> Self {
        let size = [image.width() as usize, image.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
        let grayscale = ability.then(|| {
            let pixels = image
                .pixels()
                .map(|p| {
                    let [r, g, b, a] = p.0;
                    let luma = ((54 * u32::from(r) + 183 * u32::from(g) + 19 * u32::from(b) + 128)
                        / 256) as u8;
                    egui::Color32::from_rgba_unmultiplied(luma, luma, luma, a)
                })
                .collect();
            egui::ColorImage::new(size, pixels)
        });
        Self { color, grayscale }
    }
}
pub struct Icons {
    entries: HashMap<String, Entry>,
    requests: mpsc::SyncSender<(String, String)>,
    results: mpsc::Receiver<(String, Option<Decoded>)>,
}
impl Icons {
    pub fn new(config: Config) -> Self {
        let (tx, rx) = mpsc::sync_channel::<(String, String)>(64);
        let (result_tx, result_rx) = mpsc::sync_channel(64);
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..4 {
            let requests = rx.clone();
            let results = result_tx.clone();
            let config = config.clone();
            std::thread::spawn(move || {
                let Ok(client) = reqwest::blocking::Client::builder()
                    .timeout(Duration::from_secs(14))
                    .no_proxy()
                    .build()
                else {
                    return;
                };
                loop {
                    let request = match requests.lock() {
                        Ok(rx) => rx.recv(),
                        Err(_) => return,
                    };
                    let Ok((kind, name)) = request else { return };
                    let key = format!("{kind}/{name}");
                    let decoded = (|| {
                        let response = client
                            .get(format!(
                                "http://127.0.0.1:{}/assets/{kind}/{name}",
                                config.port
                            ))
                            .bearer_auth(&config.token)
                            .send()
                            .ok()?
                            .error_for_status()
                            .ok()?;
                        let bytes = response.bytes().ok()?;
                        let image = image::load_from_memory(&bytes).ok()?.to_rgba8();
                        Some(Decoded::from_rgba(&image, kind == "abilities"))
                    })();
                    if results.send((key, decoded)).is_err() {
                        return;
                    }
                }
            });
        }
        Self {
            entries: HashMap::new(),
            requests: tx,
            results: result_rx,
        }
    }
    pub fn get(&mut self, ctx: &egui::Context, kind: &str, name: &str) -> Option<TextureHandle> {
        while let Ok((key, image)) = self.results.try_recv() {
            if let Some(entry) = self.entries.get_mut(&key) {
                if let Some(image) = image {
                    entry.grayscale = image.grayscale.map(|gray| {
                        ctx.load_texture(format!("{key}:gray"), gray, egui::TextureOptions::LINEAR)
                    });
                    entry.texture =
                        Some(ctx.load_texture(key, image.color, egui::TextureOptions::LINEAR));
                }
                entry.requested = Instant::now();
            }
        }
        if !crate::assets::valid(kind, name) {
            return None;
        }
        let key = format!("{kind}/{name}");
        if let Some(entry) = self.entries.get(&key)
            && (entry.texture.is_some() || entry.requested.elapsed() < Duration::from_secs(120))
        {
            return entry.texture.clone();
        }
        if self.requests.try_send((kind.into(), name.into())).is_ok() {
            if self.entries.len() >= 256 {
                let oldest = self
                    .entries
                    .iter()
                    .min_by_key(|(_, e)| e.requested)
                    .map(|(k, _)| k.clone());
                if let Some(oldest) = oldest {
                    self.entries.remove(&oldest);
                }
            }
            self.entries.insert(
                key,
                Entry {
                    texture: None,
                    grayscale: None,
                    requested: Instant::now(),
                },
            );
        }
        None
    }

    pub fn ability(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        state: &crate::readiness::State,
    ) -> Option<(TextureHandle, egui::Color32)> {
        use crate::readiness::State;
        let original = self.get(ctx, "abilities", name)?;
        let tint = match state {
            State::Unlearned => egui::Color32::from_gray(166),
            State::NoMana(_) => egui::Color32::from_rgb(76, 157, 255),
            _ => return Some((original, egui::Color32::WHITE)),
        };
        let gray = self
            .entries
            .get(&format!("abilities/{name}"))?
            .grayscale
            .as_ref()?;
        Some((gray.clone(), tint))
    }
}

impl dota_review::icons::Icons for Icons {
    fn get(&mut self, ctx: &egui::Context, kind: &str, name: &str) -> Option<TextureHandle> {
        self.get(ctx, kind, name)
    }
    fn ability(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        state: &crate::readiness::State,
    ) -> Option<(TextureHandle, egui::Color32)> {
        self.ability(ctx, name, state)
    }
    fn spell_art(
        &mut self,
        ui: &egui::Ui,
        name: &str,
        state: &crate::readiness::State,
        total: Option<f64>,
        art: egui::Rect,
    ) {
        crate::overlay_dashboard::spell_art(ui, name, state, total, art, self);
    }
}
