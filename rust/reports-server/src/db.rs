use anyhow::{Context, Result, ensure};
use dk2b_report_types::{Packet, PeerObservation, Report};
use serde_json::{Value, json, value::RawValue};
use sqlx::{PgPool, Row, types::Json};
use std::io::{Read, Write};

pub async fn initialize(db: &PgPool) -> Result<()> {
    sqlx::raw_sql(include_str!("schema.sql"))
        .execute(db)
        .await?;
    Ok(())
}

/// A receipt is visible only after the import transaction commits. Never disclose
/// another sender's report or accept an ID with different archive bytes.
pub async fn has_receipt(db: &PgPool, sender: &str, id: &str, digest: &str) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM dk2b_reports WHERE id=$1 AND sender=$2 AND digest=$3)",
    )
    .bind(id)
    .bind(sender)
    .bind(digest)
    .fetch_one(db)
    .await?)
}

/// An ACK is issued only after this entire transaction commits, including every packet.
pub async fn import(db: &PgPool, sender: &str, digest: &str, report: Report) -> Result<String> {
    let game = crate::plugins::for_report(&report)?;
    if has_receipt(db, sender, &report.id, digest).await? {
        return Ok(report.id.clone());
    }
    let (mut report, review_index) = tokio::task::spawn_blocking(move || -> Result<_> {
        let index = game.index(&report)?;
        Ok((report, index))
    })
    .await??;
    let id = report.id.clone();
    let packets = std::mem::take(&mut report.packets);
    let peers = std::mem::take(&mut report.teammates);
    let mut tx = db.begin().await?;
    let inserted = sqlx::query("INSERT INTO dk2b_reports(id,sender,digest,metadata,review_index) VALUES ($1,$2,$3,$4,$5) ON CONFLICT (id) DO NOTHING")
        .bind(&id).bind(sender).bind(digest).bind(Json(&report)).bind(Json(&review_index)).execute(&mut *tx).await?.rows_affected();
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
    let (packets, blocks) =
        tokio::task::spawn_blocking(move || compress_packets(packets)).await??;
    copy_blocks(&mut tx, &id, blocks).await?;
    copy_packets(&mut tx, &id, packets).await?;
    copy_peers(&mut tx, &id, peers).await?;
    tx.commit().await?;
    Ok(id)
}

pub async fn listing(db: &PgPool) -> Result<Vec<Value>> {
    let rows = sqlx::query(
        "SELECT r.id, coalesce(nullif(btrim(metadata->>'nickname'),''),left(r.sender,12)) AS nickname, metadata->'summary'->>'hero' AS hero, coalesce(metadata->>'game_id','dota2') AS game_id,
        metadata->>'comment' AS comment, coalesce((metadata->'cursor'->>'requested_clock')::float8,p.clock) AS clock,
        (metadata->>'created_ms')::bigint AS created_ms FROM dk2b_reports r
        JOIN dk2b_report_packets p ON p.report_id=r.id AND p.id=(metadata->'cursor'->>'packet_id')::bigint
        ORDER BY r.seq DESC",
    )
    .fetch_all(db)
    .await?;
    Ok(rows.iter().map(|r|json!({"id":r.get::<String,_>("id"),"nickname":r.get::<String,_>("nickname"),
        "hero":r.get::<String,_>("hero"),"game_id":r.get::<String,_>("game_id"),"comment":r.get::<String,_>("comment"),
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
    let row=sqlx::query("SELECT p.id,p.session_id,p.received_ms,p.clock,p.raw::text AS raw,p.raw_gzip,p.block_slot,b.codec,b.data AS block_data FROM dk2b_report_packets p LEFT JOIN dk2b_report_blocks b ON b.report_id=p.report_id AND b.block_no=p.block_no WHERE p.report_id=$1 AND p.id=$2")
        .bind(id).bind(pid).fetch_optional(db).await?;
    tokio::task::spawn_blocking(move || {
        row.map(|r| {
            Ok(Packet {
                id: r.get("id"),
                session_id: r.get("session_id"),
                received_ms: r.get("received_ms"),
                clock: r.get("clock"),
                raw: decode_packet_row(&r)?,
            })
        })
        .transpose()
    })
    .await?
}

pub fn decode_raw(raw: String, gzip: Option<Vec<u8>>) -> Result<Box<RawValue>> {
    let raw = if let Some(gzip) = gzip {
        let mut text = String::new();
        flate2::read::GzDecoder::new(gzip.as_slice())
            .take(768 * 1024 * 1024 + 1)
            .read_to_string(&mut text)?;
        ensure!(
            text.len() <= 768 * 1024 * 1024,
            "Stored snapshot exceeds size limit"
        );
        text
    } else {
        raw
    };
    RawValue::from_string(raw).context("Invalid stored packet")
}

pub fn decode_packet_row(row: &sqlx::postgres::PgRow) -> Result<Box<RawValue>> {
    let slot: Option<i16> = row.try_get("block_slot")?;
    if let Some(slot) = slot {
        let version: Option<i64> = row.try_get("codec")?;
        ensure!(
            version == Some(buddy_report_blocks::VERSION),
            "Unknown or missing shared packet block"
        );
        let bytes: Option<Vec<u8>> = row.try_get("block_data")?;
        let data = buddy_report_blocks::decode(&bytes.context("Missing packet block bytes")?)?;
        let packet = data
            .get(usize::try_from(slot)?)
            .context("Invalid block slot")?
            .clone();
        Ok(RawValue::from_string(packet)?)
    } else {
        decode_raw(row.get("raw"), row.get("raw_gzip"))
    }
}
struct CompressedPacket {
    packet: Packet,
    gzip: Option<Vec<u8>>,
    block: Option<(i64, i16)>,
}
struct CompressedBlock {
    number: i64,
    count: i32,
    data: Vec<u8>,
}
fn compress_packets(packets: Vec<Packet>) -> Result<(Vec<CompressedPacket>, Vec<CompressedBlock>)> {
    use buddy_report_blocks as codec;
    let mut stored = Vec::with_capacity(packets.len());
    let mut blocks = Vec::new();
    let mut pending = Vec::<Packet>::new();
    let mut size = 6;
    let flush = |pending: &mut Vec<Packet>,
                 blocks: &mut Vec<CompressedBlock>,
                 stored: &mut Vec<CompressedPacket>|
     -> Result<()> {
        if pending.is_empty() {
            return Ok(());
        }
        let data = codec::encode(pending.iter().map(|p| p.raw.get()))?;
        ensure!(
            codec::decode(&data)?
                .iter()
                .map(String::as_str)
                .eq(pending.iter().map(|p| p.raw.get())),
            "Block round-trip mismatch"
        );
        let number = blocks.len() as i64 + 1;
        let count = pending.len() as i32;
        blocks.push(CompressedBlock {
            number,
            count,
            data,
        });
        for (i, mut packet) in pending.drain(..).enumerate() {
            packet.raw = RawValue::NULL.to_owned();
            stored.push(CompressedPacket {
                packet,
                gzip: None,
                block: Some((number, i as i16)),
            });
        }
        Ok(())
    };
    for mut packet in packets {
        let len = packet.raw.get().len() + 4;
        if !pending.is_empty()
            && (pending.len() >= codec::MAX_PACKETS || size + len > codec::TARGET_BYTES)
        {
            flush(&mut pending, &mut blocks, &mut stored)?;
            size = 6;
        }
        if len + 6 > codec::MAX_RAW_BYTES {
            let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            gzip.write_all(packet.raw.get().as_bytes())?;
            packet.raw = RawValue::NULL.to_owned();
            stored.push(CompressedPacket {
                packet,
                gzip: Some(gzip.finish()?),
                block: None,
            });
        } else {
            size += len;
            pending.push(packet);
        }
    }
    flush(&mut pending, &mut blocks, &mut stored)?;
    Ok((stored, blocks))
}
async fn copy_blocks(
    db: &mut sqlx::PgConnection,
    id: &str,
    blocks: Vec<CompressedBlock>,
) -> Result<()> {
    for block in blocks {
        sqlx::query("INSERT INTO dk2b_report_blocks(report_id,block_no,codec,packet_count,data) VALUES($1,$2,$3,$4,$5)")
            .bind(id).bind(block.number).bind(buddy_report_blocks::VERSION).bind(block.count).bind(block.data).execute(&mut *db).await?;
    }
    Ok(())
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

// COPY streams binary rows in bounded buffers instead of waiting for one INSERT
// round trip per 96 snapshots. Both copies remain inside the report transaction.
fn copy_header() -> Vec<u8> {
    let mut data = b"PGCOPY\n\xff\r\n\0".to_vec();
    data.extend_from_slice(&0_i32.to_be_bytes());
    data.extend_from_slice(&0_i32.to_be_bytes());
    data
}
fn field(data: &mut Vec<u8>, value: &[u8]) {
    data.extend_from_slice(&(value.len() as i32).to_be_bytes());
    data.extend_from_slice(value);
}
fn clock_field(data: &mut Vec<u8>, value: Option<f64>) {
    if let Some(value) = value {
        field(data, &value.to_be_bytes());
    } else {
        data.extend_from_slice(&(-1_i32).to_be_bytes());
    }
}
async fn copy_packets(
    db: &mut sqlx::PgConnection,
    id: &str,
    packets: Vec<CompressedPacket>,
) -> Result<()> {
    let count = packets.len();
    let started = std::time::Instant::now();
    let mut copy = db.copy_in_raw("COPY dk2b_report_packets(report_id,id,session_id,received_ms,clock,raw,raw_gzip,block_no,block_slot) FROM STDIN WITH (FORMAT binary)").await?;
    let mut data = copy_header();
    let mut sent = 0;
    for (index, stored) in packets.into_iter().enumerate() {
        let packet = stored.packet;
        data.extend_from_slice(&9_i16.to_be_bytes());
        field(&mut data, id.as_bytes());
        field(&mut data, &packet.id.to_be_bytes());
        field(&mut data, &packet.session_id.to_be_bytes());
        field(&mut data, &packet.received_ms.to_be_bytes());
        clock_field(&mut data, packet.clock);
        field(&mut data, packet.raw.get().as_bytes());
        if let Some(gzip) = stored.gzip {
            field(&mut data, &gzip);
        } else {
            data.extend_from_slice(&(-1_i32).to_be_bytes());
        }
        if let Some((number, slot)) = stored.block {
            field(&mut data, &number.to_be_bytes());
            field(&mut data, &slot.to_be_bytes());
        } else {
            data.extend_from_slice(&(-1_i32).to_be_bytes());
            data.extend_from_slice(&(-1_i32).to_be_bytes());
        }
        if data.len() >= 1024 * 1024 {
            sent += data.len();
            copy.send(data.as_slice()).await?;
            data.clear();
        }
        if (index + 1) % 2000 == 0 {
            eprintln!(
                "Report database copy id={id} packets={}/{count} bytes={} elapsed_ms={}",
                index + 1,
                sent + data.len(),
                started.elapsed().as_millis()
            );
        }
    }
    data.extend_from_slice(&(-1_i16).to_be_bytes());
    copy.send(data.as_slice()).await?;
    let inserted = copy.finish().await?;
    ensure!(inserted == count as u64, "Incomplete report packet copy");
    eprintln!(
        "Report database packets copied id={id} packets={count} elapsed_ms={}",
        started.elapsed().as_millis()
    );
    Ok(())
}
async fn copy_peers(
    db: &mut sqlx::PgConnection,
    id: &str,
    peers: Vec<PeerObservation>,
) -> Result<()> {
    if peers.is_empty() {
        return Ok(());
    }
    let count = peers.len();
    let mut copy = db.copy_in_raw("COPY dk2b_report_peers(report_id,peer,clock,received_ms,body) FROM STDIN WITH (FORMAT binary)").await?;
    let mut data = copy_header();
    for peer in peers {
        data.extend_from_slice(&5_i16.to_be_bytes());
        field(&mut data, id.as_bytes());
        field(&mut data, peer.peer.as_bytes());
        clock_field(&mut data, Some(peer.clock));
        field(&mut data, &peer.received_ms.to_be_bytes());
        field(&mut data, &serde_json::to_vec(&peer)?);
        if data.len() >= 1024 * 1024 {
            copy.send(data.as_slice()).await?;
            data.clear();
        }
    }
    data.extend_from_slice(&(-1_i16).to_be_bytes());
    copy.send(data.as_slice()).await?;
    ensure!(
        copy.finish().await? == count as u64,
        "Incomplete report peer copy"
    );
    Ok(())
}

pub async fn review_index(db: &PgPool, id: &str) -> Result<Option<Value>> {
    use futures_util::TryStreamExt;
    let Some(report) = manifest(db, id).await? else {
        return Ok(None);
    };
    let game = crate::plugins::for_report(&report)?;
    if let Some(Json(index)) = sqlx::query_scalar::<_, Json<Value>>(
        "SELECT review_index FROM dk2b_reports WHERE id=$1 AND review_index IS NOT NULL",
    )
    .bind(id)
    .fetch_optional(db)
    .await?
    {
        if index["version"].as_u64() == Some(game.index_version as u64) {
            return Ok(Some(index));
        }
    }
    let mut builder = (game.builder)(&report);
    let mut rows=sqlx::query("SELECT id,session_id,received_ms,clock,raw::text AS raw,raw_gzip,block_no,block_slot FROM dk2b_report_packets WHERE report_id=$1 ORDER BY id").bind(id).fetch(db);
    let mut cached = None::<(i64, Vec<String>)>;
    while let Some(row) = rows.try_next().await? {
        let block_no: Option<i64> = row.get("block_no");
        let packed_raw = if let Some(number) = block_no {
            if cached.as_ref().is_none_or(|(n, _)| *n != number) {
                let (version, data): (i64, Vec<u8>) = sqlx::query_as(
                    "SELECT codec,data FROM dk2b_report_blocks WHERE report_id=$1 AND block_no=$2",
                )
                .bind(id)
                .bind(number)
                .fetch_one(db)
                .await?;
                ensure!(
                    version == buddy_report_blocks::VERSION,
                    "Unknown packet codec"
                );
                let decoded =
                    tokio::task::spawn_blocking(move || buddy_report_blocks::decode(&data))
                        .await??;
                cached = Some((number, decoded));
            }
            let slot: i16 = row.get("block_slot");
            Some(
                cached
                    .as_ref()
                    .and_then(|(_, p)| p.get(slot as usize))
                    .context("Invalid block slot")?
                    .clone(),
            )
        } else {
            None
        };
        builder = tokio::task::spawn_blocking(move || -> Result<_> {
            let packet = Packet {
                id: row.get("id"),
                session_id: row.get("session_id"),
                received_ms: row.get("received_ms"),
                clock: row.get("clock"),
                raw: if let Some(raw) = packed_raw {
                    RawValue::from_string(raw)?
                } else {
                    decode_raw(row.get("raw"), row.get("raw_gzip"))?
                },
            };
            builder.observe(&packet);
            Ok(builder)
        })
        .await??;
    }
    drop(rows);
    let index = builder.finish(&report)?;
    sqlx::query("UPDATE dk2b_reports SET review_index=$2 WHERE id=$1")
        .bind(id)
        .bind(Json(&index))
        .execute(db)
        .await?;
    Ok(Some(index))
}

#[cfg(test)]
#[test]
fn report_storage_uses_shared_codec_and_keeps_packet_identity() -> Result<()> {
    let packets: Vec<_> = (1..=130)
        .map(|id| Packet {
            id,
            session_id: 1,
            received_ms: id * 10,
            clock: Some(id as f64),
            raw: RawValue::from_string(format!(r#"{{"id":{id},"text":"repeat"}} "#)).unwrap(),
        })
        .collect();
    let expected: Vec<_> = packets.iter().map(|p| p.raw.get().to_owned()).collect();
    let (rows, blocks) = compress_packets(packets)?;
    assert_eq!(blocks.len(), 3);
    assert_eq!(rows.len(), 130);
    assert!(rows.iter().all(|p| p.gzip.is_none() && p.block.is_some()));
    let decoded: Vec<_> = blocks
        .iter()
        .map(|b| buddy_report_blocks::decode(&b.data))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect();
    assert_eq!(decoded, expected);
    assert_eq!(rows.last().unwrap().packet.id, 130);
    assert_eq!(rows.last().unwrap().block, Some((3, 1)));
    Ok(())
}
