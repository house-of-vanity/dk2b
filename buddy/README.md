# Buddy

Buddy is a second entry point for the Dota and Ravenswatch applications.
Keep the two repositories as siblings named `doka2-buddy` and
`mod-ravenswatch-buddy`. Both original Cargo manifests still build independently.
From the root of doka2-buddy run

```sh
cargo build --manifest-path buddy/Cargo.toml --locked --release --target-dir target
cargo test --manifest-path buddy/Cargo.toml --locked --target-dir target
cargo test --locked -p dk2b -p buddy-net
```

Open `target/release/buddy` (on Windows, `buddy.exe`). The default game is Dota.
Use `--game ravenswatch` to start in the viewer. Both games use the existing Buddy UI; Dota prepares its daemon only when selected
or its shared settings are explicitly opened. Ravenswatch-only installs work
without any Dota service. On Steam Deck, the Ravenswatch package adds a dedicated
Gaming Mode launcher (`buddy --game ravenswatch --steam-deck`) using the original
Gamescope fullscreen, physical-pixel scaling and controller handling. In Desktop
Mode, with Steam open, run `buddy-add-to-steam` once to add it to the Non-Steam
library; SteamOS also attempts registration on desktop login. See
[Steam Deck packaging](../packaging/arch/steam-deck.md).
Use the game icon in the top right to switch. Each game keeps its page, selection,
widget settings and background workers. Exit an older standalone Dota instance
first so that both its hotkeys and its recorder are released. For Vulkan, keep
a matching dk2b layer beside the executable as described in
[the Vulkan guide](../docs/vulkan-overlay.md).

## Settings and overlay controls

The gold gear opens the same settings window from either game.

* **General** contains language, AI, diagnostics, overlay rendering, global
  shortcuts and Connections (private devices and, where the Dota Party service
  is available, the friend profile). The shared renderer selection is persisted
  once for Buddy; each plugin resolves supported native outputs. Dota needs its
  explicit **Apply setup** action to change Steam launch options.
* Every installed game has its own tab with only game-specific setup and library
  controls. Ravenswatch retains its original recording format and library.
* Click a shortcut binding, press the new chord, or press Escape to cancel.
  A failed registration leaves the old binding in place. If another application
  owns a startup shortcut, Buddy retries and can still use it in the foreground.
  Shortcuts are saved under the Buddy local data directory in `shortcuts.json`.

Alt+D toggles visibility. Alt+I shows the active HUD and toggles mouse control.
Drag the HUD and press the shortcut again to return input to the game. Keep
the combined Buddy running to receive global shortcuts. The Ravenswatch Bridge
reads the controls from `config/overlay-control.json` in its own data directory.
Switching games suspends the inactive HUD and leaves recording running.

The Vulkan layer must be next to Buddy. Choosing Vulkan registers the user
layer. Restart the game in a Vulkan session. Windows Direct3D games will
continue to use a transparent window. Ravenswatch uses a separate paint
endpoint and falls back to the native window for dragging and when no layer
connects. On Linux, run the recorder through the combined executable
(`buddy play`, `buddy bridge` or `buddy overlay`) to enable the layer adapter.
The standalone Ravenswatch viewer and Bridge keep their native renderer.

On Windows the transparent window is the original Ravenswatch raster HUD
presented by Win32. The HUD status in the game tab shows the active output.
On Linux the window option also offers **Auto**, **X11** and, in a Gamescope
session, **Gamescope**. Auto follows the launcher's choice. Switching the
surface keeps the recording open. In the combined host you can drag across
the game area. The default position is still above the minimap.

## Widgets

The game menu includes **Overlay widgets**. Dota opens its full editor.
Ravenswatch exposes chapter, advice, modifiers, damage and result visibility.
The Bridge picks up the changes on its next refresh. Settings live in
`config/hud.json` in the Ravenswatch data directory. The Bridge retains its
native raster HUD on Windows and Gamescope. The two games use the same Rust
widget tree for editing. Game-specific drawing and analysis live in the plugins.

## Ravenswatch on Windows

The viewer finds Steam libraries including a second drive. In **Run History**
when empty, or in **Settings**, choose one recorder before starting the game.

* **RSMM** uses the enabled RavenswatchOverlay collector.
* **Standalone** uses the existing experimental read-only collector
  for verified game builds. Use it with a clean game. Its choice detection is limited.

Start the game within two minutes. Do not start a second recorder from a shortcut.
If a legacy HUD is still running, close the old desktop application to release
its hotkeys. In the combined app, open **Settings → Ravenswatch → Connect HUD**.
This requires live RSMM data. Buddy temporarily hides the previous HUD, reads
the same feed and leaves the existing recorder alone. For an older standalone
capture without RSMM, start the updated Bridge next game instead.

The Bridge closes with the game. Diagnostic output goes to
`logs/desktop-bridge.log`. A regular game save or an RSMM log cannot reproduce
a full recording. Recent log summaries are shown separately when available.
To import existing archives enter the library, recordings folder or portable
application directory in the viewer settings.

## Personal devices

Run the combined Buddy on both devices. From either game, choose **My devices**
on the bottom bar or **Settings → Connections**. Click **Show my ID**, then click the displayed short code (for example
`AB7K-2M9Q`) to copy it. Enter each computer's code into **Pair** on the other.
Codes expire after five minutes; the Mainline DHT resolves the signed public
Iroh ID. Verify each code on your own screen before pairing. Both devices must
still explicitly pair with each other. Full endpoint IDs remain supported via
the code button's context menu.
This grants read access to active and completed Ravenswatch recordings including recorded player names.
Both computers need to be online together to exchange files. Select **All recordings**
to open the Ravenswatch feed. Former remote libraries are local caches only.
No SSH client, account or key is used.

The two-way allowlist is separate from Dota contacts. The service uses a persistent
local endpoint key and a dedicated iroh protocol. It checks live records approximately every three seconds, completed history once a minute and when
**Sync** is pressed. The footer shows responding devices over paired devices,
excluding this computer. The count uses the most recent sync and expires after
130 seconds without a completed check. It transfers original completed
`run-YYYYMMDD-HHMMSS-ffffff.jsonl.zst` recordings and validated complete lines from active
`run-YYYYMMDD-HHMMSS-ffffff.jsonl` recordings. Active prefixes resume on reconnect and are replaced
by the final archive without a duplicate. Save profiles, credentials and other devices' cached copies are excluded. The initial limits
are 64 MiB compressed, 256 MiB expanded per recording, 128 new files per pass,
8 GiB cached per peer and 16 peers. Completed files are treated as immutable.
Unpairing stops transfers. Downloaded files remain in `paired/<device>/recordings`
under the local Ravenswatch data directory. Nothing is deleted remotely.

## Adding a game

Register the Rust library in `src/main.rs`. Its adapter in `src/games.rs`
supplies an ID, icon, theme, fonts, optional library and widget settings, plus a
background preparation function returning a UI-thread factory. The shell owns
window creation, active selection, the picker, input routing and lifecycle.
It keeps native egui references on the UI thread. Collectors and game-specific
types stay inside the corresponding application libraries. The boundary is a
Rust source contract for linked crates. Independent binary plugins would require
a versioned runtime interface.

`rust/buddy-net` contains shared QUIC transport. `rust/buddy-widgets` owns the
serializable nodes, input references, conditions, subtree edits and ID remapping.
Dota retains its existing Party protocol, SQLite history, view rules and GSI.
Ravenswatch owns recording validation, run grouping, recommendations and the Bridge.

## Refreshing the Dota roster

Use a fresh cache directory on every patch. From the parent repository run

```sh
python scripts/update_ability_readiness.py --cache-dir target/new-patch
python scripts/update_combat_mechanics.py --cache-dir target/new-patch
python scripts/update_hero_roster.py --cache-dir target/new-patch
```

See [plugin sync boundaries](../docs/plugin-sync.md) for the shared API and remaining Dota history and headless-service boundaries.
