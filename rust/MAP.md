# Migration map

Goal: selective standalone Rust replacement, Windows first, portable source for
Windows/macOS/Linux. GSI recorder is independent of egui and optional AI.

- Accepted decisions: [DECISIONS.md](DECISIONS.md).
- Platform/GSI discovery: done; unit tests and isolated configuration exercised.
- Recording and SQLite: done; transactions, restart recovery and socket control tested.
- Desktop, tray and external egui overlay: done on Windows; live/history inspected,
  Alt+D and Alt+I exercised. Native game verification remains user-owned.
- OpenAI-compatible chat: done; local HTTP mock covers context, history, optional
  key and recording during a pending response.
- Selected inventory calculation: done; 95/95 source cases, Rust Anything gate passes.
  Runtime directly includes pure `stats-rs/src/port.rs`; bindings are verification only.
- macOS/Linux native verification: open; adapters implemented, not executed there.
- Strict public/private/replay identification: open GSI metadata limitation; documented
  heuristic admission must be verified with real packets.

Out of scope: Electron, OpenDota scouting, native Gemini connector, automatic
updater/installer, multi-agent synchronization, database cleanup, historical
analytics beyond bounded observed-event tools and saved-state interpretation.

2026-11-28 update: local standard-map bot/test games are admitted for testing.
Missing/zero match IDs use synthetic local archive keys, with clock/phase/exit
boundaries separating games. Restart starts a new partial local record when no
reliable Dota ID exists. Raw packets preserve their actual match ID.

Overlay update: compact shared HUD with hero portrait, health/mana, economy,
ability/item images and cooldowns; auto-height mini/full external window.
Background transparency/position saved separately in ui.json. Valve images
download asynchronously through an authenticated daemon asset endpoint and
persist on disk. Windows preview exercised actual CDN downloads, slider and
mini-panel resizing; recorder smoke covers offline cached images and auth.


AI reliability update: daemon-owned durable jobs, SSE partial/final persistence,
600-second deadline, visible errors/retry/cancel, crash interruption recovery,
per-match dialogue, pinned read-only tools and archived-match chat are implemented.
`ai_smoke.py` covers complete protocol behavior using a local model and knowledge
fixtures. Product/package/binary renamed dk2b; legacy data/config paths preserved.
