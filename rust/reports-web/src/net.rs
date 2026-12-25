use crate::app::{Event, Inbox};
use egui::{ColorImage, Context};
use serde::de::DeserializeOwned;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Request, RequestInit, Response};

fn js_error(error: JsValue) -> String {
    error.as_string().unwrap_or_else(|| format!("{error:?}"))
}

async fn request(url: &str, body: Option<String>) -> Result<Response, String> {
    let options = RequestInit::new();
    if let Some(body) = &body {
        options.set_method("POST");
        options.set_body(&JsValue::from_str(body));
    }
    let request = Request::new_with_str_and_init(url, &options).map_err(js_error)?;
    if body.is_some() {
        request
            .headers()
            .set("Content-Type", "application/json")
            .map_err(js_error)?;
    }
    let window = web_sys::window().ok_or("Browser window unavailable")?;
    let response = JsFuture::from(window.fetch_with_request(&request))
        .await
        .map_err(js_error)?
        .dyn_into::<Response>()
        .map_err(js_error)?;
    if !response.ok() {
        let text = JsFuture::from(response.text().map_err(js_error)?)
            .await
            .map_err(js_error)?
            .as_string()
            .unwrap_or_default();
        return Err(format!(
            "HTTP {} · {}",
            response.status(),
            text.chars().take(400).collect::<String>()
        ));
    }
    Ok(response)
}

pub fn get<T: DeserializeOwned + 'static>(
    ctx: &Context,
    inbox: &Inbox,
    url: String,
    event: impl FnOnce(Result<T, String>) -> Event + 'static,
) {
    let (ctx, inbox) = (ctx.clone(), inbox.clone());
    spawn_local(async move {
        let result = async {
            let response = request(&url, None).await?;
            let text = JsFuture::from(response.text().map_err(js_error)?)
                .await
                .map_err(js_error)?
                .as_string()
                .ok_or("Invalid text response")?;
            serde_json::from_str(&text).map_err(|err| err.to_string())
        }
        .await;
        inbox.borrow_mut().push(event(result));
        ctx.request_repaint();
    });
}

pub fn ask(ctx: &Context, inbox: &Inbox, id: String, body: String) {
    let (ctx, inbox) = (ctx.clone(), inbox.clone());
    spawn_local(async move {
        let result = request(&format!("/api/reports/{id}/chat"), Some(body))
            .await
            .map(|_| ());
        inbox.borrow_mut().push(Event::Sent(id, result));
        ctx.request_repaint();
    });
}

pub fn delete(ctx: &Context, inbox: &Inbox, ids: Vec<String>) {
    let (ctx, inbox) = (ctx.clone(), inbox.clone());
    spawn_local(async move {
        let result = request(
            "/api/reports/delete",
            Some(serde_json::json!({"ids":ids}).to_string()),
        )
        .await
        .map(|_| ());
        inbox.borrow_mut().push(Event::Deleted(ids, result));
        ctx.request_repaint();
    });
}

pub fn icon(ctx: &Context, inbox: &Inbox, kind: &str, key: &str) {
    let (ctx, inbox) = (ctx.clone(), inbox.clone());
    let path = format!("{kind}/{key}");
    spawn_local(async move {
        let result = async {
            let response = request(&format!("/api/icons/{path}"), None).await?;
            let buffer = JsFuture::from(response.array_buffer().map_err(js_error)?)
                .await
                .map_err(js_error)?;
            let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
            let image = image::load_from_memory(&bytes)
                .map_err(|e| e.to_string())?
                .thumbnail(128, 96)
                .to_rgba8();
            Ok::<_, String>(ColorImage::from_rgba_unmultiplied(
                [image.width() as usize, image.height() as usize],
                image.as_raw(),
            ))
        }
        .await;
        inbox.borrow_mut().push(Event::Icon(path, result.ok()));
        ctx.request_repaint();
    });
}

pub fn terrain(ctx: &Context, inbox: &Inbox) {
    let (ctx, inbox) = (ctx.clone(), inbox.clone());
    spawn_local(async move {
        let result = async {
            let response = request("/api/terrain/7.42", None).await?;
            let buffer = JsFuture::from(response.array_buffer().map_err(js_error)?)
                .await
                .map_err(js_error)?;
            let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
            dota_review::review_map::decode(&bytes).map_err(|e| e.to_string())
        }
        .await;
        inbox.borrow_mut().push(Event::Terrain(result.ok()));
        ctx.request_repaint();
    });
}
