use super::*;
use iroh::{EndpointAddr, address_lookup::memory::MemoryLookup};

pub(super) async fn bind(key: SecretKey) -> Result<Endpoint> {
    Ok(Endpoint::builder(presets::Minimal)
        .secret_key(key)
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")?
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await?)
}

/// Use real QUIC and replace only discovery: each fixture has an isolated
/// route directory. A restarted identity advertises its new ephemeral port.
pub(crate) async fn open(
    key: SecretKey,
    routes: MemoryLookup,
) -> Result<(Transport, mpsc::Receiver<IncomingRequest>)> {
    let endpoint = bind(key).await?;
    routes.set_endpoint_info(
        EndpointAddr::new(endpoint.id()).with_ip_addr(endpoint.bound_sockets()[0]),
    );
    endpoint.address_lookup()?.add(routes);
    Ok(Transport::serve(endpoint))
}
