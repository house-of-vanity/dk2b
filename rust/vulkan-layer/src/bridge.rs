//! Network I/O lives on a worker. Presentation reads only the most recent complete frame.
use dk2b_overlay_wire as wire;
use std::{
    net::{SocketAddr, TcpStream},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

#[derive(Default)]
struct State {
    frame: Option<(Arc<wire::Frame>, Instant)>,
    extent: [u32; 2],
    error: Option<String>,
}
fn state() -> &'static Mutex<State> {
    static S: OnceLock<Mutex<State>> = OnceLock::new();
    S.get_or_init(Default::default)
}
pub fn extent(extent: [u32; 2]) {
    if let Ok(mut s) = state().try_lock() {
        s.extent = extent;
    }
}
pub fn error(error: String) {
    if let Ok(mut s) = state().try_lock() {
        if s.error.is_none() {
            s.error = Some(error);
        }
    }
}
pub fn frame() -> Option<Arc<wire::Frame>> {
    let s = state().try_lock().ok()?;
    s.frame
        .as_ref()
        .filter(|(_, time)| time.elapsed() < Duration::from_secs(2))
        .map(|(f, _)| f.clone())
}
pub fn start() {
    let mut runtime = runtime().lock().unwrap_or_else(|e| e.into_inner());
    if runtime.is_some() {
        return;
    }
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopped = stop.clone();
    let worker = std::thread::spawn(move || {
        let mut input = crate::input::Input::default();
        while !stopped.load(std::sync::atomic::Ordering::Acquire) {
            if let Err(error) = connect(&mut input, &stopped) {
                if std::env::var_os("DK2B_VULKAN_TRACE").is_some() {
                    eprintln!("dk2b bridge: {error}");
                }
            }
            input.release();
            if let Ok(mut s) = state().lock() {
                s.frame = None;
            }
            for _ in 0..20 {
                if stopped.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    });
    *runtime = Some((stop, worker));
}
type Runtime = (
    Arc<std::sync::atomic::AtomicBool>,
    std::thread::JoinHandle<()>,
);
fn runtime() -> &'static Mutex<Option<Runtime>> {
    static R: OnceLock<Mutex<Option<Runtime>>> = OnceLock::new();
    R.get_or_init(Default::default)
}
pub fn stop() {
    let runtime = runtime().lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((stop, worker)) = runtime {
        stop.store(true, std::sync::atomic::Ordering::Release);
        let _ = worker.join();
    }
}
fn connect(
    input: &mut crate::input::Input,
    stopped: &std::sync::atomic::AtomicBool,
) -> std::io::Result<()> {
    let path = wire::endpoint_path().ok_or_else(|| std::io::Error::other("No bridge directory"))?;
    let endpoint: wire::Endpoint = serde_json::from_slice(&std::fs::read(path)?)?;
    if endpoint.version != wire::VERSION {
        return Err(std::io::Error::other("Overlay version mismatch"));
    }
    let mut socket = TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], endpoint.port)),
        Duration::from_millis(300),
    )?;
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(Duration::from_secs(2)))?;
    socket.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut textures = Arc::default();
    let mut interactive = false;
    while !stopped.load(std::sync::atomic::Ordering::Acquire) {
        let (extent, error) = {
            let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
            (s.extent, s.error.take())
        };
        let events = input.poll(interactive);
        wire::write(
            &mut socket,
            &wire::Input {
                token: endpoint.token.clone(),
                version: wire::VERSION,
                extent,
                events,
                error,
            },
        )?;
        let mut next: wire::Frame = wire::read(&mut socket)?;
        if !next.pixels_per_point.is_finite() || next.pixels_per_point <= 0. {
            return Err(std::io::Error::other("Invalid overlay scale"));
        }
        if !next.textures.is_empty() {
            textures = next.textures.clone();
        }
        next.textures = textures.clone();
        interactive = next.visible && next.interactive;
        let mut s = state().lock().unwrap_or_else(|e| e.into_inner());
        s.frame = Some((Arc::new(next), Instant::now()));
        drop(s);
        std::thread::sleep(Duration::from_millis(16));
    }
    Ok(())
}
