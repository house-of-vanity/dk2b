#[cfg(target_arch = "wasm32")]
mod app;
#[cfg(target_arch = "wasm32")]
mod net;
#[cfg(any(test, target_arch = "wasm32"))]
mod review;
#[cfg(target_arch = "wasm32")]
mod view;

// Reuse desktop matching, localized mechanics and reference cards in the browser.
#[cfg(target_arch = "wasm32")]
#[path = "../../app/src/chat_layout.rs"]
mod chat_layout;
#[cfg(target_arch = "wasm32")]
#[path = "../../app/src/entities.rs"]
#[allow(dead_code)]
mod entities;
#[cfg(target_arch = "wasm32")]
#[path = "../../app/src/entity_tooltip.rs"]
mod entity_tooltip;
#[cfg(target_arch = "wasm32")]
mod i18n;
#[cfg(target_arch = "wasm32")]
#[path = "../../app/src/phosphor.rs"]
mod phosphor;
#[cfg(target_arch = "wasm32")]
mod rich_text;
#[cfg(target_arch = "wasm32")]
#[path = "../../app/src/ui/timeline.rs"]
mod timeline;
#[cfg(target_arch = "wasm32")]
mod model {
    pub use dk2b_report_types::{ArchiveTimeline, LocalCombatEvent, LocalCombatKind};
}
#[cfg(target_arch = "wasm32")]
const GREEN: egui::Color32 = app::MINT;
#[cfg(target_arch = "wasm32")]
const MUTED: egui::Color32 = app::MUTED;
#[cfg(target_arch = "wasm32")]
fn clock_label(clock: f64) -> String {
    review::clock_text(Some(clock))
}
#[cfg(target_arch = "wasm32")]
mod icons {
    pub use crate::app::Icons;
}
#[cfg(target_arch = "wasm32")]
mod assets {
    pub fn valid(kind: &str, name: &str) -> bool {
        matches!(kind, "heroes" | "items" | "abilities")
            && !name.is_empty()
            && name.len() <= 120
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    }
}

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub async fn start(canvas: web_sys::HtmlCanvasElement) -> Result<(), JsValue> {
    let surface = canvas.clone();
    eframe::WebRunner::new()
        .start(
            canvas,
            Default::default(),
            Box::new(move |cc| Ok(Box::new(app::Reports::new(cc, surface)))),
        )
        .await
}
