# dk2b

For the combined Dota 2 and Ravenswatch desktop see [Buddy](buddy/README.md).

Overlay renderer selection and developer playtesting: [Vulkan overlay setup](docs/vulkan-overlay.md).

Native Rust Dota 2 recorder, desktop manager and external overlay. No Electron,
Node runtime, injected DLLs, render hooks, game-memory access or automated game inputs.

Tagged releases provide Windows and Arch packages through OpenArtifact.
See the [release and publishing guide](docs/releasing.md) for installation,
CI setup, and connecting other projects to the shared publisher.

Players can send a saved match and a timestamped comment to a private iroh
collector from **Saved matches → Report**. The separate PostgreSQL-backed
`dk2b-reports` service opens that exact snapshot in a browser for review.
See the [collector setup and deployment guide](rust/reports-server/README.md).

## Run on Windows

Build: `cargo build --release`. Run `target/release/dk2b.exe`.

The app starts a separate recorder process, opens the egui desktop window and
adds a tray menu. The recorder remains active when the window is hidden. Close
the window to hide it in the tray; use **Quit agent** to stop both processes.
If the tray cannot initialize, closing minimizes the window instead.

1. The recorder discovers Steam libraries and installs its own GSI config. If
   discovery fails, set `DOKA_DOTA_DIR` to the `dota 2 beta` installation directory,
   then restart the app or use **Install / repair GSI configuration**.
2. In Steam's Dota launch options enable `-gamestateintegration`.
3. Restart Dota yourself after config installation. This app never starts Dota.
4. Play in **borderless window mode**. The enabled overlay follows Dota's
   foreground window. It hides on Alt+Tab or minimize and returns when the game
   regains focus. Its own controls stay usable while the game is underneath.
   The HUD follows the game window onto its monitor.
   `Alt+D` toggles the overlay; `Alt+I`
   toggles overlay interaction. The passive overlay passes mouse clicks through.
   In interactive mode, drag the overlay by its background, text, or stats.
   Buttons, the chat input, and sliders handle their own gestures. Use the wheel
   or scrollbar to scroll the chat. The tray also offers these controls.
   In interactive mode, **···** opens a floating menu with the transparency
   slider and **Return mouse to game**. Press **Alt+I** to use the overlay again.
   The inward arrows switch to a compact dashboard. It shows GPM and XPM, item
   icons and a refresh button. Select a recommendation focus directly from the
   eight status-bar icons. Hover an icon to see its name and purpose.
   Each player has one row with an avatar and up to six spell icons in HUD slot
   order. Hero status and teleport align at the right edge across all party rows.
   Spells and the TP scroll share a radial cooldown sweep. The scroll shows its
   remaining time in small outlined digits at the center of the icon. A dead hero's
   portrait turns red with a skull in the center. The status column shows the
   respawn timer and buyback indicator. A gold coin means
   buyback is available, a crossed gray coin means unavailable, and a question
   mark means the game has not supplied enough data. The outward arrows restore the
   full dashboard. The app remembers the last size mode.
   The chat button opens the match conversation. The dashboard shows reported GPM,
   the change in GPM and recent last hits per minute. The large number at the
   right is the wait in seconds until every displayed learned active spell is
   individually usable. White means cooldown is limiting. Blue means mana
   recovery takes longer than the remaining cooldowns. Zero means ready. Hover for details if the
   available data cannot support an estimate.
   With AI enabled, the dashboard
   also shows alternative purchases.
   Pick a goal beneath the items to switch builds immediately. Each button has
   an icon and the selected goal explains what its purchases help you do.
   **Other picks** refreshes the selected goal. A percentage
   beside an item shows the value of its owned components divided by its total
   cost. Hover for the component breakdown. A quick-buy marker appears only
   when the incoming game data explicitly identifies the queued item. Standard
   recordings typically contain just the observed inventory and stash.
   The same dashboard is on the
   desktop Live match tab. Position and opacity are saved in `ui.json`.
   Desktop Settings has the same slider
   and a reset-position button. On Windows the native HWND opacity applies to the
   whole widget, including its GPU backing, text and icons (0–80% transparency).
   Other platforms use background paint alpha.
5. **Saved matches** lists hero portraits, game clocks and observed outcomes.
   Drag the game clock to see the last recorded snapshot at or before that time.
   A sword marks your kills and a skull marks your deaths. Select a marker to
   jump to its time. Nearby markers open a list of individual events. Red spans
   cover the time your hero was observed dead, with gaps where capture stopped.
   In a capture gap, the view shows both the cursor and the actual snapshot time.
   Questions use the displayed snapshot. With match tools enabled, the coach can
   also inspect earlier and later observations captured by the time of the question.
   **Archive overlay** opens the in-game HUD in a separate opaque window. Select a
   match or move the history clock to update it. Its purchases come from the AI
   recommendations recorded at that moment. Replay reads the archive and makes no AI requests.
6. Choose **Settings → Interface language → Русский** for the Russian interface.
   The overlay, desktop, tray and shopping advice switch immediately. New chat
   replies use the selected language and keep Dota entity names in English.

The daemon binds only `127.0.0.1:3001` by default. If the port is occupied, change
`port` in `config.json` while the app is stopped, then repair the GSI config.
Do not run the old JS tracker on the same port.

## Contacts and live matches

In **Contacts**, click **Show my ID** and then click the displayed 8-character
code (for example `AB7K-2M9Q`) to copy it. Share it with your teammate; codes
expire after five minutes. Click the add-contact icon and enter their code.
The Mainline DHT resolves the code to a signed public Iroh Endpoint ID, without
a separate central service. Accepting the request saves both contacts; resolving
a code alone grants no access. The agents reconnect automatically. Full Endpoint
IDs remain supported for existing users (right-click the code to copy the full ID).
In Settings, edit the nickname initially taken from the computer's hostname.
Connected peers see name changes immediately and reconnecting peers get the latest name.
The agent reads the selected account's portrait from Steam's local avatar cache.
It shares a 48 × 48 PNG with contacts over iroh when the picture changes. Saved
portraits are available offline. A contact without a picture appears with initials.

**Live matches** groups visible contacts by their current match. Each card shows the
mode, clock, heroes and K/D/A. Hover a player to see level, last hits, GPM and XPM.
The green eye means **Online**. Click it to appear offline to contacts. The grey
crossed eye means **Invisible**. Invisible contacts disappear from live match cards,
participant counts and footer portraits. Teammates still exchange match telemetry.

While both agents record the same Dota match on the same side, each publishes its
own hero, resources, item slots, spell levels, cooldowns and build direction.
The first exchange supplies a baseline. Later exchanges carry changed fields.
The overlay receives a push for each new remote state and calculates spell
availability in Rust, including when AI is disabled. A disconnected teammate is
marked stale. Reconnecting establishes a fresh baseline.

SQLite stores teammate observations and gaps by match, player, source and game clock.
Select a time in Saved matches to inspect the observations available at that time.
Chat uses that selection for a historical question and the latest received state
for a live question. Teammate telemetry requires a shared positive Dota match ID.
Local bot recordings with a machine-specific match ID remain local.

The peer connection uses iroh with Endpoint ID lookup and relay fallback.
The endpoint identity survives restarts. Generating a new identity in Settings
gives you a new ID to share. The local recorder and desktop socket remain on
loopback. [iroh address lookup](https://docs.iroh.computer/concepts/address-lookup)

## Dota icons

Hero portraits, ability and item icons are fetched on demand by the daemon from
Valve's public `cdn.cloudflare.steamstatic.com/apps/dota2/images/dota_react/`
image paths and cached under `icons/` in the app data directory. GSI supplies
entity names, not image bytes. See the [GSI entity structure](https://github.com/antonpup/Dota2GSI)
and [OpenDota's matching hero image paths](https://github.com/odota/dotaconstants/blob/master/build/heroes.json).

The UI requests images over authenticated local HTTP and never sends the local
token to Valve. Four background requests at most, bounded request queue and a
256-texture UI cache keep networking out of the render loop. Cached files work
offline; missing icons use text placeholders and retries are throttled. CDN
failure cannot stop recording. Incoming GSI packet storage remains unchanged.

## Storage and filtering

The application's OS-specific local data directory contains `config.json`,
`matches.sqlite3`, and daemon logs. Its exact path is shown in Settings.
Override it with `--data-dir PATH` or `DOKA_DATA_DIR`. The configuration holds
the local GSI/socket token and optional AI key; keep it private.

Every eligible received packet is saved as JSON, including unknown/new GSI
fields, with receive time, provider timestamp and game clock. Authentication
secrets are removed. Original packets are retained independently of calculated
display fields. Repeated packets are intentionally retained. Nothing is
automatically pruned. Capture sessions distinguish process restarts, recording
pauses and transitions out of a game; the same account and Dota match ID resume
the same archived match. Missing beginnings/endings are valid. Unknown outcomes
remain unknown; closing the app never fabricates the end of a match.

Each distinct timed hero-kill event is also indexed by match, game time and
the reported killer and victim slots. The timeline highlights events involving
the recorded player. Opening an older match builds its index from saved packets.

SQLite uses WAL, FULL synchronous commits, foreign keys and transactional
packet/session/summary updates. A successful `saved:true` response is sent only
after commit. Storage failures return HTTP 503 and are visible in the UI.
There is no unbounded in-memory packet backlog. No claim is made about data
the game never delivered, OS/hardware failure guarantees beyond SQLite, or
delivery while the app is off. Back up a running database with SQLite's backup
API; copying only the main file can omit the WAL.

Local bot/test games on the standard map are also accepted while the local
player is actively playing. Without a positive match ID they receive an internal
`local:<UUID>` archive key; the original packet's match ID remains unchanged.
Clock resets, returning to hero selection after play, or leaving the game start
a separate local record. Pausing recording alone preserves that local identity.
After an agent restart, an eligible local game can continue its last recording
when the game clocks, player and recorded match state support continuity.
Ambiguous sessions start a new recording. Existing archive entries retain their IDs.

Demo/replay flags, menu states without an active local game, nonstandard maps, custom game
markers, spectator-shaped data and mismatched player accounts are excluded.
When lobby/mode metadata is present, known private/practice/unsupported modes
are rejected, except local bot/practice lobbies admitted for testing. **Native GSI may not expose lobby type or game mode**: the remaining
local online-match admission is a heuristic, not proof of public matchmaking.
Mode is explicitly unavailable in that case. Some private/replay cases cannot
be categorically ruled out from GSI alone; verify this on real public games.
See `rust/research/gsi.md`. There is no claim of Valve approval or ban immunity.

## Optional AI

In Settings, choose the AI provider. For an OpenAI-compatible server, enter its
base URL (for example `http://127.0.0.1:1234/v1`) and an API key if required.
Use the button beside the address to fetch `/models` and select a model. Manual
model entry is available for servers that do not publish a model list. The
Claude and Codex providers have separate CLI executable and model settings.
The app appends `/chat/completions` to API base URLs. Enable AI and save,
then use the dashboard or the desktop/overlay chat. Chat defaults to a short
call for an experienced player: an action and its matchup reason, with a second
option when it addresses a different threat. Ask explicitly for a recipe,
timing calculation or longer replay breakdown when you need one.
Enabling AI makes **Self** the default shopping focus. It continues useful
components and the player's actual inventory, adapting to observed threats,
economy and recent deaths/disables. Physical damage, spell damage, physical
protection, magic protection, team support, control and mobility remain
available as explicit problem focuses. They are not fixed build branches.

Automatic suggestions wait for meaningful permanent items or components.
The opening message asks the player to continue buying items. Manual refresh
bypasses this wait. Once a match has successful suggestions, it stays active
across inventory changes and daemon restarts. Significant independent purchases,
score/economy changes and new threats trigger background reviews, batched with a
45-second minimum interval. Failed updates retain the previous suggestions.
The arrow on the divider below the portraits collapses the purchase
block with a short animation. Its saved preference pauses automatic inference.
Reopening shows the previous items immediately and starts a background review.

Every newly recorded match captures the installed Dota client/server versions,
source revision and the separate GSI API version. A background resolver matches
these against an immutable revision of Valve's mirrored game data. Recipes,
prices, shop availability, item descriptions and hero ability facts are frozen
with a content hash in SQLite and exported inside reports. The model receives
these definitions; claimed component upgrades are checked against the recipe
graph. GSI purchaser provenance does not hide items physically held by the hero.

A small **Dota build ✓ / ~** indicator in the main window distinguishes matching
data from an unverified fallback. Downloads, caching and retries are automatic;
no game-reference configuration is required. A fallback is explicitly marked
and frozen for that match. Future matches can recover verified data. Legacy
recordings without a captured build never acquire a fabricated patch identity.
Historical AI lookups and report tooltips use their bundled reference, rather
than silently substituting today's patch. See [game reference details](rust/research/game-reference.md).
A missing or slow reference/AI server does not block recording.

For automatic overlay recommendations using an OpenAI-compatible provider, the
pinned purchase catalog is placed in an identical leading system prompt. The
current match snapshot and previously accepted item IDs follow it. Servers with
prompt/KV prefix caching (e.g. llama.cpp) can reuse the computed prefix; the
HTTP request still includes it. Smaller context windows retry a size-rejected
request with only currently relevant definitions. Automatic advice requests one
reason per item in the active interface language, and does not append older
model turns. Cached advice in a different language may remain visible until the
next refresh. Manual refresh and match chat retain their existing behavior.
The daemon logs elapsed time and provider-reported token/cache counters when
available, without logging prompt or key contents. Real cache hit rates depend
on server configuration and whether the pinned reference and locale change.

AI requests, partial/final answers, failures, model name, source packet anchor and
read-tool traces are archived in the same SQLite database. Closing/reconnecting a
window does not cancel daemon-owned inference. Streaming is committed and pushed
about every 200 ms; a broken stream retains its partial text and a visible error.
Every attempt has an ID and terminal status. **Cancel** stops the attempt;
**Repeat** creates a new attempt with the same match/snapshot and current AI
connection settings, without overwriting the previous failure. A hard daemon
restart marks unfinished attempts interrupted; it does not pretend they completed
or automatically repeat a potentially expensive model call.

The total request deadline is **10 minutes**, including tool rounds and queue
wait. The connection deadline is 15 seconds. Each model round uses a fresh HTTP/1
connection, with no proxy for loopback addresses. A connection closed before
response headers is retried up to twice; the progress is shown and the 10-minute
overall deadline is retained. Streams are drained through `[DONE]` or EOF before
the next tool round, avoiding half-consumed pooled connections through local
port-forwarders. Empty output, token exhaustion,
server HTTP errors, stream truncation and internal task errors are surfaced in
chat. The default output budget is 8192 tokens, configurable in Settings, with an
optional Qwen thinking switch (requires compatible server support). A server that
ignores streaming and returns normal JSON is supported too. Tools can be disabled
for servers without function-calling support. Two jobs run concurrently, at most
eight are queued/running, and a match has at most one active generation.

In **Saved matches**, select a row and scroll to its AI chat. Historical chat
works even without live GSI. Dialogues are separated by match; the recent ten
completed turns provide conversation context. The current match and selected
archive are never silently swapped. Unacknowledged submissions remain visible
in the window until acknowledged or rejected; accepted attempts are durable in
SQLite. Client-generated request IDs deduplicate replay after reconnect.

The assistant receives a compact frozen state and can call six read-only tools:
`current_state`, `state_at`, `match_timeline`, `match_summary`, `find_matches`,
`lookup_entities`. State/time queries are bounded by the request's saved packet
ID. Timeline output reports gaps/truncation (at most 1000 packets and 60 changes
per call); it compares item identities/charges and skill levels rather than
counting every cooldown tick as an event. Only observed changes are facts;
inventory changes do not prove purchases. Broad queries can require narrower
intervals. Six tool rounds with four calls per round are the safety limit.

Entity definitions come from public OpenDota `dotaconstants` JSON datasets,
downloaded concurrently on demand and cached under `knowledge/` for 24 hours.
An unavailable remote source falls back to cache with a warning. No question,
Steam ID or API key is sent to that source. Historical match patches may differ
from current constants; the tool explicitly reports this limitation. No
unrestricted SQL, file system or shell tools are exposed to the model.

Native Gemini API and OpenDota player scouting remain outside this version;
OpenAI-compatible providers share the configured connector.

The selectively ported inventory calculation is used in both live and history
views. An optional `item-prices.json` in the data directory maps item names
without `item_` to numeric prices. No external price fetch is needed. An absent
or partial catalog is explicitly labelled incomplete; it is not authoritative
net worth. Historical estimates use the currently loaded catalog. Raw packets
remain unchanged. `_doka` fields in socket output are calculated for display.

## Development and validation

The project, window and binary are named **dk2b**. The existing
`Doka/Doka2 Buddy/data` directory and GSI config filename are intentionally retained
for compatibility, so existing matches, connection settings and icons are reused.
SQLite schema upgrades from v1 to v2 in place; no game data is deleted.

`cargo test --workspace --locked` runs the regular Rust suite.
`cargo clippy --all-targets --locked -- -D warnings` checks all targets.

### Party network tests

Run `python scripts/team_smoke.py --binary target/release/dk2b.exe` to exercise
two separate daemon processes with synthetic GSI, unsolicited cooldown updates,
disconnect/reconnect, and historical readback after restart.

Run **`cargo test-party`** during development. The suite needs loopback UDP.
With Cargo dependencies already available, it can run offline. Each peer has
its own identity, temporary database and ephemeral port. Dota and Steam can stay closed.

| Layer | Where to add a regression | What it exercises |
| --- | --- | --- |
| Party rules | `rust/app/src/party/state/tests.rs` | Deliver, delay or repeat frames between in-memory peers. Advance explicit timestamps to test the three-hour deadline instantly. |
| QUIC transport | `rust/buddy-net/src/tests.rs` | Connect authenticated iroh endpoints on loopback. The shared test fixture supplies address lookup and uses real QUIC streams. |
| Persistence and replies | `rust/app/src/party/service_tests.rs` | Force a SQLite write failure and replay the invitation. Supply stale ping replies to check that only the matching response confirms a probe. |
| Party service | `rust/app/src/party/network_tests.rs` | Send commands to running actors, observe snapshots, reopen SQLite and verify that peers still converge and respond. |

Before distributing a binary, run the following checks from the workspace root.

- **Two processes:** `python scripts/party_smoke.py --binary target/release/dk2b.exe`. Uses normal discovery, the desktop WebSocket API, temporary Steam profiles and a hard process restart. Covers invitations, avatar changes, pings, exit while disconnected and identity rotation. On macOS or Linux use `target/release/dk2b`.
- **Public relay:** `cargo test-party-relay`. Requires Internet access. Both endpoints disable direct UDP routes, share only their IDs and exchange requests over a public relay.

### Recorder and AI checks

`python scripts/smoke.py` exercises the **release** executable using isolated
temporary Steam/Dota folders and a local mock LLM. It checks HTTP auth, all-packet
storage, filters, socket controls, history readback, transaction failure,
hard-stop recovery, continued games, AI independence/history and shutdown.
It never launches Dota or changes its installed configuration.

`python scripts/ai_smoke.py --binary target/release/dk2b.exe` checks durable SSE
partials (including split UTF-8), all six tool calls, historical chat, socket
reconnection, empty/length/HTTP/stream failures, idempotency, repeat, cancellation
and hard-stop recovery. Its model and knowledge fixtures are local; no real model
or Dota is launched. The 10-minute deadline is configured in code; the test does
not spend ten minutes waiting for it to elapse.

`python scripts/preview.py` launches a separate UI with synthetic data under
`target/preview`. Quit it through its own **Quit agent** button before rebuilding.
Use an installed Python 3 interpreter; WindowsApps aliases may not work.

The original JS inventory calculation is retained as a development-only oracle
under `rust/reference/stats`; its Rust verification crate is `rust/stats-rs`.
`rust-anything gate rust/stats-rs` verifies that selected port. This is **not** a
claim of whole-app equivalence: the SQLite recorder, protocol and UI are new.
The runtime directly includes the pure Rust port and does not load the N-API
verification bindings. See `rust/research/stats.md` for cases and results.

## Platforms

Windows release build and native window/overlay interaction were checked.
On Linux/XFCE, Alt+D, Alt+I, the tray input toggle, dragging and buttons were
checked with Dota running on X11. macOS has a platform path and tray adapter
that still need native verification. Linux builds require GTK3/AppIndicator and usual X11/Wayland
development libraries. On Linux the live overlay requires verifiable X11/XWayland
foreground-window information. It stays hidden when the compositor withholds it.
Wayland can also restrict global hotkeys and overlay stacking.

If Alt+I minimizes Dota on X11, open Dota's launch options in Steam.
Set `SDL_VIDEO_MINIMIZE_ON_FOCUS_LOSS=0 %command%` and keep any existing
game arguments after `%command%`. If the launch options already contain
`%command%`, prepend only `SDL_VIDEO_MINIMIZE_ON_FOCUS_LOSS=0`.
Restart Dota to apply the setting. This also changes minimize behavior on
Alt+Tab. Dota can rewrite the corresponding setting in `video.txt`.

On XFCE/X11, dk2b temporarily hides panels on the game's monitor while the
interactive HUD has focus over fullscreen Dota. Switching back to the desktop
restores them. The panel's desktop auto-hide setting is preserved.

macOS can require OS permission for hotkeys. A native external overlay over
exclusive fullscreen is outside scope. No system-wide autostart service or
installer is installed in this version.

Additional CLI: `--daemon`, `--status`, `--shutdown`, `--install-gsi`, `--help`.


## Diagnosing the actual local setup

`python scripts/preview.py --binary PATH --ui-proof` launches an isolated
checkerboard behind the HUD, to check actual Windows composition rather than
judging transparent pixels on a black screenshot background. It never launches
Dota. On Windows native layered-window alpha is restricted to the current GUI
thread's `dk2b overlay`; no game HWND, memory or rendering hook is touched.

`python scripts/real_ai_probe.py --binary PATH --settings CONFIG_JSON` explicitly
runs a short request against the configured real provider using a synthetic match.
It checks a real `current_state` tool call followed by a final answer. Unlike the
mock test, this consumes inference on the configured server; it is opt-in.

### Overlay views and draft slots

The external HUD resolves Party, Draft, Match and Pause through one phase renderer
(`ui/overlay_views.rs`). Closing Pause returns to the same live Match renderer;
view changes do not reset telemetry. Expired peer observations keep their row and
resume in place on the next valid packet.

Draft shows the ten Radiant/Dire positions. Click a position to open the existing
native tooltip surface in interactive mode: search filters the hero thumbnail grid,
click or Enter assigns a hero and advances to the next empty position. The roster
is optional. GSI identities take priority, including supported party player slots.
Assignments are scoped to the match and included in subsequent recorded snapshots,
AI context and local opponent evidence; replay uses the roster known at its cursor.

Item suggestions have six cached directions: Balance, Damage, Survivability,
Control, Support and Mobility. One AI response supplies all six. Switching icons
only changes the displayed purchases; refresh updates the full batch. Direction
icons and refresh disappear with the collapsed suggestion block.
