# Native UI and external overlay

The shared renderer in `app/src/ui.rs` draws current GSI data and optional chat in both the root desktop viewport and a secondary overlay viewport. History is only in the desktop viewport. The overlay is a transparent, decorated-free external OS window with always-on-top and mouse passthrough; it does not interact with the game process.

Primary sources:

- https://docs.rs/egui/0.33.0/egui/viewport/index.html — eframe native supports multiple viewports; immediate viewports share an application update cycle.
- https://github.com/emilk/egui/blob/0.33.0/crates/egui/src/viewport.rs — viewport builder settings and commands for transparency, window level, focus, native dragging and mouse passthrough.
- https://docs.rs/global-hotkey/0.7.0/global_hotkey/ — Windows and macOS require their event loop on the manager's thread; Linux global shortcuts are X11-only.
- https://docs.rs/tray-icon/0.21.3/tray_icon/ — native tray API; Linux requires GTK initialization/event processing. The Linux adapter owns its tray on a dedicated GTK thread. Tray initialization failure on any platform keeps the app reachable by minimizing instead of hiding the root window.
- https://raw.githubusercontent.com/tauri-apps/tray-icon/tray-icon-v0.21.3/Cargo.toml — matching Linux GTK API dependency is `gtk = "0.18"`; Linux also requires native GTK/AppIndicator libraries.

Limitations requiring native testing: macOS global shortcut permissions and window level across spaces; Linux compositor handling of topmost/transparency/passthrough, especially Wayland. The supported overlay gameplay mode is borderless windowed Dota, not exclusive fullscreen. Calling `Visible(false)` is reserved for a successful tray adapter; tray creation failure falls back to minimize.

No claim of Valve approval or anti-cheat certification is made. External rendering and GSI-only collection deliberately avoid process injection, game memory access and input automation.
