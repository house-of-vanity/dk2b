//! Expiring short invite codes. The public Mainline DHT is only a rendezvous
//! directory; it cannot grant access to either the party or private archives.
use anyhow::{Context, Result, bail, ensure};
use iroh::{EndpointId, SecretKey, Signature};
use mainline::{Dht, MutableItem, SigningKey, async_dht::AsyncDht};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAGIC: &[u8; 4] = b"BDI1";
const TTL: u64 = 300;
const SKEW: u64 = 30;
const QUERY_TIMEOUT: Duration = Duration::from_secs(12);
const BODY_LEN: usize = 4 + 1 + 8 + 8 + 32;
const RECORD_LEN: usize = BODY_LEN + 64;
const ALPHABET: &[u8; 36] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

/// Separate discovery namespaces: a friend's code cannot authorize a private
/// archive connection, even if a code happens to collide across namespaces.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Scope {
    Friend,
    Device,
}
impl Scope {
    fn byte(self) -> u8 {
        match self {
            Self::Friend => 1,
            Self::Device => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub code: String,
    pub expires: u64,
}
impl Published {
    pub fn valid(&self) -> bool {
        now() < self.expires
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Accept either ABCD-EFGH or ABCDEFGH, case insensitive. Do not silently drop
/// arbitrary characters, since a mistyped invite should not target a stranger.
pub fn normalize(input: &str) -> Result<String> {
    let input = input.trim().as_bytes();
    let flat = match input.len() {
        8 => input.to_vec(),
        9 if input[4] == b'-' => [&input[..4], &input[5..]].concat(),
        _ => bail!("Enter the 8-character invite code"),
    };
    ensure!(
        flat.iter().all(u8::is_ascii_alphanumeric),
        "Enter Latin letters or digits"
    );
    let flat = String::from_utf8(flat)?.to_ascii_uppercase();
    Ok(format!("{}-{}", &flat[..4], &flat[4..]))
}

pub fn valid_input(input: &str) -> bool {
    normalize(input).is_ok() || super::canonical_id(input).is_ok()
}

fn code_for(scope: Scope, id: EndpointId, nonce: &[u8; 8]) -> String {
    let mut hash = blake3::Hasher::new_derive_key("Buddy invite fingerprint v1");
    hash.update(&[scope.byte()]);
    hash.update(id.as_bytes());
    hash.update(nonce);
    let raw = hash.finalize();
    let mut n = u64::from_le_bytes(raw.as_bytes()[..8].try_into().unwrap());
    let mut chars = [b'A'; 8];
    for char in &mut chars {
        *char = ALPHABET[(n % 36) as usize];
        n /= 36;
    }
    normalize(std::str::from_utf8(&chars).unwrap()).unwrap()
}

// The BEP44 key is derivable from the code. Its signature is NOT proof of
// endpoint ownership; the independently signed record below is required.
fn signer(scope: Scope, code: &str) -> SigningKey {
    let mut hash = blake3::Hasher::new_derive_key("Buddy invite Mainline lookup v1");
    hash.update(&[scope.byte()]);
    hash.update(code.as_bytes());
    SigningKey::from_bytes(hash.finalize().as_bytes())
}

fn encode(scope: Scope, identity: &SecretKey, nonce: [u8; 8], expires: u64) -> (String, Vec<u8>) {
    let id = identity.public();
    let mut body = Vec::with_capacity(RECORD_LEN);
    body.extend(MAGIC);
    body.push(scope.byte());
    body.extend(expires.to_le_bytes());
    body.extend(nonce);
    body.extend(id.as_bytes());
    body.extend(identity.sign(&body).to_bytes());
    (code_for(scope, id, &nonce), body)
}

fn decode(scope: Scope, code: &str, data: &[u8], time: u64) -> Result<EndpointId> {
    ensure!(
        data.len() == RECORD_LEN && &data[..4] == MAGIC && data[4] == scope.byte(),
        "Invalid invite record"
    );
    let expires = u64::from_le_bytes(data[5..13].try_into()?);
    ensure!(expires > time, "Invite code expired. Ask for a new code.");
    ensure!(
        expires <= time.saturating_add(TTL + SKEW),
        "Invalid invite expiry"
    );
    let nonce = data[13..21].try_into()?;
    let id = EndpointId::from_bytes(data[21..BODY_LEN].try_into()?)?;
    ensure!(
        code_for(scope, id, &nonce) == code,
        "Invite code does not match endpoint"
    );
    let signature = Signature::from_bytes(data[BODY_LEN..].try_into()?);
    id.verify(&data[..BODY_LEN], &signature)
        .context("Invalid invite identity signature")?;
    Ok(id)
}

async fn dht() -> Result<AsyncDht> {
    tokio::time::timeout(
        QUERY_TIMEOUT,
        tokio::task::spawn_blocking(|| Dht::builder().port(0).build()),
    )
    .await
    .context("Invite DHT startup timed out")??
    .map(Dht::as_async)
    .context("Could not start invite DHT")
}

/// Only call on explicit user request. No secret key is transmitted: the
/// record contains the public Iroh key, an expiry and a signature.
pub async fn publish(scope: Scope, identity: &SecretKey) -> Result<Published> {
    publish_using(&dht().await?, scope, identity).await
}

async fn publish_using(dht: &AsyncDht, scope: Scope, identity: &SecretKey) -> Result<Published> {
    let mut nonce = [0; 8];
    getrandom::fill(&mut nonce)
        .map_err(|e| anyhow::anyhow!("Invite randomness unavailable: {e}"))?;
    let expires = now() + TTL;
    let (code, body) = encode(scope, identity, nonce, expires);
    let key = signer(scope, &code);
    let public = key.verifying_key().to_bytes();
    let old = tokio::time::timeout(QUERY_TIMEOUT, dht.get_mutable_most_recent(&public, None))
        .await
        .context("Invite DHT lookup timed out")?;
    if let Some(old) = &old {
        if decode(scope, &code, old.value(), now()).is_ok() {
            bail!("Invite code collision. Generate another code.");
        }
    }
    let seq = old
        .as_ref()
        .map(MutableItem::seq)
        .unwrap_or(0)
        .checked_add(1)
        .context("Invite code sequence exhausted")?;
    let item = MutableItem::new(key, &body, seq, None);
    let put = tokio::time::timeout(
        QUERY_TIMEOUT,
        dht.put_mutable(item, old.as_ref().map(MutableItem::seq)),
    )
    .await
    .context("Invite DHT publication timed out")??;
    ensure!(
        put.stored_at > 0,
        "Invite DHT did not acknowledge publication"
    );
    Ok(Published { code, expires })
}

/// Full Iroh IDs remain a compatibility/offline-discovery fallback.
/// A resolved code is NOT permission to share data; callers must retain their
/// usual authenticated connection and explicit pairing confirmation.
pub async fn resolve(scope: Scope, input: &str) -> Result<String> {
    if let Ok(id) = super::canonical_id(input) {
        return Ok(id);
    }
    let code = normalize(input)?;
    resolve_using(&dht().await?, scope, &code)
        .await
        .map(|id| id.to_string())
}

async fn resolve_using(dht: &AsyncDht, scope: Scope, code: &str) -> Result<EndpointId> {
    let key = signer(scope, code).verifying_key().to_bytes();
    let item = tokio::time::timeout(QUERY_TIMEOUT, dht.get_mutable_most_recent(&key, None))
        .await
        .context("Invite DHT lookup timed out")?
        .context("Invite code not found or expired. Ask for a new code.")?;
    decode(scope, code, item.value(), now())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalizes_exact_eight_characters() {
        for text in [" ab7k-2m9q ", "AB7K2M9Q", "Ab7K-2M9q"] {
            assert_eq!(normalize(text).unwrap(), "AB7K-2M9Q");
        }
        for text in [
            "ABC-12345",
            "A BCD1234",
            "ABCD_1234",
            "абвг-1234",
            "ABC1234",
            "ABCD12345",
            "ABCD--1234",
        ] {
            assert!(normalize(text).is_err(), "accepted {text}");
        }
    }
    #[test]
    fn proves_identity_namespace_expiry_and_code_binding() {
        let identity = SecretKey::generate();
        let (code, mut record) = encode(Scope::Friend, &identity, [7; 8], 1000);
        assert_eq!(
            decode(Scope::Friend, &code, &record, 900).unwrap(),
            identity.public()
        );
        assert!(decode(Scope::Device, &code, &record, 900).is_err());
        assert!(decode(Scope::Friend, &code, &record, 1000).is_err());
        assert!(decode(Scope::Friend, &code, &record, 1).is_err());
        let other = if code == "AAAA-AAAA" {
            "BBBB-BBBB"
        } else {
            "AAAA-AAAA"
        };
        assert!(decode(Scope::Friend, other, &record, 900).is_err());
        record[BODY_LEN] ^= 1;
        assert!(decode(Scope::Friend, &code, &record, 900).is_err());
        assert!(decode(Scope::Friend, &code, &record[..60], 900).is_err());
    }
    #[tokio::test]
    async fn lookup_between_distinct_nodes_on_local_dht() -> Result<()> {
        let testnet = mainline::Testnet::builder(3).build()?;
        let publisher = Dht::builder()
            .bootstrap(&testnet.bootstrap)
            .bind_address(std::net::Ipv4Addr::LOCALHOST)
            .port(0)
            .build()?
            .as_async();
        let receiver = Dht::builder()
            .bootstrap(&testnet.bootstrap)
            .bind_address(std::net::Ipv4Addr::LOCALHOST)
            .port(0)
            .build()?
            .as_async();
        let identity = SecretKey::generate();
        let invite = publish_using(&publisher, Scope::Device, &identity).await?;
        assert!(invite.valid());
        assert_eq!(
            resolve_using(&receiver, Scope::Device, &invite.code).await?,
            identity.public()
        );
        assert!(
            resolve_using(&receiver, Scope::Friend, &invite.code)
                .await
                .is_err()
        );
        assert_eq!(
            resolve(Scope::Friend, &identity.public().to_string()).await?,
            identity.public().to_string()
        );
        Ok(())
    }
}
