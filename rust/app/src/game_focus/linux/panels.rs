//! Xfwm lowers a fullscreen client when our interactive HUD takes focus.
//! Withdraw only mapped XFCE docks wholly inside the game while the HUD has focus.
use super::Display;
use x11rb::{
    protocol::xproto::{AtomEnum, ConnectionExt, SetMode, Window},
    rust_connection::RustConnection,
};

#[derive(Default)]
pub(super) struct Panels {
    area: Option<(Window, [i32; 4])>,
    // X11 maps windows in this connection's save-set when it closes, including
    // on process exit or a crash. No desktop preferences are changed.
    _hold: Option<RustConnection>,
}

impl Display {
    pub(super) fn hide_panels(&mut self, game: Window, bounds: [i32; 4]) {
        let area = Some((game, bounds));
        if self.panels.area != area {
            self.panels = Panels::default();
            if let Ok(hold) = self.hide_overlapping_panels(bounds) {
                self.panels = Panels { area, _hold: hold };
            }
        }
    }

    fn hide_overlapping_panels(&self, bounds: [i32; 4]) -> anyhow::Result<Option<RustConnection>> {
        let c = &self.connection;
        let a = &self.atoms;
        let clients = c
            .get_property(
                false,
                self.root,
                a._NET_CLIENT_LIST,
                AtomEnum::WINDOW,
                0,
                4096,
            )?
            .reply()?;
        let Some(windows) = clients.value32() else {
            return Ok(None);
        };
        let mut docks = Vec::new();
        for window in windows {
            let ty = c
                .get_property(false, window, a._NET_WM_WINDOW_TYPE, AtomEnum::ATOM, 0, 1)?
                .reply()?;
            if ty.value32().and_then(|mut v| v.next()) != Some(a._NET_WM_WINDOW_TYPE_DOCK) {
                continue;
            }
            let class = c
                .get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 64)?
                .reply()?;
            if class.value.split(|b| *b == 0).nth(1) != Some(b"Xfce4-panel")
                || !self.visible_geometry(window)?.is_some_and(|panel| {
                    let [l, t, r, b] = panel.bounds;
                    l >= bounds[0] && t >= bounds[1] && r <= bounds[2] && b <= bounds[3]
                })
            {
                continue;
            }
            docks.push(window);
        }
        if docks.is_empty() {
            return Ok(None);
        }
        let (hold, _) = x11rb::connect(None)?;
        for window in docks {
            hold.change_save_set(SetMode::INSERT, window)?.check()?;
            hold.unmap_window(window)?.check()?;
        }
        Ok(Some(hold))
    }
}
