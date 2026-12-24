use super::*;
use axum::{Json, Router, extract::State, http::StatusCode, response::IntoResponse, routing::post};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Default)]
struct Fixture {
    active: AtomicUsize,
    peak: AtomicUsize,
    fail: AtomicBool,
    lengths: Mutex<Vec<usize>>,
}
async fn reply(State(fixture): State<Arc<Fixture>>, Json(body): Json<Value>) -> impl IntoResponse {
    let active = fixture.active.fetch_add(1, Ordering::SeqCst) + 1;
    fixture.peak.fetch_max(active, Ordering::SeqCst);
    fixture
        .lengths
        .lock()
        .unwrap()
        .push(body["messages"].as_array().unwrap().len());
    tokio::time::sleep(Duration::from_millis(25)).await;
    fixture.active.fetch_sub(1, Ordering::SeqCst);
    if fixture.fail.swap(false, Ordering::SeqCst) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":"context length exceeded"})),
        );
    }
    (
        StatusCode::OK,
        Json(json!({"choices":[{"message":{"content":"{\"intents\":[]}"}}]})),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_tasks_use_one_provider_call_at_a_time_and_context_failure_renews_silently()
-> Result<()> {
    let dir = tempfile::tempdir()?;
    let fixture = Arc::new(Fixture::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let router = Router::new()
        .route("/chat/completions", post(reply))
        .with_state(fixture.clone());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let ai = AiService::new(
        AiDb {
            path: dir.path().join("unused.sqlite"),
        },
        dir.path().into(),
    );
    let config = AiConfig {
        enabled: true,
        model: "fixture".into(),
        base_url: format!("http://{address}"),
        ..Default::default()
    };
    let messages = vec![
        json!({"role":"system","content":"rules"}),
        json!({"role":"user","content":"{}"}),
    ];
    let (a, b) = tokio::join!(
        ai.overlay_turn(&config, "match:1", &messages),
        ai.overlay_turn(&config, "match:1", &messages)
    );
    a?;
    b?;
    fixture.fail.store(true, Ordering::SeqCst);
    ai.overlay_turn(&config, "match:1", &messages).await?;
    assert_eq!(fixture.peak.load(Ordering::SeqCst), 1);
    assert_eq!(*fixture.lengths.lock().unwrap(), vec![2, 4, 6, 2]);
    // Automatic turns don't accumulate dialogue and cannot interfere with chat/manual turns.
    ai.overlay_automatic_turn(&config, &messages).await?;
    ai.overlay_automatic_turn(&config, &messages).await?;
    assert_eq!(*fixture.lengths.lock().unwrap(), vec![2, 4, 6, 2, 2, 2]);
    server.abort();
    Ok(())
}
