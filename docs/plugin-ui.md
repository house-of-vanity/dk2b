# Plugin desktop UI contract

Buddy owns the window and display fit (including Gamescope native DPI), game picker, General/settings entry, shared connections footer and overlay renderer selection. Hosted plugins must not independently resize or change the root viewport scale. Standalone plugin applications may keep their own scale and window policy.

Use the optional `buddy_widgets::shell` defaults for a familiar desktop: 42-point crown, 244-point two-tab group, 36-point tool targets, and 232–284-point library sidebar. The game switcher/settings should remain at the same top-right anchor regardless of plugin. Custom games may use a different main layout or tabs; do not make a game pretend to be Dota or Ravenswatch.

A plugin supplies its own theme, display font, game controls, metrics, history/detail composition, and HUD content. The host restores its base style before applying the next theme; fonts are registered under unique names. Use semantic colors for state (e.g. victory, defeat, cooldown, mana), not the game palette. Keep dense metrics and input text in legible UI fonts. Ship license notices with each distribution format for any bundled fonts/artwork.

When introducing a plugin, extend the cross-plugin test in `buddy/src/platform/tests.rs`: test settings, switching and common anchors at 640×480, 720×412 and 1400×950, and check its interactive controls at minimum size and supported languages. The two-pixel logical anchor tolerance applies to the shared controls, not to the plugin's content. No independent networking, renderer or Settings implementation is required just to provide a custom theme.

The read-only `Plugin UI contract` CI runs on relevant pull requests and main pushes, without publishing packages. Both the UI check and releases consume `buddy/ravenswatch-revision.txt`; push the fork revision first when updating it.

## Match review policy (desktop and reports)

Buddy and Report Server own the outer shell, game selection, common transport and storage. Each game registers its own review renderer (desktop plugin and `rust/reports-web/src/plugins.rs` viewer); the plugin owns layout, interaction, visual style, and scroll policy. Reuse shared widgets for familiar controls where useful, but a game may choose its own layout, colors, or scrolling.

Dota's `rust/dota-review` is the reference implementation: both desktop history and WASM reports use its shared renderer. Dota detailed analytics use a bounded, non-scrolling viewport; long event lists scroll only inside their own widgets. `offline_stats::bounded_page` and the compact-mode layout tests apply only to Dota. They must not be imposed by the Buddy or Report Server host on Ravenswatch or future plugins. Shared report fields are optional/versioned so older GSI-only archives remain readable.

## Dota overview telemetry

The live and history views share their player/scoreboard layout and floating AI assistant; history charts and event icons seek the matching stored clock. Charts use bounded sampled observations and signed Radiant-minus-Dire lead. If complete ten-player net worth is unavailable, the dashboard shows observed XPM instead of an empty team-gold chart. GPM/XPM omit the first 30 game seconds because the near-zero clock produces extreme startup rates; stored packets are unchanged. The hover ruler previews a clock and only a click seeks. A missing measurement is not a zero. The known per-player KDA is preferred; kill-log-only counts are lower bounds and assists remain unknown. Both the pick strip and scoreboard use the same icon-based stat tooltip. Use the shared aspect-preserving icon painter for rectangular artwork.

Movement, dwell heat and durable item first appearances derive incrementally from stored GSI packets. Gaps, deaths and unknown locations do not become fabricated routes, purchases or elapsed times; the death tooltip identifies the last observed alive snapshot, cooldown observations and uncertainty bounds. Item timing means first observed possession, not necessarily a purchase. Heat is relative dwell through completed time buckets; zone totals cover the recording, and the ranked lane legend divides only by time with a known position (including other locations).

The terrain reference in `review_map.rs` is selected by confirmed recorded build/revision, not by the date of the current installed game. The 7.42 reference image is fetched asynchronously from a pinned, SHA-256-verified public source and cached on the user's machine, not included in the installers. Its coordinate calibration and provenance are documented next to the provider. Unknown/future builds get the schematic fallback, never silently today's terrain. A new terrain family requires a separate pinned image/hash/calibration and verified build mapping.

Local-bot GSI may receive a positive match ID only at POST_GAME. Continue the same local match only when identity, clock, frozen score and continuity evidence agree. The history list hides verified post-game-only duplicate tails without deleting stored rows.


### Shared AI provider contract

General owns the provider and model settings (OpenAI-compatible HTTP, Claude CLI,
Codex CLI). A plugin can depend directly on the game-independent
`rust/ai-provider` crate, or access `dk2b::plugin::ai` from Buddy's host API.
Hosted games receive a cloneable `ai::AiAccess` via `Game::sync_ai`; they can call
`access.structured_turn(isolated_workspace, messages, compact).await`. The handle
tracks General settings changes, serializes host requests and does not expose
credentials. The out-of-process Dota recorder uses the same underlying
`ai::structured_turn(config, isolated_workspace, messages, compact).await` with
its existing queue and synchronized General configuration. The caller
supplies only its own context and must validate the JSON before displaying or
acting on it. No game-specific tools are provided by the structured API. Each
plugin owns its game knowledge, recommendation policy, dialogue and cached
results; Dota's chat queue still serializes its own requests. The shared provider
crate contains no Dota types and no match database dependency.

### General and private devices

General is a host-owned, viewport-fitted three-card layout without vertical
scrollbars. Only the active game's settings tab is shown. Shared history browser
controls belong to the game that implements that library. Developer mode and report receiver preferences are migrated from the existing Dota config only when their common values are absent. Local recording and the storage limit are independent, persisted Dota plugin preferences. Switching developer mode never changes retention, resumes recording, or requests deletion. Do not select or start another game to display General.

Personal-device names default to the OS hostname and can be overridden locally.
Only authenticated, paired device peers exchange these labels via an optional
RPC; the endpoint IDs, trust set, cache paths and history protocol are unchanged.
Names are cached for offline display, and hosted games receive them through
`Game::sync_device_names`. Friend-profile codes and device-pairing codes are
different scopes; neither publishes automatically, and the shared read-only
invite control offers an explicit copy action.

### Shared report access

Report server is a General preference. The host offers a cloneable
`dk2b::plugin::reports::ReportAccess` via `Game::sync_report_access`. A capable
plugin can snapshot its configured target and call
`ReportTarget::upload_with_progress` with its authenticated Iroh endpoint and
compatible encoded report. Dota uses the exact same target API, retaining its
existing outbox, export and receipt validation. Explicit report submissions require a configured destination, not developer mode; automatic developer-note submissions remain gated by developer mode.
The server and web register each game independently. A completed Ravenswatch run
uses its original compressed recording and the same game-specific analysis and
egui saved-run view as the desktop plugin. Uploading does not depend on a Dota
snapshot or database, and no live Raven report is supported. Server and desktop
builds use the same pinned integration-fork revision; commit and publish that
revision before advancing `buddy/ravenswatch-revision.txt` for a release.
A future plugin must negotiate a supported report schema before sending its own payload.

## Settings design system

Use `buddy_widgets::settings` for hosted settings: `card`/`card_frame`, `heading`, `property`, `icon_action` and `notice`. Cards have a common neutral warm surface, restrained accent, and consistent spacing. Form labels have a shared reserved column and controls use 24-point rows; trailing icon actions have fixed targets, accessible labels and tooltips. Keep inputs in the same position in loading, disabled and enabled states. Put routine explanations on the relevant control's tooltip; use `notice` for actionable status, warnings and errors. Avoid nested decorative frames, duplicate headings, and empty helper rows. The host owns the General layout, private device pairing and friend invitations; plugins own their game-specific inputs and may still design their unique game views.
