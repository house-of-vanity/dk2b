//! A read-only replica of immutable, completed recordings. Only local originals
//! are eligible for export. Cache entries are never re-exported or overwritten.
use super::Library;
use anyhow::{Result, ensure};
use buddy_net::Transport;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Seek, Write},
    path::Path,
};

const PIECE: usize = 32 * 1024;
const MAX_FILE: u64 = 64 << 20;
const MAX_CACHE: u64 = 8 << 30;
const PAGE: usize = 96;

#[derive(Serialize, Deserialize)]
enum Request {
    List(Option<String>),
    Read { name: String, offset: u64 },
}

#[derive(Serialize, Deserialize)]
struct File {
    name: String,
    len: u64,
}

fn allowed(lib: &Library, name: &str) -> bool {
    name.len() <= 128
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        && !name.starts_with('.')
        && (lib.accept)(name)
}

fn regular(path: &Path) -> Result<u64> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && (1..=MAX_FILE).contains(&meta.len()),
        "Invalid file"
    );
    Ok(meta.len())
}

pub(super) fn reply(lib: &Library, bytes: &[u8]) -> Result<Vec<u8>> {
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

pub(super) async fn pull(net: &Transport, peer: &str, lib: &Library) -> Result<usize> {
    let cache = lib.cache.join(buddy_net::canonical_id(peer)?);
    let folder = cache.join("recordings");
    for path in [&lib.cache, &cache, &folder] {
        ensure!(!path.is_symlink(), "Linked cache folder");
        fs::create_dir_all(path)?;
    }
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
                return Ok(count);
            }
        }
        if done {
            break;
        }
    }
    Ok(count)
}
