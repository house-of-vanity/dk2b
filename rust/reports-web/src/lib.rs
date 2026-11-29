#[cfg(target_arch = "wasm32")]
mod app;
#[cfg(target_arch = "wasm32")]
mod net;
#[cfg(any(test, target_arch = "wasm32"))]
mod review;
#[cfg(target_arch = "wasm32")]
mod view;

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
