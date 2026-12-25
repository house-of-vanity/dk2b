//! Shared, game-agnostic, lossless versioned snapshot block codec.
use anyhow::{Context, Result, ensure};
use std::io::Write;
pub const VERSION: i64 = 1;
pub const MAX_PACKETS: usize = 64;
pub const TARGET_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_RAW_BYTES: usize = 16 * 1024 * 1024;
const MAGIC: &[u8; 4] = b"BRB1";
pub fn encode<'a>(packets: impl IntoIterator<Item = &'a str>) -> Result<Vec<u8>> {
    let packets: Vec<_> = packets.into_iter().collect();
    ensure!(
        !packets.is_empty() && packets.len() <= MAX_PACKETS,
        "Invalid block packet count"
    );
    let size = packets.iter().map(|p| p.len() + 4).sum::<usize>() + 6;
    ensure!(size <= MAX_RAW_BYTES, "Snapshot block exceeds size limit");
    let mut raw = Vec::with_capacity(size);
    raw.extend_from_slice(MAGIC);
    raw.extend_from_slice(&(packets.len() as u16).to_le_bytes());
    for packet in packets {
        raw.extend_from_slice(&(packet.len() as u32).to_le_bytes());
        raw.extend_from_slice(packet.as_bytes());
    }
    let mut encoder = zstd::stream::Encoder::new(Vec::new(), 3)?;
    encoder.include_checksum(true)?;
    encoder.write_all(&raw)?;
    Ok(encoder.finish()?)
}
pub fn decode(bytes: &[u8]) -> Result<Vec<String>> {
    let raw = zstd::bulk::decompress(bytes, MAX_RAW_BYTES).context("Corrupt snapshot block")?;
    ensure!(
        raw.len() >= 6 && &raw[..4] == MAGIC,
        "Unsupported snapshot block format"
    );
    let count = u16::from_le_bytes(raw[4..6].try_into()?) as usize;
    ensure!(
        (1..=MAX_PACKETS).contains(&count),
        "Invalid snapshot block count"
    );
    let mut pos = 6;
    let mut packets = Vec::with_capacity(count);
    for _ in 0..count {
        ensure!(pos + 4 <= raw.len(), "Truncated snapshot length");
        let len = u32::from_le_bytes(raw[pos..pos + 4].try_into()?) as usize;
        pos += 4;
        let end = pos.checked_add(len).context("Invalid snapshot length")?;
        ensure!(end <= raw.len(), "Truncated snapshot");
        packets.push(std::str::from_utf8(&raw[pos..end])?.to_owned());
        pos = end;
    }
    ensure!(pos == raw.len(), "Trailing snapshot block bytes");
    Ok(packets)
}
#[cfg(test)]
mod tests {
    #[test]
    fn lossless_and_bounded() {
        let packets = [
            r#"{ "x": 1 }"#,
            r#"{"x":1}"#,
            r#"{"string":"☃"}"#,
            r#"{"x":1}"#,
        ];
        let bytes = super::encode(packets).unwrap();
        assert_eq!(super::decode(&bytes).unwrap(), packets);
        let mut corrupt = bytes.clone();
        let last = corrupt.len() - 1;
        corrupt[last] ^= 1;
        assert!(super::decode(&corrupt).is_err());
        assert!(super::encode(std::iter::repeat_n("{}", 65)).is_err());
    }
}
