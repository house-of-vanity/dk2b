# Plugin desktop UI contract

Buddy owns the window and display fit (including Gamescope native DPI), game picker, General/settings entry, shared connections footer and overlay renderer selection. Hosted plugins must not independently resize or change the root viewport scale. Standalone plugin applications may keep their own scale and window policy.

Use the optional `buddy_widgets::shell` defaults for a familiar desktop: 42-point crown, 244-point two-tab group, 36-point tool targets, and 232–284-point library sidebar. The game switcher/settings should remain at the same top-right anchor regardless of plugin. Custom games may use a different main layout or tabs; do not make a game pretend to be Dota or Ravenswatch.

A plugin supplies its own theme, display font, game controls, metrics, history/detail composition, and HUD content. The host restores its base style before applying the next theme; fonts are registered under unique names. Use semantic colors for state (e.g. victory, defeat, cooldown, mana), not the game palette. Keep dense metrics and input text in legible UI fonts. Ship license notices with each distribution format for any bundled fonts/artwork.

When introducing a plugin, extend the cross-plugin test in `buddy/src/platform/tests.rs`: test settings, switching and common anchors at 640×480, 720×412 and 1400×950, and check its interactive controls at minimum size and supported languages. The two-pixel logical anchor tolerance applies to the shared controls, not to the plugin's content. No independent networking, renderer or Settings implementation is required just to provide a custom theme.

The read-only `Plugin UI contract` CI runs on relevant pull requests and main pushes, without publishing packages. Both the UI check and releases consume `buddy/ravenswatch-revision.txt`; push the fork revision first when updating it.

## Dota overview telemetry

The live and history views share their player/scoreboard layout and full-width input; history charts and event icons seek the matching stored clock. Charts use bounded sampled observations and signed Radiant-minus-Dire lead. If complete ten-player net worth is unavailable, the dashboard shows observed XPM instead of an empty team-gold chart. GPM/XPM omit the first 30 game seconds because the near-zero clock produces extreme startup rates; stored packets are unchanged. The hover ruler previews a clock and only a click seeks. A missing measurement is not a zero. The known per-player KDA is preferred; kill-log-only counts are lower bounds and assists remain unknown. Both the pick strip and scoreboard use the same icon-based stat tooltip. Use the shared aspect-preserving icon painter for rectangular artwork.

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
