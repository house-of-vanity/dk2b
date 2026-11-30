//! Desktop side of the Vulkan paint bridge and per-user loader registration.
use anyhow::{Context, Result, bail};
use dk2b_overlay_wire as wire;
use eframe::egui;
use std::{
    collections::HashMap,
    net::TcpListener,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Window,
    Vulkan,
}
impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Window => "Transparent window",
            Self::Vulkan => "Vulkan integration",
        }
    }
    pub fn supported() -> bool {
        cfg!(any(windows, target_os = "linux"))
    }
}
pub fn is_context(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new("vulkan_backend")))
        .unwrap_or(false)
}

#[derive(Default)]
pub struct Incoming {
    pub extent: [u32; 2],
    pub events: Vec<egui::Event>,
    pub last_seen: Option<Instant>,
    pub error: Option<String>,
}
pub struct Bridge {
    incoming: Arc<Mutex<Incoming>>,
    frame: Arc<Mutex<Arc<wire::Frame>>>,
    stop: Arc<AtomicBool>,
    textures: HashMap<egui::TextureId, (egui::ColorImage, egui::TextureOptions)>,
    texture_version: u64,
    sequence: u64,
    cached_textures: Arc<Vec<wire::Texture>>,
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
impl Bridge {
    pub fn start(ctx: egui::Context) -> Result<Self> {
        let path = wire::endpoint_path().context("Cannot find Vulkan bridge directory")?;
        Self::start_at(ctx, path)
    }
    fn start_at(ctx: egui::Context, path: std::path::PathBuf) -> Result<Self> {
        std::fs::create_dir_all(path.parent().unwrap())?;
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let endpoint = wire::Endpoint {
            port: listener.local_addr()?.port(),
            token: uuid::Uuid::new_v4().to_string(),
            version: wire::VERSION,
        };
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        use std::io::Write;
        options
            .open(&path)?
            .write_all(&serde_json::to_vec(&endpoint)?)?;
        let incoming = Arc::new(Mutex::new(Incoming::default()));
        let frame = Arc::new(Mutex::new(Arc::new(wire::Frame {
            pixels_per_point: 1.,
            ..Default::default()
        })));
        let stop = Arc::new(AtomicBool::new(false));
        let (input_worker, frame_worker, stopped) = (incoming.clone(), frame.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                let (mut socket, _) = match listener.accept() {
                    Ok(s) => s,
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(25));
                        continue;
                    }
                };
                // Winsock inherits the listener's nonblocking mode on accept.
                // The worker reads length-prefixed messages with read_exact,
                // including the idle time between two game frames.
                if socket.set_nonblocking(false).is_err() {
                    continue;
                }
                let _ = socket.set_read_timeout(Some(Duration::from_secs(5)));
                let _ = socket.set_write_timeout(Some(Duration::from_millis(700)));
                let _ = socket.set_nodelay(true);
                let mut texture_version = u64::MAX;
                let trace = std::env::var_os("DK2B_VULKAN_TRACE").is_some();
                let mut last_status = None;
                while !stopped.load(Ordering::Acquire) {
                    let request: wire::Input = match wire::read(&mut socket) {
                        Ok(r) => r,
                        Err(error) => {
                            if trace { eprintln!("Vulkan bridge input: {error}"); }
                            break;
                        }
                    };
                    if request.token != endpoint.token
                        || request.version != wire::VERSION
                        || request.events.len() > 512
                    {
                        break;
                    }
                    {
                        if let Some(error) = &request.error { eprintln!("Vulkan layer: {error}"); }
                        let mut input = input_worker.lock().unwrap_or_else(|e| e.into_inner());
                        input.extent = request.extent;
                        if input.events.len() + request.events.len() <= 1024 {
                            input.events.extend(request.events);
                        }
                        input.last_seen = Some(Instant::now());
                        if request.error.is_some() {
                            input.error = request.error;
                        }
                    }
                    ctx.request_repaint();
                    #[cfg(windows)]
                    crate::native_overlay::root_wake::wake();
                    let frame = frame_worker
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    if trace {
                        let status = (request.extent, frame.visible, frame.interactive, frame.meshes.is_empty(), frame.texture_version);
                        if last_status != Some(status) {
                            eprintln!("Vulkan HUD: extent={:?} visible={} mouse={} meshes={} textures={} atlas_bytes={} origin={:?} size={:?}",
                                request.extent, frame.visible, frame.interactive, frame.meshes.len(), frame.textures.len(),
                                frame.textures.iter().map(|t| t.rgba.len()).sum::<usize>(), frame.origin, frame.size);
                            last_status = Some(status);
                        }
                    }
                    let result = if frame.texture_version == texture_version {
                        let mut next = (*frame).clone();
                        next.textures = Arc::default();
                        wire::write(&mut socket, &next)
                    } else {
                        wire::write(&mut socket, frame.as_ref())
                    };
                    if let Err(error) = result {
                        if trace { eprintln!("Vulkan bridge output: {error}"); }
                        break;
                    }
                    texture_version = frame.texture_version;
                }
            }
            // Do not remove an endpoint published by a newer desktop session.
            if std::fs::read(&path)
                .ok()
                .and_then(|b| serde_json::from_slice::<wire::Endpoint>(&b).ok())
                .is_some_and(|e| e.token == endpoint.token)
            {
                let _ = std::fs::remove_file(path);
            }
        });
        Ok(Self {
            incoming,
            frame,
            stop,
            textures: HashMap::new(),
            texture_version: 0,
            sequence: 0,
            cached_textures: Arc::default(),
        })
    }
    pub fn take_input(&mut self) -> Incoming {
        let mut i = self.incoming.lock().unwrap_or_else(|e| e.into_inner());
        Incoming {
            extent: i.extent,
            events: std::mem::take(&mut i.events),
            last_seen: i.last_seen,
            error: i.error.take(),
        }
    }
    pub fn connected(&self) -> bool {
        self.incoming.lock().is_ok_and(|i| {
            i.last_seen
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        })
    }
    pub fn extent(&self) -> Option<[u32; 2]> {
        self.incoming.lock().ok().map(|input| input.extent)
    }
    pub fn hide(&self) {
        if let Ok(mut frame) = self.frame.lock() {
            if frame.visible {
                let mut next = (**frame).clone();
                next.visible = false;
                next.interactive = false;
                *frame = Arc::new(next);
            }
        }
    }
    pub fn publish(
        &mut self,
        ctx: &egui::Context,
        output: egui::FullOutput,
        origin: [f32; 2],
        size: [f32; 2],
        opacity: f32,
        interactive: bool,
    ) {
        let changed = !output.textures_delta.is_empty();
        for (id, delta) in output.textures_delta.set {
            let egui::ImageData::Color(image) = delta.image;
            if let Some([x, y]) = delta.pos {
                if let Some((current, options)) = self.textures.get_mut(&id) {
                    if x + image.width() <= current.width()
                        && y + image.height() <= current.height()
                    {
                        for row in 0..image.height() {
                            let start = (y + row) * current.width() + x;
                            current.pixels[start..start + image.width()].copy_from_slice(
                                &image.pixels[row * image.width()..(row + 1) * image.width()],
                            );
                        }
                    }
                    *options = delta.options;
                }
            } else {
                self.textures.insert(id, ((*image).clone(), delta.options));
            }
        }
        // Frees are retained until the next frame, since this output can still reference them.
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        let meshes = primitives
            .into_iter()
            .filter_map(|p| match p.primitive {
                egui::epaint::Primitive::Mesh(m) => Some((p.clip_rect, m)),
                _ => None,
            })
            .collect();
        if changed {
            self.texture_version += 1;
            self.cached_textures = Arc::new(
                self.textures
                    .iter()
                    .map(|(&id, (image, options))| wire::Texture {
                        id,
                        size: image.size,
                        rgba: image.pixels.iter().flat_map(|p| p.to_array()).collect(),
                        options: *options,
                    })
                    .collect(),
            );
        }
        let textures = self.cached_textures.clone();
        let mut popup_rects = Vec::new();
        if interactive {
            let layers = ctx.memory(|m| m.areas().visible_layer_ids());
            for layer in layers {
                if matches!(layer.order, egui::Order::Middle | egui::Order::Foreground)
                    && layer.id != egui::Id::new("overlay_canvas")
                    && let Some(area) = egui::containers::AreaState::load(ctx, layer.id)
                    && area.interactable
                {
                    let rect = area.rect();
                    let scale = output.pixels_per_point;
                    let offset = egui::vec2(origin[0], origin[1]);
                    popup_rects.push(egui::Rect::from_min_max(rect.min * scale + offset, rect.max * scale + offset));
                }
            }
        }
        self.sequence += 1;
        let frame = wire::Frame {
            sequence: self.sequence,
            visible: true,
            interactive,
            popup_rects,
            wants_keyboard: interactive && ctx.wants_keyboard_input(),
            pixels_per_point: output.pixels_per_point,
            origin,
            size,
            opacity,
            meshes,
            texture_version: self.texture_version,
            textures,
        };
        *self.frame.lock().unwrap_or_else(|e| e.into_inner()) = Arc::new(frame);
        for id in output.textures_delta.free {
            self.textures.remove(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, net::TcpStream, thread};

    #[test]
    fn same_connection_accepts_frame_gaps_and_fragmented_requests() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("endpoint.json");
        let bridge = Bridge::start_at(egui::Context::default(), path.clone())?;
        let endpoint: wire::Endpoint = serde_json::from_slice(&std::fs::read(path)?)?;
        let mut socket = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, endpoint.port))?;
        socket.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut packet = vec![];
        wire::write(&mut packet, &wire::Input {
            token: endpoint.token, version: wire::VERSION, extent: [2560, 1440], ..Default::default()
        })?;
        for _ in 0..3 {
            socket.write_all(&packet[..2])?;
            thread::sleep(Duration::from_millis(40));
            socket.write_all(&packet[2..])?;
            let _: wire::Frame = wire::read(&mut socket)?;
            thread::sleep(Duration::from_millis(35));
        }
        assert!(bridge.connected());
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn publish_file(target: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    if std::fs::read(target).ok().as_deref() != Some(bytes) {
        let mut file = tempfile::NamedTempFile::new_in(target.parent().context("No layer directory")?)?;
        file.write_all(bytes)?;
        file.persist(target)?;
    }
    Ok(())
}

pub fn register(enabled: bool) -> Result<()> {
    if !Mode::supported() {
        return if enabled {
            Err(anyhow::anyhow!(
                "Vulkan integration is unavailable on macOS"
            ))
        } else {
            Ok(())
        };
    }
    let directory = wire::endpoint_path()
        .context("No user data directory")?
        .parent()
        .unwrap()
        .join("vulkan");
    std::fs::create_dir_all(&directory)?;
    let manifest = directory.join("dk2b-overlay.json");
    #[cfg(windows)]
    let library_name = "dk2b_vulkan_layer.dll";
    #[cfg(not(windows))]
    let library_name = "libdk2b_vulkan_layer.so";
    if enabled {
        let executable = std::env::current_exe()?;
        let adjacent = executable.parent().unwrap().join(library_name);
        #[cfg(target_os = "linux")]
        let adjacent = if adjacent.is_file() {
            adjacent
        } else {
            std::path::PathBuf::from("/usr/lib/dk2b").join(library_name)
        };
        if !adjacent.is_file() {
            bail!(
                "Vulkan layer library missing: {}. Install the full dk2b package.",
                adjacent.display()
            );
        }
        // Native Steam can mount a different /usr inside its game runtime.
        // Publish the layer beside our user-owned endpoint. Atomic replacement
        // also lets a running Dota finish using the previous shared object.
        #[cfg(target_os = "linux")]
        let adjacent = {
            let target = directory.join(library_name);
            publish_file(&target, &std::fs::read(adjacent)?)?;
            target
        };
        let json = serde_json::json!({ "file_format_version": "1.2.0", "layer": {
            "name": wire::LAYER_NAME, "type": "GLOBAL", "library_path": adjacent.canonicalize()?.to_string_lossy(),
            "api_version": "1.3.0", "implementation_version": "1", "description": "dk2b Dota 2 HUD",
            "disable_environment": { "DK2B_DISABLE_VULKAN": "1" }
        }});
        #[cfg(not(target_os = "linux"))]
        std::fs::write(&manifest, serde_json::to_vec_pretty(&json)?)?;
        #[cfg(target_os = "linux")]
        publish_file(&manifest, &serde_json::to_vec_pretty(&json)?)?;
    }
    #[cfg(windows)]
    {
        // Register only this user's manifest, without an elevated installer.
        let mut command = std::process::Command::new("reg.exe");
        if enabled {
            command
                .args(["add", r"HKCU\SOFTWARE\Khronos\Vulkan\ImplicitLayers", "/v"])
                .arg(&manifest)
                .args(["/t", "REG_DWORD", "/d", "0", "/f"]);
        } else {
            command
                .args([
                    "delete",
                    r"HKCU\SOFTWARE\Khronos\Vulkan\ImplicitLayers",
                    "/v",
                ])
                .arg(&manifest)
                .arg("/f");
        }
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
        let result = command.output().context("Register Vulkan layer")?;
        if enabled && !result.status.success() {
            bail!(
                "Vulkan layer registration failed: {}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
    }
    #[cfg(target_os = "linux")]
    {
        let base = directories::BaseDirs::new().context("No user data directory")?;
        let target = base
            .data_dir()
            .join("vulkan/implicit_layer.d/dk2b-overlay.json");
        if enabled {
            std::fs::create_dir_all(target.parent().unwrap())?;
            publish_file(&target, &std::fs::read(&manifest)?)?;
        } else if target.exists() {
            std::fs::remove_file(target)?;
        }
    }
    Ok(())
}

pub fn check_library() -> Result<()> {
    if !Mode::supported() {
        bail!("Vulkan integration is unavailable on macOS");
    }
    #[cfg(windows)]
    let name = "dk2b_vulkan_layer.dll";
    #[cfg(not(windows))]
    let name = "libdk2b_vulkan_layer.so";
    let adjacent = std::env::current_exe()?.parent().unwrap().join(name);
    if adjacent.is_file() {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    if std::path::Path::new("/usr/lib/dk2b").join(name).is_file() {
        return Ok(());
    }
    bail!(
        "Vulkan layer library missing: {}. Install the full dk2b package.",
        adjacent.display()
    )
}
