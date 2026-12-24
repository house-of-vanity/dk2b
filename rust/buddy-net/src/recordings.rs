//! Game-independent read-only replication of immutable history and append-only live files.
//! Only local originals are exported; cached copies are never re-exported.
use crate::Transport;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub struct Library {
    pub protocol: &'static [u8],
    pub originals: PathBuf,
    pub cache: PathBuf,
    pub accept: fn(&str) -> bool,
    pub validate: fn(&mut fs::File) -> Result<()>,
    pub live: Option<Live>,
}

/// A plugin defines its own record format, namespace and validation. Live
/// files are append-only, newline-framed and have a distinct immutable archive.
#[derive(Clone)]
pub struct Live {
    pub accept: fn(&str) -> bool,
    pub completed_name: fn(&str) -> Option<String>,
    pub validate: fn(&mut fs::File) -> Result<()>,
}

const PIECE: usize = 32 * 1024;
const MAX_FILE: u64 = 64 << 20;
const MAX_CACHE: u64 = 8 << 30;
const PAGE: usize = 96;

#[derive(Serialize, Deserialize)]
enum Request {
    List(Option<String>),
    Read { name: String, offset: u64 },
    LiveList,
    LiveRead { name: String, offset: u64, end: u64 },
}

#[derive(Serialize, Deserialize)]
struct File {
    name: String,
    len: u64,
}

fn safe_name(name: &str) -> bool {
    name.len() <= 128
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        && !name.starts_with('.')
}
fn allowed(lib: &Library, name: &str) -> bool {
    safe_name(name) && (lib.accept)(name)
}
fn live_allowed(lib: &Library, name: &str) -> bool {
    safe_name(name) && lib.live.as_ref().is_some_and(|live| (live.accept)(name))
}

fn regular(path: &Path) -> Result<u64> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && (1..=MAX_FILE).contains(&meta.len()),
        "Invalid file"
    );
    Ok(meta.len())
}

pub fn reply_authorized(
    lib: &Library,
    peer: &str,
    allowed_peers: &std::collections::BTreeSet<String>,
    bytes: &[u8],
) -> Result<Vec<u8>> {
    ensure!(allowed_peers.contains(peer), "Unpaired recording peer");
    reply(lib, bytes)
}

pub fn reply(lib: &Library, bytes: &[u8]) -> Result<Vec<u8>> {
    ensure!(!lib.originals.is_symlink(), "Linked recording folder");
    match serde_json::from_slice(bytes)? {
        Request::List(before) => {
            let mut list = Vec::new();
            if lib.originals.is_dir() {
                for item in fs::read_dir(&lib.originals)?.flatten() {
                    let Ok(name) = item.file_name().into_string() else {
                        continue;
                    };
                    if allowed(lib, &name)
                        && before.as_ref().is_none_or(|b| name < *b)
                        && let Ok(len) = regular(&item.path())
                    {
                        list.push(File { name, len });
                    }
                }
            }
            list.sort_unstable_by(|a, b| b.name.cmp(&a.name));
            list.truncate(PAGE);
            Ok(serde_json::to_vec(&list)?)
        }
        Request::LiveList => {
            ensure!(lib.live.is_some(), "Live replication unsupported");
            let mut list = Vec::new();
            if lib.originals.is_dir() {
                for item in fs::read_dir(&lib.originals)?.flatten() {
                    let Ok(name) = item.file_name().into_string() else {
                        continue;
                    };
                    if live_allowed(lib, &name)
                        && let Ok(len) = complete_prefix(&item.path())
                        && len > 0
                    {
                        list.push(File { name, len });
                    }
                }
            }
            list.sort_unstable_by(|a, b| b.name.cmp(&a.name));
            list.truncate(16);
            Ok(serde_json::to_vec(&list)?)
        }
        Request::LiveRead { name, offset, end } => {
            ensure!(live_allowed(lib, &name), "Invalid live recording ID");
            let path = lib.originals.join(name);
            ensure!(
                offset < end && end <= regular(&path)?,
                "Invalid live recording range"
            );
            let mut source = fs::File::open(path)?;
            source.seek(std::io::SeekFrom::Start(offset))?;
            let mut bytes = Vec::new();
            source
                .take((end - offset).min(PIECE as u64))
                .read_to_end(&mut bytes)?;
            Ok(bytes)
        }
        Request::Read { name, offset } => {
            ensure!(allowed(lib, &name), "Invalid recording ID");
            let path = lib.originals.join(name);
            ensure!(offset < regular(&path)?, "Invalid offset");
            let mut source = fs::File::open(path)?;
            source.seek(std::io::SeekFrom::Start(offset))?;
            let mut bytes = vec![];
            source.take(PIECE as u64).read_to_end(&mut bytes)?;
            Ok(bytes)
        }
    }
}

pub async fn pull(net: &Transport, peer: &str, lib: &Library) -> Result<usize> {
    let folder = cache_folder(lib, peer)?;
    let mut budget = MAX_CACHE;
    for file in fs::read_dir(&folder)?.flatten() {
        budget = budget.saturating_sub(file.metadata()?.len());
    }
    let mut cursor = None;
    let mut count = 0;
    for _ in 0..128 {
        let request = serde_json::to_vec(&Request::List(cursor.clone()))?;
        let page: Vec<File> = serde_json::from_slice(&net.request(peer, request).await?)?;
        ensure!(page.len() <= PAGE, "Oversized recording list");
        let done = page.len() < PAGE;
        for File { name, len } in page {
            ensure!(
                allowed(lib, &name)
                    && (1..=MAX_FILE).contains(&len)
                    && cursor.as_ref().is_none_or(|prev| &name < prev),
                "Invalid recording list"
            );
            cursor = Some(name.clone());
            let path = folder.join(&name);
            if path.try_exists()? {
                continue;
            }
            ensure!(budget >= len, "Recording cache full");
            let mut tmp = tempfile::NamedTempFile::new_in(&folder)?;
            let mut offset = 0;
            while offset < len {
                let request = serde_json::to_vec(&Request::Read {
                    name: name.clone(),
                    offset,
                })?;
                let data = net.request(peer, request).await?;
                ensure!(
                    data.len() as u64 == (len - offset).min(PIECE as u64),
                    "Interrupted recording transfer"
                );
                tmp.write_all(&data)?;
                offset += data.len() as u64;
            }
            tmp.as_file_mut().rewind()?;
            let validate = lib.validate;
            let tmp = tokio::task::spawn_blocking(move || -> Result<_> {
                validate(tmp.as_file_mut())?;
                tmp.as_file().sync_all()?;
                Ok(tmp)
            })
            .await??;
            tmp.persist_noclobber(path)?;
            budget -= len;
            count += 1;
            if count == 128 {
                retire_live(lib, &folder)?;
                return Ok(count);
            }
        }
        if done {
            break;
        }
    }
    retire_live(lib, &folder)?;
    Ok(count)
}

fn cache_folder(lib: &Library, peer: &str) -> Result<PathBuf> {
    let cache = lib.cache.join(crate::canonical_id(peer)?);
    let folder = cache.join("recordings");
    for path in [&lib.cache, &cache, &folder] {
        ensure!(!path.is_symlink(), "Linked cache folder");
        fs::create_dir_all(path)?;
    }
    Ok(folder)
}

/// Freeze the readable prefix at a complete row. A writer may still be in
/// the middle of its last row; never advertise it until the newline arrives.
fn complete_prefix(path: &Path) -> Result<u64> {
    let len = regular(path)?;
    let mut file = fs::File::open(path)?;
    let start = len.saturating_sub(2 << 20);
    file.seek(std::io::SeekFrom::Start(start))?;
    let mut tail = vec![];
    file.take(len - start).read_to_end(&mut tail)?;
    Ok(tail
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(0, |i| start + i as u64 + 1))
}

fn retire_live(lib: &Library, folder: &Path) -> Result<()> {
    let Some(live) = &lib.live else { return Ok(()) };
    for entry in fs::read_dir(folder)?.flatten() {
        let Ok(raw) = entry.file_name().into_string() else {
            continue;
        };
        if !live_allowed(lib, &raw) || regular(&entry.path()).is_err() {
            continue;
        }
        let Some(name) = (live.completed_name)(&raw) else {
            continue;
        };
        if !allowed(lib, &name) {
            continue;
        }
        let archive = folder.join(name);
        if regular(&archive).is_err() {
            continue;
        }
        // Existing caches might originate in an older client. Validate the
        // archive before retiring the live copy, rather than trusting its name.
        let mut file = fs::File::open(archive)?;
        (lib.validate)(&mut file)?;
        fs::remove_file(entry.path())?;
    }
    Ok(())
}

/// Resume remote live prefixes, then request history immediately if a cached
/// live ID disappears (the recorder may have just compressed the run).
/// No removal on loss of connectivity or an unsupported legacy live RPC.
pub async fn pull_live(net: &Transport, peer: &str, lib: &Library) -> Result<usize> {
    let Some(live) = &lib.live else { return Ok(0) };
    let folder = cache_folder(lib, peer)?;
    let entries: Vec<File> = crate::request_json(net, peer, &Request::LiveList).await?;
    ensure!(entries.len() <= 16, "Oversized live list");
    let mut seen = std::collections::BTreeSet::new();
    let mut budget = MAX_CACHE;
    for f in fs::read_dir(&folder)?.flatten() {
        budget = budget.saturating_sub(f.metadata()?.len());
    }
    let mut count = 0;
    for File { name, len } in entries {
        ensure!(
            live_allowed(lib, &name) && (1..=MAX_FILE).contains(&len) && seen.insert(name.clone()),
            "Invalid live recording list"
        );
        let archive = (live.completed_name)(&name).context("Missing archive identity")?;
        ensure!(allowed(lib, &archive), "Invalid archive identity");
        if folder.join(&archive).exists() {
            continue;
        }
        let path = folder.join(&name);
        ensure!(!path.is_symlink(), "Linked live recording");
        let old = regular(&path).unwrap_or(0);
        if old == len {
            continue;
        }
        // Verify a boundary chunk before resuming a previously saved prefix.
        // Unique IDs are append-only by the plugin contract; a truncation or
        // rewritten boundary restarts that stream from byte zero.
        let mut offset = 0;
        let mut tmp = tempfile::NamedTempFile::new_in(&folder)?;
        if old > 0 && old < len {
            let start = old.saturating_sub(PIECE as u64);
            let mut previous = fs::File::open(&path)?;
            previous.seek(std::io::SeekFrom::Start(start))?;
            let mut boundary = vec![];
            previous.read_to_end(&mut boundary)?;
            let check = net
                .request(
                    peer,
                    serde_json::to_vec(&Request::LiveRead {
                        name: name.clone(),
                        offset: start,
                        end: old,
                    })?,
                )
                .await?;
            if boundary == check {
                previous.rewind()?;
                std::io::copy(&mut previous, &mut tmp)?;
                offset = old;
            }
        }
        ensure!(budget.saturating_add(old) >= len, "Recording cache full");
        while offset < len {
            let chunk = net
                .request(
                    peer,
                    serde_json::to_vec(&Request::LiveRead {
                        name: name.clone(),
                        offset,
                        end: len,
                    })?,
                )
                .await?;
            ensure!(
                chunk.len() as u64 == (len - offset).min(PIECE as u64),
                "Interrupted live transfer"
            );
            tmp.write_all(&chunk)?;
            offset += chunk.len() as u64;
        }
        tmp.as_file_mut().rewind()?;
        let validate = live.validate;
        let tmp = tokio::task::spawn_blocking(move || -> Result<_> {
            validate(tmp.as_file_mut())?;
            tmp.as_file_mut().sync_all()?;
            Ok(tmp)
        })
        .await??;
        tmp.persist(path)?;
        budget = budget.saturating_add(old).saturating_sub(len);
        count += 1;
    }
    if fs::read_dir(&folder)?.flatten().any(|f| {
        f.file_name()
            .to_str()
            .is_some_and(|name| live_allowed(lib, name) && !seen.contains(name))
    }) {
        count += pull(net, peer, lib).await?;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loopback;
    use iroh::{SecretKey, address_lookup::memory::MemoryLookup};
    use std::collections::BTreeSet;

    fn verify(file: &mut fs::File) -> Result<()> {
        use std::io::BufRead;
        let mut reader = std::io::BufReader::new(file);
        let mut row = Vec::new();
        while reader.read_until(b'\n', &mut row)? > 0 {
            ensure!(row.ends_with(b"\n"), "incomplete row");
            let _: serde_json::Value = serde_json::from_slice(&row)?;
            row.clear();
        }
        Ok(())
    }
    #[tokio::test]
    async fn live_history_sync_resumes_reconnects_and_retires_completed_prefix() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let lib = Library {
            protocol: b"test-recordings",
            originals: dir.path().join("originals"),
            cache: dir.path().join("cache"),
            accept: |n| n.ends_with(".archive"),
            validate: verify,
            live: Some(Live {
                accept: |n| n.ends_with(".live"),
                completed_name: |n| n.strip_suffix(".live").map(|id| format!("{id}.archive")),
                validate: verify,
            }),
        };
        fs::create_dir_all(&lib.originals)?;
        let path = lib.originals.join("match.live");
        fs::write(&path, b"{\"i\":1}\n{\"i\":2")?;
        fs::write(lib.originals.join("secret.key"), b"secret")?;
        let routes = MemoryLookup::new();
        let key = SecretKey::generate();
        let (host, mut incoming) = loopback::open(SecretKey::generate(), routes.clone()).await?;
        let (client, _) = loopback::open(key.clone(), routes.clone()).await?;
        let host_id = host.local_id();
        let client_id = client.local_id();
        let source = lib.clone();
        let expected = client_id.clone();
        let server = tokio::spawn(async move {
            while let Some(req) = incoming.recv().await {
                if let Ok(data) = reply_authorized(
                    &source,
                    &req.peer,
                    &BTreeSet::from([expected.clone()]),
                    &req.bytes,
                ) {
                    let _ = req.reply.send(data);
                }
            }
        });
        assert_eq!(pull(&client, &host_id, &lib).await?, 0); // unchanged legacy history request
        assert_eq!(pull_live(&client, &host_id, &lib).await?, 1);
        let cache = lib.cache.join(&host_id).join("recordings");
        assert_eq!(fs::read(cache.join("match.live"))?, b"{\"i\":1}\n");
        assert_eq!(pull_live(&client, &host_id, &lib).await?, 0);
        client.close().await;
        let (client, _) = loopback::open(key, routes.clone()).await?;
        assert_eq!(client.local_id(), client_id);
        let mut data = fs::OpenOptions::new().append(true).open(&path)?;
        data.write_all(b"}\n{\"i\":3}\n")?;
        drop(data);
        assert_eq!(pull_live(&client, &host_id, &lib).await?, 1);
        let complete = fs::read(&path)?;
        assert_eq!(fs::read(cache.join("match.live"))?, complete);
        fs::rename(&path, lib.originals.join("match.archive"))?;
        assert_eq!(pull_live(&client, &host_id, &lib).await?, 1);
        assert!(!cache.join("match.live").exists());
        assert_eq!(fs::read(cache.join("match.archive"))?, complete);
        assert_eq!(fs::read_dir(&cache)?.count(), 1);
        let (stranger, _) = loopback::open(SecretKey::generate(), routes).await?;
        assert!(
            stranger
                .request(&host_id, serde_json::to_vec(&Request::LiveList)?)
                .await
                .is_err()
        );
        assert!(
            reply(
                &lib,
                br#"{"LiveRead":{"name":"../secret.key","offset":0,"end":1}}"#
            )
            .is_err()
        );
        server.abort();
        tokio::join!(host.close(), client.close(), stranger.close());
        Ok(())
    }
    #[tokio::test]
    async fn legacy_peer_still_serves_completed_history_without_live_rpc() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let lib = Library {
            protocol: b"legacy",
            originals: dir.path().join("orig"),
            cache: dir.path().join("cache"),
            accept: |n| n.ends_with(".archive"),
            validate: verify,
            live: Some(Live {
                accept: |n| n.ends_with(".live"),
                completed_name: |n| n.strip_suffix(".live").map(|id| format!("{id}.archive")),
                validate: verify,
            }),
        };
        fs::create_dir_all(&lib.originals)?;
        fs::write(lib.originals.join("old.archive"), b"{\"i\":1}\n")?;
        let routes = MemoryLookup::new();
        let (host, mut incoming) = loopback::open(SecretKey::generate(), routes.clone()).await?;
        let (client, _) = loopback::open(SecretKey::generate(), routes).await?;
        let origin = host.local_id();
        let mut legacy = lib.clone();
        legacy.live = None;
        let worker = tokio::spawn(async move {
            while let Some(req) = incoming.recv().await {
                if let Ok(response) = reply(&legacy, &req.bytes) {
                    let _ = req.reply.send(response);
                }
            }
        });
        let cache = cache_folder(&lib, &origin)?;
        fs::write(cache.join("another.live"), b"{\"i\":2}\n")?;
        assert!(pull_live(&client, &origin, &lib).await.is_err());
        assert_eq!(pull(&client, &origin, &lib).await?, 1);
        assert!(cache.join("another.live").is_file());
        assert!(cache.join("old.archive").is_file());
        worker.abort();
        tokio::join!(host.close(), client.close());
        Ok(())
    }
}
