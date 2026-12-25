mod analyst;
mod db;
mod http;
mod plugins;
mod receive;

use anyhow::{Context, Result, ensure};
use sqlx::postgres::PgPoolOptions;
use std::{path::PathBuf, sync::Arc};

#[tokio::main]
async fn main() -> Result<()> {
    let url = std::env::var("DATABASE_URL")
        .context("Set DATABASE_URL to the reports PostgreSQL database")?;
    let bind = std::env::var("DK2B_REPORT_LISTEN").unwrap_or_else(|_| "127.0.0.1:8090".into());
    let data = std::env::var_os("DK2B_REPORT_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("reports-data"));
    let web = match std::env::var_os("DK2B_REPORT_WEB_DIR") {
        Some(path) => PathBuf::from(path),
        None => std::env::current_exe()?
            .parent()
            .context("Missing application directory")?
            .join("reports-web"),
    };
    ensure!(
        web.join("index.html").is_file(),
        "Missing web assets at {} (set DK2B_REPORT_WEB_DIR)",
        web.display()
    );
    std::fs::create_dir_all(&data)?;
    let db = PgPoolOptions::new()
        .max_connections(12)
        .connect(&url)
        .await
        .context("Connect to reports PostgreSQL")?;
    // A single receiver owns the job recovery pass and the stable iroh identity.
    let mut owner = db.acquire().await?;
    let acquired: bool = sqlx::query_scalar(
        "SELECT pg_try_advisory_lock(hashtext(current_database()),hashtext('dk2b-reports-v1'))",
    )
    .fetch_one(&mut *owner)
    .await?;
    ensure!(
        acquired,
        "A report receiver is already running against this database"
    );
    db::initialize(&db).await?;
    sqlx::query("UPDATE dk2b_report_chat SET status='failed',error='Analysis interrupted by a server restart. Retry the question.' WHERE status='running'").execute(&db).await?;
    let endpoint = receive::bind(&data).await?;
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    let addr = listener.local_addr()?;
    let endpoint_id = endpoint.id().to_string();
    println!("Report endpoint {endpoint_id}\nReviewer HTTP {addr}");
    let assets = Arc::new(dk2b_dota_assets::Assets::new(data.join("icons"))?);
    let state = http::Service {
        db: db.clone(),
        endpoint_id,
        workdir: data.join("analysis"),
        assets,
    };
    let incoming = tokio::spawn(receive::serve(endpoint.clone(), db.clone()));
    let processor = tokio::spawn(db::process_inbox(db.clone()));
    let result = axum::serve(listener, http::router(state, web))
        .with_graceful_shutdown(shutdown())
        .await;
    endpoint.close().await;
    incoming.await?;
    processor.abort();
    let _ = processor.await;
    drop(owner);
    db.close().await;
    result?;
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("SIGTERM handler");
        tokio::select! {_ = terminate.recv()=>{}, _ = tokio::signal::ctrl_c()=>{}}
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
