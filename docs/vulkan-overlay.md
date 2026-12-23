# Overlay modes and playtesting

The default **Transparent window** backend is unchanged. **Vulkan integration** sends
the existing egui HUD's meshes and textures from dk2b to a named Vulkan layer in Dota.
The game-side library does no database, AI, GSI or game-memory work. Local transport is
authenticated with a per-session token and has bounded messages and timeouts.

The desktop and layer must be built together (wire version 3). The bridge sends
changed meshes, clipping rectangles and texture patches. Each side retains a
complete snapshot so a missed update can fall back to a full texture. The layer
records transfers and drawing on the same graphics queue. It reuses mapped
buffers and recorded draw commands per swapchain image, and skips HUD work
when the image's previous submission is still busy. The shader applies the
latest position and zoom while font rasterization settles after wheel input.
Cargo compiles the WGSL shader to SPIR-V at build time.

## Setup

Use the full Windows installer/portable ZIP, rather than the standalone EXE: the
`dk2b_vulkan_layer.dll` must be beside `dk2b.exe`. Arch packages include
`/usr/lib/dk2b/libdk2b_vulkan_layer.so`.

In Settings → **Dota 2 connection and overlay**, select the renderer and save.
This installs/repairs GSI and adds `-gamestateintegration`; Vulkan additionally adds
`-vulkan` and removes conflicting graphics flags. Other launch arguments and other
games' settings are preserved. A backup of `localconfig.vdf` is written before editing.
Steam must be closed if its launch options need changing, because Steam caches that
file. The adjacent copy button provides the required flags for manual setup.

Restart Dota after first enabling the layer and after updating dk2b. A running game keeps its loaded
layer until the process exits, including when switching to another demo hero. On Windows, saving the Vulkan setup also checks the game's
installed Steam depots. If Vulkan Support is missing, dk2b asks Steam to install it.
If Steam shows a confirmation, accept it and wait for the download before starting Dota.
You can also enable **Dota 2 – Vulkan Support** under **Dota 2 → Properties → DLC**.
Hover the plug beside the renderer
to check the connection. The disk icon saves the setup and the copy icon copies the Steam flags.
Switching back to the transparent-window renderer unregisters
the per-user layer; it does not change the game's graphics API back. Already running
games stop drawing the Vulkan HUD immediately when dk2b changes mode or hides it.

`Alt+D` toggles the HUD; `Alt+I` toggles interaction. On Windows, input is routed through
the game's window message handler. A muted rose border marks the interactive HUD.
Clicks and scrolling outside the panel and its open controls go to Dota immediately.
A drag stays with the window where the mouse button was pressed until release.
Clicking the game returns keyboard focus while leaving the HUD draggable.
On Linux the HUD stays in the Vulkan frame while dk2b waits for the X11/XWayland controls
to open. `Alt+I` opens a draggable native panel at the corresponding position on the
game window. Moving it updates the position used by Vulkan. Pure Wayland compositors
can restrict both global shortcuts and native panel positioning. Use an X11 session
for the interactive controls. macOS exposes
only the existing window renderer.

The layer is registered per-user through the standard Vulkan loader locations. Its
name is `VK_LAYER_DK2B_overlay`, and its rendering is restricted to `dota2`. To disable
loading for a particular process, set `DK2B_DISABLE_VULKAN=1` before launch. Loader
integration does not establish anti-cheat approval; no bypass or concealment is used.

## Developer mode

The **Developer mode** card expands to show recording, history size and the report
server. The database icon opens packet diagnostics. Recording runs by default. The
agent evicts the oldest archived match when allocated data exceeds 1 GB and protects
open captures. In developer mode, drag the logarithmic size slider or enter a value
in MB (1000 MB = 1 GB). Returning to the default limit asks for confirmation if it
would delete matches. Until confirmed the agent keeps both the history and developer mode.
Raw snapshots and tool diagnostics are developer controls. The
report button stays disabled unless developer mode and a report endpoint are configured.

In either HUD backend a fixed **β** badge marks a playtest moment immediately. The
anchored editor has optional text, **Done**, and **Cancel note**. Text is saved as it
changes; closing/leaving the editor retains even an empty note. Cancel deletes it.
The packet and game clock are frozen at the initial click. Notes appear on the archive
timeline and are included in exported reports.

With developer mode and a report endpoint enabled, completed matches containing notes
enter an automatic delivery queue. An open editor prevents auto-upload. There is a short
quiet period after editing so accidental marks can be cancelled. Delivery uses the
existing persistent outbox and immutable payload/retry identity. Automatic reports
omit AI chat. A compact history badge shows sending, failed, or acknowledged delivery;
acknowledgment survives restarts and prevents automatic duplicate uploads.

## Build and verify

```powershell
cargo build --release -p dk2b -p dk2b-vulkan-layer
cargo test -p dk2b -p dk2b-overlay-wire -p dk2b-vulkan-layer
powershell -NoProfile -File scripts/vulkan-smoke.ps1
```

The Windows GPU probe uses its own temporary layer manifest, test window and local
paint server. It does not install a registry entry or touch Steam/Dota settings. It
checks loader chaining, alpha blending and preservation of background pixels by GPU
readback, enable/disable, two swapchain lifetimes, and destruction. Run it outside
environments that prohibit loopback sockets. `DK2B_VULKAN_TRACE=1` enables layer diagnostics;
`DK2B_VULKAN_ENDPOINT` overrides bridge discovery for isolated tests/custom deployments.

For the Linux GPU check, build the release layer and its example and run on an X display:

```sh
cargo build --release --locked -p dk2b-vulkan-layer --lib --example dk2b-vulkan-probe
python3 scripts/vulkan-smoke-linux.py target/release/examples/dk2b-vulkan-probe target/release/libdk2b_vulkan_layer.so
```

The Arch release workflow exercises the packaged library with Xvfb and Mesa software
Vulkan. Native Steam is the supported
initial target; Flatpak/container runtimes may require exposing the layer and endpoint
paths inside their sandbox. HDR swapchains and non-graphics present queues currently
leave the original frame untouched and report an unsupported-configuration error.
