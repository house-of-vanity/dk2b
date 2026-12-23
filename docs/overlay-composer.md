# Overlay composition and block contracts

The saved `ui.json` contains a versioned `layouts` workspace: named profiles,
each containing a list of windows and named view trees. The initial views are
`party`, `draft`, `match`, and `pause`; users can add, duplicate and delete views.
Each window stores `view_rules`: a display name, game events matched with OR,
and priority. Matching views compete by priority, with stable ID tie-breaking;
fallback rules are considered only when no specific rule matches. Views without
events are editor-only. The current native/Vulkan host renders the first window only.
Window IDs are independent of native viewport IDs, so adding simultaneous windows
does not require changing the document or block identity model.
The profile picker creates an empty one-window profile with one free canvas view.
Its adjacent copy button creates a stock demo layout named `Copy 1`, `Copy 2`, etc.

The default match tree flows vertically according to the number of players
and visible abilities. Recommendations start collapsed. The live profile
remembers the last choice in its block state across matches and restarts.

```
Players
Collapsible block: Recommendations
  Item suggestions
Row: Status bar
  GPM / XPM
  Flexible spacer
  Report button (β)
  Draft button
  Refresh button
  Connection status
```

All status-bar children are independent blocks. The draft button opens the
existing hero picker. Moving/deleting it does not change the picker implementation.
The report button opens the existing developer moment-note form; version-one
documents gain it once in the default footer. Removing it is persisted. Row and
per-child vertical alignment support top, center and bottom. Width-aware blocks,
including root columns, support fixed width and horizontal alignment.
Player rows retain aligned portraits, resources, abilities and status indicators,
with independent settings for resource bars, compact numbers and player source.

The older free canvas could freeze the height of three preview players and an
open shop. When that stock canvas is active, the app keeps it and creates a
separate Compact HUD profile with flowing rows and an optional Roshan indicator.
Selecting the original profile restores the manual positions.

The menu shows the party, falling back to online contacts. RTT measures a
regular peer sync, including response processing. It adds no network requests.
The local row summarizes up to five completed results, newest at the right.

During play the daemon observes each local GSI packet. A pause snapshot carries
the latest 256 changes in kills, deaths and assists plus observed durations.
The timeline marks kills above the line, deaths below it and assists as dots.
Time estimates use game seconds, interpolate within a tick using arrival times,
and exclude pauses, missing flags and gaps longer than five game seconds.
Observations start with the running daemon. The income strip groups hero gold,
creep and summon gold, and passive and shared gold. Before the horn the grid
shows starting resources and creep counts instead of per-minute figures.

## Rendering and editing

`ui/overlay_composer.rs` registers `BlockPlugin` implementations. Each plugin owns
its key, settings defaults/validation, inspector, data contract, evaluation, AI
task declarations, optional preferred width and painting. New plugins can implement
the trait and join the registry without adding cases to the document format.
Current plugins are compiled Rust components; layouts and settings rebuild at
runtime without compiling code. No Rhai interpreter or external model is required.

The desktop editor and both overlay backends use the same renderer. The editor
adds selection/hover outlines and drag targets from the renderer's node rectangles.
Properties appear in a popup anchored to the block's transformed screen rectangle.
The compact inspector keeps dropdown choices open and closes on an outside click,
Escape or its close button. Sources/fields and related options share rows; scrolling
is only needed when the available screen height cannot contain the settings.
Width controls require a plugin's `supports_width` capability and a parent row
that allocates child widths. Player rows and intrinsic status/action blocks do not
expose them; obsolete width overrides on those blocks are cleared on load.
Tree operations and canvas dragging use the same validated subtree mutations.
Moving nodes preserves IDs; duplication remaps internal input/condition references.
Undo/redo and unapplied drafts remain separate from the active document.

The canvas uses a scene transform for pan/zoom. `overlay_scale::LayerDensity`
temporarily selects the effective monitor-density × scene-zoom for glyph
rasterization and restores desktop density before properties popups are drawn.
This avoids stretching a low-resolution font atlas. It does not change desktop
zoom or the existing game overlay viewport scaling.

The document is bounded (32 profiles, 16 stored windows/profile, 256 nodes/window,
12 layout levels). Node IDs are unique across a window's scenes. Unsupported
plugins, invalid settings, broken ports and cyclic data inputs fail validation.
Older monolithic `footer` nodes migrate to the component row on load.

## Data contracts and conditions

`ui/overlay_contract.rs` defines scalar port types, source references, outputs,
typed recommendation payloads and a pure evaluator. Evaluation happens before
painting, including for sources inside hidden/collapsed containers. Identical
plugin/settings/input tuples share an evaluated result within the snapshot pass.
Snapshot producers own slow operations; painting/evaluation performs no network IO.

Inputs bind to a game field or another node's published output. Data dependencies
are checked for cycles. A parent's visibility condition reading a child's output
is legal: visibility does not control that child's data evaluation.

Conditions support all/any groups, negation, equality/inequality, numeric comparisons,
and explicit known/unknown checks. Evaluation uses three-valued logic: negating an
unknown value remains unknown. Only true conditions show a live block. Optional
space reservation retains its measured height while hidden. In editor selection
mode hidden conditional blocks remain visible as ghosts; interaction mode uses the
live conditions. Changing a status value does not restructure the editor panels.

The Roshan block is an observation contract, not an inference engine. Its location
port accepts an explicit `live.dk2b_roshan` extension containing `location` and
`observed_at_ms`; supported values are `upper_pit`, `lower_pit`, `moving_upper`,
`moving_lower`, `dead`. Missing/stale observations publish no location. Ordinary
GSI is not assumed to expose this information. No location is invented from the
clock or model knowledge. Ability-leveling recommendations are not implemented;
the combat-sequence block exposes the existing proactive-spell recommendation.

## AI demand and scheduling

Plugins declare `model::OverlayTask`s. Current tasks are item recommendations
(purpose + maximum displayed count) and a combat sequence. Player readiness,
resource meters, buttons, conditions, connection state and observation readouts
do not request AI. A widget with no AI blocks has no AI demand.

The active document collects tasks and required input/condition dependencies.
Conditions/collapse do not unregister necessary producers. Unreferenced disabled
subtrees contribute no work. Tasks normalize independently of tree order: identical
purposes merge with the highest requested item limit. The client sends changes
through `SetOverlayTasks` and replays subscriptions after reconnecting.

The coach requests only those purposes, in one response, sharing the game/reference
context. Cached unused branches are retained locally but excluded from the current
question context. Adding a block expands the next batch; reordering a block does
not create a request. A switchable recommendation block subscribes to all six
groups exposed by its selector in one batch; a fixed-goal block subscribes only
to that goal. Selecting a group only swaps persistent cached data and never
schedules or interrupts model work. Valid branch results and their requested
limits survive a daemon restart, including responses with fewer than the maximum
number of items. Background turns preserve the displayed cache and replace only
successfully updated branches. Stable game contexts get a background refresh
after 120 game seconds; relevant changes retain the 45-second batch cadence.
An explicit refresh reevaluates active AI tasks,
including an explicitly registered combat-sequence block. Pure data sources already
recompute from the current snapshot.

There is a single shared provider permit for chat, live recommendations and replay
simulation. Task changes arriving during a turn coalesce; the next turn is prepared
from the latest packet, not an old queued snapshot. Task-driven follow-ups reuse
fulfilled cached results; explicit refresh remains a forced request. Removing all
AI demand cancels overlay generation.

`ai_dialogue.rs` keeps a bounded recommendation conversation per match/hero/provider.
Previous reference catalogs are not repeated in history: it stores compact question
summaries and structured decisions. Branches no longer requested are removed from
history. On rollover, current cached recommendations provide continuity. A
recoverable provider/context/session error gets one fresh-dialogue retry before
surfacing a persistent failure; the last usable plan remains visible.
Capability failures are isolated from the rest of the batch. Valid item branches
are retained even when another branch or the combat sequence is invalid. A shared
per-capability circuit breaker suppresses automatic retries for 30 seconds, then
2, 10, 30 and 60 minutes after successive failures. Explicit refresh bypasses the
cooldown; successful output, task reconfiguration and a new match rearm it. Scoped
errors are published on the plan and block status instead of global error toasts.

Runtime collapse state is stored separately under `profile/window/node` keys.
Switching saved profiles preserves each profile's state. Applying a document
initializes new containers and changed defaults without resetting unrelated profiles.
Archive playback and editor preview have independent state and cannot submit live
recommendation or draft-edit commands.

## Extending the system

The block library lives below the structure tree. Its left-aligned grouped catalog
stays visible above a separate detail panel with settings, input bindings, published
sample values and a draggable demo. Demo width uses the same block preference and
window content width as the overlay; it does not stretch small icons to the panel
width. The canvas starts at actual overlay scale, with separate 1:1 and Fit controls.
Dropping the demo creates a fresh-ID copy with the configured settings.
Preview evaluation never sends live commands; releasing outside the canvas cancels.

Document version three adds optional per-node `placement` (position and size) and
the `canvas` container. Existing flow documents keep their appearance. The first
free drag freezes the view's measured geometry, converts rows/columns to canvases,
and moves the dragged subtree to the outer canvas. Other blocks keep their original
positions. Containers retain their children and collapse/condition semantics.
During a drag, only a temporary document is rendered; release commits one undoable
operation. Escape or an outside drop discards it.

Snapping compares left/center/right and top/center/bottom against other block
bounds, canvas edges and eight-point inner margins. Its threshold stays six screen
pixels across zoom levels. Shift disables snapping while retaining guides. Layout
bounds and guides are painted only in the editor. Explicit geometry is shared by
the native HUD, archive HUD and Vulkan renderer.

The Sample switch supplies a separate deterministic snapshot with teammates,
cooldowns, goal-specific purchases, spell sequence, Roshan observation and draft
picks. Unbound data-value blocks show sample gold without changing saved inputs.
The pause screen gets a local report fixture; no live request is needed.

Library demos include a state selector backed by ephemeral snapshot fixtures.
Roshan offers upper/lower pit, movement, defeated, stale and unknown observations;
player and AI blocks offer readiness, mana, cooldown, death and request states.
The renderer and published ports use the same selected fixture. Drag payloads carry
only the configured node and its measured size, never the demo observation or mode.
Roshan uses a scalable horned emblem, directional status and an optional compact caption.

For a pure block, register a plugin, declare its ports/settings, derive outputs
from `UiSnapshot`, and paint them. For another AI capability, also add a typed task,
merge it in the coach's batch request, validate its structured answer and publish
the result in the snapshot. Do not start a provider request from a widget callback.
Future script support should target these bounded contracts and the scene document,
rather than run inside the game/Vulkan layer.

Regression coverage includes original HUD text/geometry at narrow/wide sizes in
English/Russian, profile persistence, nested contracts, unknown/stale data, cycle
rejection, shared evaluation, popup editing, direct canvas dragging, zoom density,
AI-demand normalization, sequential provider calls and context-recovery retries.

Positioned blocks retain an optional logical `content_size`. Their outer size applies
one uniform layer transform to the entire subtree, including text, icons and hit
regions. Legacy placements without this field use the measured natural render size.
The selected block has a bottom-right scale handle; resizing commits one undo step,
and Escape discards the temporary layout. The inspector exposes percentage scale
instead of independent clipping dimensions. Editor hit targets prefer the smallest
visible block over its container, and editor handles occupy a separate top layer.

Render layers are flat under the host Area: egui does not support nested sublayers.
Logical ancestors still compose transforms; ordered reusable paint slots keep z-order
consistent when siblings are reordered. The editor uses one stable gesture surface
above content. Press captures its target until release, hit testing follows paint
order and skips containers when a child is hit. Alt-click cycles overlapping blocks;
Layers actions move a positioned block to the front/back without changing peers' order.

Roshan consumes native GSI `map.roshan_state`, `map.roshan_state_end_seconds`
and spectator `roshan.alive` / `phase_time_remaining` when supplied. Ordinary
player packets may omit these and Roshan coordinates even while he is on screen.
The fallback publishes `expected_location` separately from observed `location`;
its rendered pit carries `~` and never implies confirmed life or a completed walk.
The explicit pit-rules setting defaults to Valve 7.41 (starts top, natural
five-minute day/night changes from 15:00), with a 7.38–7.40 option for older games.
Custom games, menus and missing clocks have no schedule prediction. No AI is used.
Sources: https://www.dota2.com/datafeed/patchnotes?version=7.41&language=english
and https://github.com/antonpup/Dota2GSI/tree/master/Dota2GSI/Nodes .

Roshan appearance is per instance: `wide` (96×22 logical points) or `square`
(22×22). Both use the same status, provenance and timer model. The wide indicator
shows pit direction and either the reported respawn-phase timer or the next natural
pit-switch time. The square uses a state badge and a progress strip. Labels and
source explanations live in the shared HUD tooltip. `~` retains the distinction
between a schedule prediction and an observation. Switching appearance on a placed
node updates its logical size while preserving its scale and position.
