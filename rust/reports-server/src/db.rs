use anyhow::{Context, Result, ensure};
use dk2b_report_types::{Packet, PeerObservation, Report};
use serde_json::{Value, json, value::RawValue};
use sqlx::{PgPool, Row, types::Json};

pub async fn initialize(db: &PgPool) -> Result<()> {
    sqlx::raw_sql(include_str!("schema.sql"))
        .execute(db)
        .await?;
    Ok(())
}

/// An ACK is issued only after this entire transaction commits, including every packet.
pub async fn import(db: &PgPool, sender: &str, digest: &str, mut report: Report) -> Result<String> {
    let id = report.id.clone();
    let packets = std::mem::take(&mut report.packets);
    let peers = std::mem::take(&mut report.teammates);
    let mut tx = db.begin().await?;
    let inserted = sqlx::query("INSERT INTO dk2b_reports(id,sender,digest,metadata) VALUES ($1,$2,$3,$4) ON CONFLICT (id) DO NOTHING")
        .bind(&id).bind(sender).bind(digest).bind(Json(&report)).execute(&mut *tx).await?.rows_affected();
    if inserted == 0 {
        let same: bool =
            sqlx::query_scalar("SELECT sender=$2 AND digest=$3 FROM dk2b_reports WHERE id=$1")
                .bind(&id)
                .bind(sender)
                .bind(digest)
                .fetch_one(&mut *tx)
                .await?;
        ensure!(same, "Report ID already belongs to a different upload");
        tx.commit().await?;
        return Ok(id);
    }
    for chunk in packets.chunks(96) {
        sqlx::query("INSERT INTO dk2b_report_packets(report_id,id,session_id,received_ms,clock,raw)
            SELECT $1,p.id,p.session,p.ms,p.clock,p.raw::json FROM unnest($2::bigint[],$3::bigint[],$4::bigint[],$5::float8[],$6::text[]) p(id,session,ms,clock,raw)")
            .bind(&id).bind(chunk.iter().map(|p|p.id).collect::<Vec<_>>())
            .bind(chunk.iter().map(|p|p.session_id).collect::<Vec<_>>())
            .bind(chunk.iter().map(|p|p.received_ms).collect::<Vec<_>>())
            .bind(chunk.iter().map(|p|p.clock).collect::<Vec<_>>())
            .bind(chunk.iter().map(|p|p.raw.get()).collect::<Vec<_>>()).execute(&mut *tx).await?;
    }
    for chunk in peers.chunks(64) {
        sqlx::query("INSERT INTO dk2b_report_peers(report_id,peer,clock,received_ms,body)
            SELECT $1,p.peer,p.clock,p.ms,p.body::json FROM unnest($2::text[],$3::float8[],$4::bigint[],$5::text[]) p(peer,clock,ms,body)")
            .bind(&id).bind(chunk.iter().map(|p|p.peer.as_str()).collect::<Vec<_>>())
            .bind(chunk.iter().map(|p|p.clock).collect::<Vec<_>>())
            .bind(chunk.iter().map(|p|p.received_ms).collect::<Vec<_>>())
            .bind(chunk.iter().map(serde_json::to_string).collect::<serde_json::Result<Vec<_>>>()?).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(id)
}

pub async fn listing(db: &PgPool) -> Result<Vec<Value>> {
    let rows = sqlx::query(
        "SELECT r.id, coalesce(nullif(btrim(metadata->>'nickname'),''),left(r.sender,12)) AS nickname, metadata->'summary'->>'hero' AS hero,
        metadata->>'comment' AS comment, coalesce((metadata->'cursor'->>'requested_clock')::float8,p.clock) AS clock,
        (metadata->>'created_ms')::bigint AS created_ms FROM dk2b_reports r
        JOIN dk2b_report_packets p ON p.report_id=r.id AND p.id=(metadata->'cursor'->>'packet_id')::bigint
        ORDER BY r.seq DESC",
    )
    .fetch_all(db)
    .await?;
    Ok(rows.iter().map(|r|json!({"id":r.get::<String,_>("id"),"nickname":r.get::<String,_>("nickname"),
        "hero":r.get::<String,_>("hero"),"comment":r.get::<String,_>("comment"),
        "created_ms":r.get::<i64,_>("created_ms"),"requested_clock":r.get::<Option<f64>,_>("clock")})).collect())
}

/// Foreign keys remove packets, peers and analyst conversations atomically.
pub async fn delete(db: &PgPool, ids: &[String]) -> Result<u64> {
    Ok(sqlx::query("DELETE FROM dk2b_reports WHERE id = ANY($1)")
        .bind(ids)
        .execute(db)
        .await?
        .rows_affected())
}

pub async fn metadata(db: &PgPool, id: &str) -> Result<Option<Report>> {
    Ok(
        sqlx::query_scalar::<_, Json<Report>>("SELECT metadata FROM dk2b_reports WHERE id=$1")
            .bind(id)
            .fetch_optional(db)
            .await?
            .map(|j| j.0),
    )
}

pub async fn manifest(db: &PgPool, id: &str) -> Result<Option<Report>> {
    let Some(mut report) = metadata(db, id).await? else {
        return Ok(None);
    };
    let rows = sqlx::query("SELECT id,session_id,received_ms,clock FROM dk2b_report_packets WHERE report_id=$1 ORDER BY id")
        .bind(id).fetch_all(db).await?;
    report.packets = rows
        .iter()
        .map(|r| Packet {
            id: r.get("id"),
            session_id: r.get("session_id"),
            received_ms: r.get("received_ms"),
            clock: r.get("clock"),
            raw: RawValue::NULL.to_owned(),
        })
        .collect();
    Ok(Some(report))
}

pub async fn packet(db: &PgPool, id: &str, pid: i64) -> Result<Option<Packet>> {
    let row=sqlx::query("SELECT id,session_id,received_ms,clock,raw::text AS raw FROM dk2b_report_packets WHERE report_id=$1 AND id=$2")
        .bind(id).bind(pid).fetch_optional(db).await?;
    row.map(|r| {
        Ok(Packet {
            id: r.get("id"),
            session_id: r.get("session_id"),
            received_ms: r.get("received_ms"),
            clock: r.get("clock"),
            raw: RawValue::from_string(r.get("raw")).context("Invalid stored packet")?,
        })
    })
    .transpose()
}

pub async fn peers_at(
    db: &PgPool,
    id: &str,
    p: &Packet,
    clock: Option<f64>,
) -> Result<Vec<PeerObservation>> {
    let selected = clock.or(p.clock);
    let rows = sqlx::query_scalar::<_,Json<PeerObservation>>("SELECT DISTINCT ON (peer) body
        FROM dk2b_report_peers WHERE report_id=$1 AND ($2::float8 IS NULL OR clock<=$2)
          AND (NOT (body->>'stale')::boolean OR (body->>'observed_clock')::float8<$2 OR received_ms<=$3)
        ORDER BY peer,clock DESC,seq DESC")
        .bind(id).bind(selected).bind(p.received_ms).fetch_all(db).await?;
    Ok(rows
        .into_iter()
        .map(|Json(mut peer)| {
            peer.stale |= selected.is_some_and(|t| t - peer.observed_clock > 25.)
                || p.received_ms.saturating_sub(peer.received_ms) > 25_000;
            peer
        })
        .collect())
}
