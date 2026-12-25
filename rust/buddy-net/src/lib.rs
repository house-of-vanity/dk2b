//! A request occupies one bidirectional QUIC stream. Both peers can open
//! streams on the same authenticated connection; the party owns RPC semantics.
use anyhow::{Context, Result, ensure};
use iroh::{
    Endpoint, EndpointId, SecretKey,
    endpoint::{Connection, RecvStream, SendStream, presets},
};
use iroh_mdns_address_lookup::MdnsAddressLookup;
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::Path,
    sync::{Arc, Weak},
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio::{
    sync::{Mutex, OwnedSemaphorePermit, Semaphore, mpsc, oneshot, watch},
    time::timeout,
};
use tokio_util::sync::{CancellationToken, DropGuard};

pub mod device_identity;
pub mod invites;
pub mod recordings;

/// Outbound-only, ephemeral endpoint for a user-requested health check.
pub async fn probe_endpoint() -> Result<Endpoint> {
    let endpoint = Endpoint::builder(presets::N0).bind().await?;
    if let Ok(mdns) = MdnsAddressLookup::builder()
        .service_name("dk2b-party")
        .build(endpoint.id())
    {
        endpoint.address_lookup()?.add(mdns);
    }
    Ok(endpoint)
}

/// Outbound-only report identity; it carries no party or recording ALPN.
pub async fn report_endpoint(dir: &Path) -> Result<Endpoint> {
    fs::create_dir_all(dir)?;
    let endpoint = Endpoint::builder(presets::N0).secret_key(identity(dir)?).bind().await?;
    if let Ok(mdns) = MdnsAddressLookup::builder().service_name("dk2b-party").build(endpoint.id()) {
        endpoint.address_lookup()?.add(mdns);
    }
    Ok(endpoint)
}

/// Typed JSON RPC for game adapters; authorization remains with each protocol.
pub async fn request_json<Q: serde::Serialize, R: serde::de::DeserializeOwned>(
    net: &Transport,
    peer: &str,
    request: &Q,
) -> Result<R> {
    Ok(serde_json::from_slice(
        &net.request(peer, serde_json::to_vec(request)?).await?,
    )?)
}

const ALPN: &[u8] = b"dk2b/party/1";
const MAX_BYTES: usize = 32 * 1024;
const MAX_CONNECTIONS: usize = 32;
const DIAL_TIMEOUT: Duration = Duration::from_secs(25);
const RPC_TIMEOUT: Duration = Duration::from_secs(15);
const KEY_FILE: &str = "party-identity.key";

pub fn canonical_id(input: &str) -> Result<String> {
    Ok(input
        .trim()
        .parse::<EndpointId>()
        .context("Invalid iroh Endpoint ID")?
        .to_string())
}

fn write_identity(dir: &Path, replace: bool) -> Result<SecretKey> {
    let key = SecretKey::generate();
    // NamedTempFile creates a private file and persists it atomically on
    // Unix and Windows. A crash while rotating leaves a complete key.
    let mut staged = NamedTempFile::new_in(dir)?;
    staged.write_all(&key.to_bytes())?;
    staged.as_file().sync_all()?;
    let path = dir.join(KEY_FILE);
    if replace {
        staged.persist(path)?;
    } else if let Err(err) = staged.persist_noclobber(&path) {
        if err.error.kind() == std::io::ErrorKind::AlreadyExists {
            return read_identity(&path);
        }
        return Err(err.error.into());
    }
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    Ok(key)
}

fn read_identity(path: &Path) -> Result<SecretKey> {
    let raw = fs::read(path)?;
    let bytes = raw
        .as_slice()
        .try_into()
        .context("Invalid saved party identity key length")?;
    Ok(SecretKey::from_bytes(bytes))
}

fn identity(dir: &Path) -> Result<SecretKey> {
    match read_identity(&dir.join(KEY_FILE)) {
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|err| err.kind() == std::io::ErrorKind::NotFound) =>
        {
            write_identity(dir, false)
        }
        other => other,
    }
}

pub fn rotate_identity(dir: &Path) -> Result<()> {
    write_identity(dir, true).map(|_| ())
}

pub struct IncomingRequest {
    pub peer: String,
    pub bytes: Vec<u8>,
    pub reply: oneshot::Sender<Vec<u8>>,
}

#[derive(Clone)]
pub struct Transport {
    alpn: &'static [u8],
    endpoint: Endpoint,
    sessions: Arc<Sessions>,
    _lifetime: Arc<DropGuard>,
}

struct Sessions {
    cache: Mutex<HashMap<EndpointId, Connection>>,
    connected: watch::Sender<HashMap<String, usize>>,
    dialing: Mutex<HashMap<EndpointId, Weak<Mutex<()>>>>,
    incoming: mpsc::Sender<IncomingRequest>,
    cancel: CancellationToken,
}

impl Transport {
    pub async fn open(dir: &Path) -> Result<(Self, mpsc::Receiver<IncomingRequest>)> {
        Self::open_protocol(dir, ALPN, "dk2b-party").await
    }

    pub async fn open_protocol(
        dir: &Path,
        alpn: &'static [u8],
        service: &'static str,
    ) -> Result<(Self, mpsc::Receiver<IncomingRequest>)> {
        let endpoint = Endpoint::builder(presets::N0)
            .secret_key(identity(dir)?)
            .alpns(vec![alpn.to_vec()])
            .bind()
            .await
            .context("Could not open party endpoint")?;
        // DNS lookup and public relays remain available when multicast is
        // disabled by the host/network. No startup wait for a public relay.
        match MdnsAddressLookup::builder()
            .service_name(service)
            .build(endpoint.id())
        {
            Ok(mdns) => endpoint.address_lookup()?.add(mdns),
            Err(e) => eprintln!("Party LAN discovery unavailable: {e}"),
        }
        Ok(Self::serve_protocol(endpoint, alpn))
    }

    #[cfg(any(test, feature = "test-support"))]
    fn serve(endpoint: Endpoint) -> (Self, mpsc::Receiver<IncomingRequest>) {
        Self::serve_protocol(endpoint, ALPN)
    }

    fn serve_protocol(
        endpoint: Endpoint,
        alpn: &'static [u8],
    ) -> (Self, mpsc::Receiver<IncomingRequest>) {
        let (send, recv) = mpsc::channel(32);
        let cancel = CancellationToken::new();
        let sessions = Arc::new(Sessions {
            cache: Mutex::new(HashMap::new()),
            connected: watch::channel(HashMap::new()).0,
            dialing: Mutex::new(HashMap::new()),
            incoming: send,
            cancel: cancel.clone(),
        });
        tokio::spawn(accept_connections(endpoint.clone(), sessions.clone()));
        (
            Self {
                alpn,
                endpoint,
                sessions,
                _lifetime: Arc::new(cancel.drop_guard()),
            },
            recv,
        )
    }

    pub fn local_id(&self) -> String {
        self.endpoint.id().to_string()
    }

    pub fn endpoint(&self) -> Endpoint {
        self.endpoint.clone()
    }

    pub fn connections(&self) -> watch::Receiver<HashMap<String, usize>> {
        self.sessions.connected.subscribe()
    }

    pub async fn request(&self, peer: &str, bytes: Vec<u8>) -> Result<Vec<u8>> {
        ensure!(bytes.len() <= MAX_BYTES, "Party message too large");
        let peer: EndpointId = peer.parse().context("Invalid iroh Endpoint ID")?;
        ensure!(
            peer != self.endpoint.id(),
            "Cannot connect to your own endpoint"
        );
        ensure!(
            !self.sessions.cancel.is_cancelled(),
            "Party endpoint has closed"
        );
        let connection = timeout(DIAL_TIMEOUT, self.connection(peer))
            .await
            .context("Party connection timed out")??;
        let result = timeout(RPC_TIMEOUT, async {
            let (mut send, mut recv) = connection.open_bi().await?;
            send.write_all(&bytes).await?;
            send.finish()?;
            Ok::<_, anyhow::Error>(recv.read_to_end(MAX_BYTES).await?)
        })
        .await
        .context("Party request timed out")
        .and_then(|r| r);
        if result.is_err() {
            connection.close(1u8.into(), b"reconnect");
            self.sessions.remove(&connection).await;
        }
        result
    }

    async fn connection(&self, peer: EndpointId) -> Result<Connection> {
        if let Some(conn) = self.sessions.cached(peer).await {
            return Ok(conn);
        }
        // Sync, a manual probe and an avatar fetch can start together while a
        // peer is reconnecting. Share its dial without serializing other peers.
        let dial = {
            let mut dialing = self.sessions.dialing.lock().await;
            dialing.retain(|_, lock| lock.strong_count() > 0);
            if let Some(lock) = dialing.get(&peer).and_then(Weak::upgrade) {
                lock
            } else {
                let lock = Arc::new(Mutex::new(()));
                dialing.insert(peer, Arc::downgrade(&lock));
                lock
            }
        };
        let _guard = dial.lock().await;
        if let Some(conn) = self.sessions.cached(peer).await {
            return Ok(conn);
        }
        let conn = self.endpoint.connect(peer, self.alpn).await?;
        self.sessions.register(conn.clone(), None).await;
        Ok(conn)
    }

    pub async fn close(&self) {
        self.sessions.cancel.cancel();
        self.endpoint.close().await;
    }
}

async fn accept_connections(endpoint: Endpoint, sessions: Arc<Sessions>) {
    let capacity = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let incoming = tokio::select! {
            _ = sessions.cancel.cancelled() => break,
            incoming = endpoint.accept() => match incoming {Some(incoming) => incoming, None => break},
        };
        let Ok(permit) = capacity.clone().try_acquire_owned() else {
            incoming.refuse();
            continue;
        };
        let sessions = sessions.clone();
        tokio::spawn(async move {
            if let Ok(Ok(conn)) = timeout(DIAL_TIMEOUT, async { incoming.await }).await {
                sessions.register(conn, Some(permit)).await;
            }
        });
    }
}

impl Sessions {
    async fn cached(&self, peer: EndpointId) -> Option<Connection> {
        self.cache
            .lock()
            .await
            .get(&peer)
            .filter(|conn| conn.close_reason().is_none())
            .cloned()
    }

    async fn register(self: &Arc<Self>, conn: Connection, permit: Option<OwnedSemaphorePermit>) {
        {
            let mut cache = self.cache.lock().await;
            cache.insert(conn.remote_id(), conn.clone());
            self.connected.send_modify(|live| {
                live.insert(conn.remote_id().to_string(), conn.stable_id());
            });
        }
        let sessions = self.clone();
        tokio::spawn(async move {
            let mut awaiting_first_request = permit.is_some();
            let _permit = permit;
            let peer = conn.remote_id().to_string();
            loop {
                let idle = if awaiting_first_request {
                    RPC_TIMEOUT
                } else {
                    Duration::from_secs(60)
                };
                let streams = tokio::select! {
                    _ = sessions.cancel.cancelled() => break,
                    _ = tokio::time::sleep(idle) => {
                        // Simultaneous dials can cross. Keep a second link only
                        // while the other endpoint is still using it.
                        if awaiting_first_request || sessions.cached(conn.remote_id()).await
                            .is_none_or(|active| active.stable_id() != conn.stable_id()) { break; }
                        continue;
                    },
                    streams = conn.accept_bi() => match streams { Ok(s) => s, Err(_) => break },
                };
                awaiting_first_request = false;
                // A stalled peer can occupy at most one request handler per
                // connection. The actor always receives the TLS-authenticated ID.
                if !matches!(
                    timeout(RPC_TIMEOUT, sessions.respond(&peer, streams)).await,
                    Ok(Ok(()))
                ) {
                    break;
                }
            }
            conn.close(0u8.into(), b"closed");
            sessions.remove(&conn).await;
        });
    }

    async fn respond(
        &self,
        peer: &str,
        (mut send, mut recv): (SendStream, RecvStream),
    ) -> Result<()> {
        let bytes = recv.read_to_end(MAX_BYTES).await?;
        let (reply, answered) = oneshot::channel();
        self.incoming
            .try_send(IncomingRequest {
                peer: peer.to_owned(),
                bytes,
                reply,
            })
            .map_err(|_| anyhow::anyhow!("Party request queue is busy"))?;
        let bytes = answered.await?;
        ensure!(bytes.len() <= MAX_BYTES, "Party response too large");
        send.write_all(&bytes).await?;
        send.finish()?;
        Ok(())
    }

    async fn remove(&self, conn: &Connection) {
        let mut cache = self.cache.lock().await;
        if cache
            .get(&conn.remote_id())
            .is_some_and(|c| c.stable_id() == conn.stable_id())
        {
            cache.remove(&conn.remote_id());
            self.connected.send_modify(|live| {
                live.remove(&conn.remote_id().to_string());
            });
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod loopback;
#[cfg(test)]
#[path = "tests.rs"]
mod party_transport_tests;
