//! Shared, persisted overlay renderer selection. Native rendering stays in plugins.
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Auto,
    Window,
    Vulkan,
    Gamescope,
}

#[derive(Clone, Copy, Debug)]
pub struct Capabilities {
    pub window: bool,
    pub vulkan: bool,
    pub gamescope: bool,
}

impl Capabilities {
    pub fn dota() -> Self {
        Self {
            window: cfg!(any(windows, target_os = "linux", target_os = "macos")),
            vulkan: cfg!(any(windows, target_os = "linux")),
            gamescope: false,
        }
    }

    pub fn raven() -> Self {
        Self {
            window: cfg!(any(windows, target_os = "linux")),
            vulkan: cfg!(any(windows, target_os = "linux")),
            gamescope: cfg!(target_os = "linux")
                && (ravenswatch_buddy::plugin::gamescope_mode()
                    || std::env::var_os("STEAM_GAME_DISPLAY_0").is_some()
                    || ["XDG_CURRENT_DESKTOP", "XDG_SESSION_DESKTOP"]
                        .iter()
                        .any(|k| std::env::var(k).as_deref() == Ok("gamescope"))),
        }
    }

    pub fn supports(self, mode: Mode) -> bool {
        match mode {
            Mode::Auto => self.window || self.vulkan || self.gamescope,
            Mode::Window => self.window,
            Mode::Vulkan => self.vulkan,
            Mode::Gamescope => self.gamescope,
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            window: self.window || other.window,
            vulkan: self.vulkan || other.vulkan,
            gamescope: self.gamescope || other.gamescope,
        }
    }
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Window => "Transparent Window",
            Self::Vulkan => "Vulkan Layer",
            Self::Gamescope => "Gamescope Overlay",
        }
    }

    pub fn resolve(self, caps: Capabilities) -> Option<Self> {
        if self != Self::Auto && caps.supports(self) {
            return Some(self);
        }
        [Self::Gamescope, Self::Window, Self::Vulkan]
            .into_iter()
            .find(|mode| caps.supports(*mode))
    }

    pub fn picker(&mut self, ui: &mut egui::Ui, width: f32, caps: Capabilities) {
        egui::ComboBox::from_id_salt("buddy_overlay_renderer")
            .width(width)
            .truncate()
            .selected_text(self.label())
            .show_ui(ui, |ui| {
                for mode in [Self::Auto, Self::Window, Self::Vulkan, Self::Gamescope] {
                    ui.add_enabled_ui(caps.supports(mode), |ui| {
                        ui.selectable_value(self, mode, mode.label());
                    });
                }
            });
    }

    fn path() -> Option<PathBuf> {
        (!cfg!(test))
            .then(|| {
                directories::ProjectDirs::from("io", "Buddy", "Buddy")
                    .map(|d| d.data_local_dir().join("overlay-renderer.json"))
            })
            .flatten()
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(self) -> anyhow::Result<()> {
        let Some(path) = Self::path() else {
            return Ok(());
        };
        self.save_to(&path)
    }

    fn save_to(self, path: &std::path::Path) -> anyhow::Result<()> {
        let dir = path.parent().expect("configuration directory");
        std::fs::create_dir_all(dir)?;
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut temp, &self)?;
        temp.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_replace_existing_value_without_touching_real_config() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("renderer.json");
        Mode::Vulkan.save_to(&path).unwrap();
        Mode::Window.save_to(&path).unwrap();
        assert_eq!(
            serde_json::from_slice::<Mode>(&std::fs::read(path).unwrap()).unwrap(),
            Mode::Window
        );
        assert_eq!(Mode::load(), Mode::Auto);
    }

    #[test]
    fn selection_and_fallback_are_truthful() {
        let window = Capabilities {
            window: true,
            vulkan: false,
            gamescope: false,
        };
        assert_eq!(Mode::Vulkan.resolve(window), Some(Mode::Window));
        assert_eq!(Mode::Auto.resolve(window), Some(Mode::Window));
        let deck = Capabilities {
            window: true,
            vulkan: true,
            gamescope: true,
        };
        assert_eq!(Mode::Auto.resolve(deck), Some(Mode::Gamescope));
        assert_eq!(Mode::Vulkan.resolve(deck), Some(Mode::Vulkan));
        let viewer = Capabilities {
            window: false,
            vulkan: false,
            gamescope: false,
        };
        assert_eq!(Mode::Auto.resolve(viewer), None);
        for mode in [Mode::Auto, Mode::Window, Mode::Vulkan, Mode::Gamescope] {
            assert_eq!(
                serde_json::from_slice::<Mode>(&serde_json::to_vec(&mode).unwrap()).unwrap(),
                mode
            );
        }
    }
}
