use crate::{analyst, db};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use dk2b_report_types::{Packet, PeerObservation, Report};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{path::PathBuf, sync::Arc};
use tower_http::services::ServeDir;

#[derive(Clone)]
pub struct Service {
    pub db: PgPool,
    pub endpoint_id: String,
    pub workdir: PathBuf,
    pub assets: Arc<dk2b_dota_assets::Assets>,
}

pub fn router(state: Service, web: PathBuf) -> Router {
    Router::new()
        .route("/api/status", get(status))
        .route("/api/ai/defaults", get(ai_defaults))
        .route("/api/reference", get(reference))
        .route("/api/reports", get(list))
        .route("/api/reports/delete", post(delete_reports))
        .route("/api/reports/{id}", get(detail))
        .route("/api/reports/{id}/packets/{packet}", get(packet))
        .route("/api/reports/{id}/chat", get(chat).post(ask))
        .route("/api/icons/{kind}/{key}", get(icon))
        .fallback_service(ServeDir::new(web).precompressed_gzip())
        .with_state(state)
}

struct Error(StatusCode, String);
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}
impl From<anyhow::Error> for Error {
    fn from(error: anyhow::Error) -> Self {
        eprintln!("Review request failed: {error:#}");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Report service error".into(),
        )
    }
}
fn absent() -> Error {
    Error(
        StatusCode::NOT_FOUND,
        "Report or recorded packet not found".into(),
    )
}

async fn status(State(s): State<Service>) -> Json<Value> {
    Json(json!({"endpoint_id":s.endpoint_id,"format":dk2b_report_types::VERSION}))
}

async fn ai_defaults() -> Json<dk2b_report_types::AnalystSettings> {
    Json(analyst::defaults())
}

#[derive(Deserialize)]
struct ReferenceQuery {
    report: Option<String>,
}
async fn reference(
    State(s): State<Service>,
    Query(query): Query<ReferenceQuery>,
) -> Result<Response, Error> {
    if let Some(id) = query.report {
        let report = db::metadata(&s.db, &id).await?.ok_or_else(absent)?;
        let bundle = report
            .reference
            .and_then(|v| serde_json::from_value::<dk2b_dota_assets::reference::Bundle>(v).ok())
            .filter(|b| b.valid());
        let data = bundle
            .map(|b| json!({"items":b.items,"abilities":b.abilities,"heroes":b.heroes}))
            .unwrap_or_else(|| json!({}));
        return Ok((
            [(header::CACHE_CONTROL, "private, max-age=3600")],
            Json(data),
        )
            .into_response());
    }
    // Older clients do not identify a match. Returning no facts is safer than
    // silently applying current game mechanics to an archived report.
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(json!({}))).into_response())
}

async fn list(State(s): State<Service>) -> Result<Json<Vec<Value>>, Error> {
    Ok(Json(db::listing(&s.db).await?))
}

#[derive(Deserialize)]
struct DeleteReports {
    ids: Vec<String>,
}
async fn delete_reports(
    State(s): State<Service>,
    Json(request): Json<DeleteReports>,
) -> Result<Json<Value>, Error> {
    if request.ids.is_empty()
        || request
            .ids
            .iter()
            .any(|id| uuid::Uuid::parse_str(id).is_err())
    {
        return Err(Error(
            StatusCode::BAD_REQUEST,
            "Select valid reports".into(),
        ));
    }
    let removed = db::delete(&s.db, &request.ids).await?;
    eprintln!(
        "Reviewer deleted reports count={removed} ids={:?}",
        request.ids
    );
    Ok(Json(json!({"deleted":removed})))
}
async fn detail(State(s): State<Service>, Path(id): Path<String>) -> Result<Json<Report>, Error> {
    Ok(Json(db::manifest(&s.db, &id).await?.ok_or_else(absent)?))
}

#[derive(Deserialize)]
struct Position {
    clock: Option<f64>,
}
#[derive(Serialize)]
struct DetailPacket {
    #[serde(flatten)]
    packet: Packet,
    teammates: Vec<PeerObservation>,
}
async fn packet(
    State(s): State<Service>,
    Path((id, pid)): Path<(String, i64)>,
    Query(at): Query<Position>,
) -> Result<Json<DetailPacket>, Error> {
    if at.clock.is_some_and(|c| !c.is_finite()) {
        return Err(Error(StatusCode::BAD_REQUEST, "Invalid match clock".into()));
    }
    let packet = db::packet(&s.db, &id, pid).await?.ok_or_else(absent)?;
    let teammates = db::peers_at(&s.db, &id, &packet, at.clock).await?;
    Ok(Json(DetailPacket { packet, teammates }))
}

async fn chat(State(s): State<Service>, Path(id): Path<String>) -> Result<Json<Vec<Value>>, Error> {
    Ok(Json(analyst::history(&s.db, &id).await?))
}
#[derive(Deserialize)]
struct Ask {
    question: String,
    packet_id: i64,
    requested_clock: Option<f64>,
    language: String,
    #[serde(default)]
    ai: dk2b_report_types::AnalystSettings,
}
async fn ask(
    State(s): State<Service>,
    Path(id): Path<String>,
    Json(request): Json<Ask>,
) -> Result<(StatusCode, Json<Value>), Error> {
    let question = request.question.trim();
    if question.is_empty()
        || question.len() > 8192
        || !matches!(request.language.as_str(), "ru" | "en")
        || request.requested_clock.is_some_and(|c| !c.is_finite())
    {
        return Err(Error(
            StatusCode::BAD_REQUEST,
            "Invalid question, clock or language".into(),
        ));
    }
    let seq = analyst::launch(
        &s.db,
        &id,
        request.packet_id,
        request.requested_clock,
        question,
        &request.language,
        &s.workdir,
        request.ai,
    )
    .await
    .map_err(|e| Error(StatusCode::CONFLICT, e.to_string()))?;
    Ok((StatusCode::ACCEPTED, Json(json!({"id":seq}))))
}

async fn icon(State(s): State<Service>, Path((kind, key)): Path<(String, String)>) -> Response {
    if !matches!(&kind[..], "heroes" | "items" | "abilities")
        || !dk2b_dota_assets::valid(&kind, &key)
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    match s.assets.get(&kind, &key).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "public, max-age=86400"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
