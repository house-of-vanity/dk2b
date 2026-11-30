//! Ask the X window manager and the keyboard seat which top-level window owns
//! focus. Native Wayland surfaces are invisible to X; an inconclusive result
//! must hide the HUD, even if an earlier observation belonged to Dota.
mod panels;

use super::Foreground;
use std::{
    cell::RefCell,
    ffi::OsStr,
    path::Path,
    sync::RwLock,
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    errors::ReplyError,
    protocol::xproto::{AtomEnum, ConnectionExt, GetPropertyReply, MapState, Window},
    rust_connection::RustConnection,
};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW,
        _NET_WM_PID,
        _NET_WM_STATE,
        _NET_WM_STATE_FOCUSED,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DOCK,
        _NET_CLIENT_LIST,
        _NET_SUPPORTED,
        _NET_WM_NAME,
        UTF8_STRING,
    }
}

struct Display {
    connection: RustConnection,
    root: Window,
    atoms: Atoms,
    wayland: bool,
    hostname: Option<String>,
    local_socket: bool,
    reports_hidden: bool,
    last_game: Option<GameWindow>,
    panels: panels::Panels,
}

#[derive(Clone, Copy)]
struct GameWindow {
    id: Window,
    owner_pid: Option<u32>,
}

struct Geometry {
    bounds: [i32; 4],
    fullscreen: bool,
}

static BOUNDS: RwLock<Option<[i32; 4]>> = RwLock::new(None);

/// Last confirmed game client rectangle in global X11 pixels, right/bottom exclusive.
pub(super) fn game_bounds() -> Option<[i32; 4]> {
    *BOUNDS.read().ok()?
}

fn one_id(reply: GetPropertyReply) -> Option<u32> {
    (reply.bytes_after == 0 && reply.value_len == 1)
        .then(|| reply.value32()?.next())
        .flatten()
        .filter(|id| *id != 0)
}

fn active_window(reply: GetPropertyReply) -> Option<Window> {
    // Xfwm can append a zero after the active XID. We request the first
    // WINDOW and independently verify it against the keyboard focus.
    reply.value32()?.next().filter(|id| *id != 0)
}

fn client_rect(
    mapped: MapState,
    hidden: bool,
    same_screen: bool,
    origin: [i16; 2],
    size: [u16; 2],
) -> Option<[i32; 4]> {
    if mapped != MapState::VIEWABLE || hidden || !same_screen || size.contains(&0) {
        return None;
    }
    let [x, y] = origin.map(i32::from);
    let [width, height] = size.map(i32::from);
    Some([x, y, x + width, y + height])
}

fn identify(own: bool, executable: Option<&OsStr>, class: &[u8], title: &[u8]) -> Foreground {
    if own {
        return if (title == super::OVERLAY_TITLE.as_bytes()
            || title == super::PICKER_TITLE.as_bytes())
        {
            Foreground::Overlay
        } else {
            Foreground::Other
        };
    }
    let game_executable =
        executable.is_some_and(|e| e == "dota2" || e.eq_ignore_ascii_case("dota2.exe"));
    // WM_CLASS contains NUL-separated instance and class. Steam/Wine can
    // expose a launcher or a sandbox PID but still supply the exact app ID.
    let game_class = class.split(|&b| b == 0).any(|name| {
        [
            b"dota2".as_slice(),
            b"Dota 2",
            b"dota2.exe",
            b"steam_app_570",
        ]
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
    });
    if game_executable || game_class {
        Foreground::Dota
    } else if executable.is_none() && class.is_empty() {
        Foreground::Unknown
    } else {
        Foreground::Other
    }
}

fn local_pid(
    pid: Option<u32>,
    machine: &[u8],
    host: Option<&str>,
    local_socket: bool,
    class: &[u8],
) -> Option<u32> {
    let machine = machine.strip_suffix(&[0]).unwrap_or(machine);
    if !machine.is_empty() {
        return pid.filter(|_| host.is_some_and(|h| machine.eq_ignore_ascii_case(h.as_bytes())));
    }
    // winit publishes the PID and hostname separately. On a local Unix
    // socket its own PID plus WM_CLASS (instance, class) lets us verify the
    // title during that gap. A TCP/SSH display can reuse the same PID.
    let own_class = class.split(|b| *b == 0).nth(1) == Some(b"dk2b".as_slice());
    pid.filter(|id| *id == std::process::id() && local_socket && own_class)
}

impl Display {
    fn open() -> Option<Self> {
        std::env::var_os("DISPLAY").filter(|d| !d.is_empty())?;
        let (connection, screen) = x11rb::connect(None).ok()?;
        let root = connection.setup().roots.get(screen)?.root;
        let atoms = Atoms::new(&connection).ok()?.reply().ok()?;
        let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland"));
        let hostname = std::fs::read_to_string("/proc/sys/kernel/hostname")
            .ok()
            .map(|name| name.trim().to_owned());
        let local_socket = socket2::SockRef::from(connection.stream())
            .peer_addr()
            .is_ok_and(|a| a.is_unix());
        let reports_hidden = connection
            .get_property(false, root, atoms._NET_SUPPORTED, AtomEnum::ATOM, 0, 1024)
            .ok()?
            .reply()
            .ok()?
            .value32()
            .is_some_and(|mut ids| ids.any(|id| id == atoms._NET_WM_STATE_HIDDEN));
        Some(Self {
            connection,
            root,
            atoms,
            wayland,
            hostname,
            local_socket,
            reports_hidden,
            last_game: None,
            panels: Default::default(),
        })
    }

    fn active(&self) -> Result<Option<Window>, ReplyError> {
        let c = &self.connection;
        let a = &self.atoms;
        let active = c.get_property(
            false,
            self.root,
            a._NET_ACTIVE_WINDOW,
            AtomEnum::WINDOW,
            0,
            1,
        )?;
        let keyboard = c.get_input_focus()?;
        let Some(window) = active_window(active.reply()?) else {
            return Ok(None);
        };
        // During Alt+Tab/root focus and on XWayland over a native surface, a
        // window manager may still have a previous EWMH active window.
        let mut focus = keyboard.reply()?.focus;
        for _ in 0..8 {
            if focus == window {
                break;
            }
            if focus <= 1 || focus == self.root {
                return Ok(None);
            }
            focus = c.query_tree(focus)?.reply()?.parent;
        }
        if focus != window {
            return Ok(None);
        }
        if self.wayland {
            let state = c
                .get_property(false, window, a._NET_WM_STATE, AtomEnum::ATOM, 0, 128)?
                .reply()?;
            if !state
                .value32()
                .is_some_and(|mut v| v.any(|id| id == a._NET_WM_STATE_FOCUSED))
            {
                return Ok(None);
            }
        }
        Ok(Some(window))
    }

    fn identity(&self, window: Window) -> Result<(Foreground, Option<u32>), ReplyError> {
        let c = &self.connection;
        let a = &self.atoms;
        let pid = c.get_property(false, window, a._NET_WM_PID, AtomEnum::CARDINAL, 0, 1)?;
        let machine = c.get_property(
            false,
            window,
            AtomEnum::WM_CLIENT_MACHINE,
            AtomEnum::STRING,
            0,
            64,
        )?;
        let class = c.get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 128)?;
        let machine = machine.reply()?;
        let class = class.reply()?;
        let reported = one_id(pid.reply()?);
        let pid = local_pid(
            reported,
            &machine.value,
            self.hostname.as_deref(),
            self.local_socket,
            &class.value,
        );
        if pid == Some(std::process::id()) {
            let title = c
                .get_property(false, window, a._NET_WM_NAME, a.UTF8_STRING, 0, 64)?
                .reply()?;
            return Ok((identify(true, None, &class.value, &title.value), reported));
        }
        let exe = pid.and_then(|id| std::fs::read_link(format!("/proc/{id}/exe")).ok());
        Ok((
            identify(
                false,
                exe.as_deref().and_then(Path::file_name),
                &class.value,
                &[],
            ),
            reported,
        ))
    }

    fn visible_geometry(&self, window: Window) -> Result<Option<Geometry>, ReplyError> {
        let c = &self.connection;
        let a = &self.atoms;
        let attributes = c.get_window_attributes(window)?;
        let state = c.get_property(false, window, a._NET_WM_STATE, AtomEnum::ATOM, 0, 128)?;
        let geometry = c.get_geometry(window)?;
        let origin = c.translate_coordinates(window, self.root, 0, 0)?;
        let attributes = attributes.reply()?;
        let state = state.reply()?;
        let hidden = state.bytes_after != 0
            || state
                .value32()
                .is_some_and(|mut ids| ids.any(|id| id == a._NET_WM_STATE_HIDDEN));
        let extent = geometry.reply()?;
        let origin = origin.reply()?;
        let fullscreen = state
            .value32()
            .is_some_and(|mut ids| ids.any(|id| id == a._NET_WM_STATE_FULLSCREEN));
        Ok(client_rect(
            attributes.map_state,
            hidden,
            origin.same_screen,
            [origin.dst_x, origin.dst_y],
            [extent.width, extent.height],
        )
        .map(|bounds| Geometry { bounds, fullscreen }))
    }

    fn focused(&mut self) -> Result<(Foreground, Option<[i32; 4]>), ReplyError> {
        let previous = self.last_game.take();
        let Some(active) = self.active()? else {
            return Ok((Foreground::Unknown, None));
        };
        let (kind, pid) = self.identity(active)?;
        let game = match kind {
            Foreground::Dota => GameWindow {
                id: active,
                owner_pid: pid,
            },
            Foreground::Overlay => {
                let Some(game) = previous else {
                    return Ok((Foreground::Other, None));
                };
                if self.wayland && !self.reports_hidden {
                    return Ok((Foreground::Unknown, None));
                }
                let (owner, game_pid) = self.identity(game.id)?;
                if owner != Foreground::Dota
                    || game.owner_pid.is_some_and(|pid| Some(pid) != game_pid)
                {
                    return Ok((Foreground::Other, None));
                }
                game
            }
            other => return Ok((other, None)),
        };
        let Some(geometry) = self.visible_geometry(game.id)? else {
            return Ok((Foreground::Other, None));
        };
        if kind == Foreground::Overlay && geometry.fullscreen && !self.wayland {
            self.hide_panels(game.id, geometry.bounds);
        } else {
            self.panels = Default::default();
        }
        self.last_game = Some(game);
        Ok((kind, Some(geometry.bounds)))
    }
}

#[derive(Default)]
struct Monitor {
    display: Option<Display>,
    retry: Option<Instant>,
}

impl Monitor {
    fn poll(&mut self) -> (Foreground, Option<[i32; 4]>) {
        if self.display.is_none() {
            if self.retry.is_some_and(|t| t > Instant::now()) {
                return (Foreground::Unknown, None);
            }
            self.retry = Some(Instant::now() + Duration::from_secs(3));
            self.display = Display::open();
        }
        let result = match self.display.as_mut().map(Display::focused) {
            Some(Ok(result)) => result,
            Some(Err(ReplyError::ConnectionError(_))) => {
                self.display = None;
                self.retry = Some(Instant::now() + Duration::from_secs(3));
                (Foreground::Unknown, None)
            }
            // A BadWindow while switching focus is ordinary; keep the socket.
            _ => (Foreground::Unknown, None),
        };
        if result.0 != Foreground::Overlay
            && let Some(display) = &mut self.display
        {
            display.panels = Default::default();
        }
        result
    }
}

pub(super) fn foreground() -> Foreground {
    thread_local! { static MONITOR: RefCell<Monitor> = RefCell::default(); }
    let (state, bounds) = MONITOR.with(|monitor| monitor.borrow_mut().poll());
    if let Ok(mut saved) = BOUNDS.write() {
        *saved = bounds;
    }
    state
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn active_window_accepts_xfwm_padding() {
        let reply = |id: u32, bytes_after| GetPropertyReply {
            format: 32,
            type_: AtomEnum::WINDOW.into(),
            length: 1,
            value_len: 1,
            value: id.to_ne_bytes().to_vec(),
            bytes_after,
            ..Default::default()
        };
        assert_eq!(active_window(reply(42, 0)), Some(42));
        assert_eq!(active_window(reply(42, 4)), Some(42));
        assert_eq!(active_window(reply(0, 4)), None);
        assert_eq!(active_window(GetPropertyReply::default()), None);
    }
    #[test]
    fn geometry_tracks_the_client_and_drops_minimized_or_unmapped_games() {
        let geometry =
            |state, hidden, screen| client_rect(state, hidden, screen, [-1920, 80], [1600, 900]);
        assert_eq!(
            geometry(MapState::VIEWABLE, false, true),
            Some([-1920, 80, -320, 980])
        );
        assert_eq!(geometry(MapState::VIEWABLE, true, true), None);
        assert_eq!(geometry(MapState::UNMAPPED, false, true), None);
        assert_eq!(geometry(MapState::UNVIEWABLE, false, true), None);
        assert_eq!(geometry(MapState::VIEWABLE, false, false), None);
    }
    #[test]
    fn missing_client_machine_allows_only_own_class_on_a_unix_socket() {
        let pid = Some(std::process::id());
        let class = b"custom-resource-name\0dk2b\0";
        assert_eq!(local_pid(pid, b"", Some("desktop"), true, class), pid);
        assert_eq!(local_pid(pid, b"\0", None, true, class), pid);
        assert_eq!(local_pid(pid, b"", None, false, class), None);
        assert_eq!(
            local_pid(pid, b"another-host", Some("desktop"), true, class),
            None
        );
        assert_eq!(local_pid(pid, b"", None, true, b"dk2b\0Firefox\0"), None);
        assert_eq!(local_pid(Some(1), b"", None, true, class), None);
        assert_eq!(
            local_pid(Some(42), b"DESKTOP\0", Some("desktop"), false, b""),
            Some(42)
        );
    }
    #[test]
    fn title_alone_cannot_identify_a_game_or_overlay() {
        assert!(matches!(
            identify(
                false,
                Some(OsStr::new("firefox")),
                b"Navigator\0firefox\0",
                b"Dota 2"
            ),
            Foreground::Other
        ));
        assert!(matches!(
            identify(true, None, b"dk2b\0", b"dk2b"),
            Foreground::Other
        ));
        assert!(matches!(
            identify(true, None, b"dk2b\0", b"dk2b overlay"),
            Foreground::Overlay
        ));
        assert!(matches!(
            identify(false, None, b"", b"dk2b overlay"),
            Foreground::Unknown
        ));
    }
    #[test]
    fn game_requires_exact_executable_or_x_class() {
        assert!(matches!(
            identify(false, Some(OsStr::new("dota2")), b"", b""),
            Foreground::Dota
        ));
        assert!(matches!(
            identify(false, None, b"steam\0Steam_App_570\0", b""),
            Foreground::Dota
        ));
        assert!(matches!(
            identify(false, None, b"steam_app_5700\0", b""),
            Foreground::Other
        ));
    }
}
