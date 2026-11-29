# Accepted decisions

## ADR-001: Selective replacement
Accepted 2026-11-28. Replace relevant JS behavior with a standalone Rust app;
Electron and unrelated scouting/updater features are excluded. The source JS is
a reference, not a runtime fallback. User authorized implementation through a
working Windows binary, so no per-unit approval pauses are required.

## ADR-002: Separate recorder and UI
Accepted 2026-11-28. One executable has daemon and GUI entry modes. Local
authenticated WebSocket commands/snapshots connect the processes. egui desktop
and transparent OS overlay share components. Close hides UI; explicit Quit stops
the agent. Borderless Dota is sufficient. No injection or game automation.

## ADR-003: Raw archive and observed intervals
Accepted 2026-11-28. Retain all eligible packets except auth credentials, without
pruning/deduplication. SQLite owns matches, capture sessions and packet journal.
Match/account keys reunite sessions after restart. FULL WAL transactions precede
save acknowledgement. Partial games and unknown results are normal.

## ADR-004: Optional independent AI
Accepted 2026-11-28. OpenAI-compatible configurable URL/model/key, with blank key
allowed locally. Explicit questions only; bounded in-memory dialog and fresh
match context. Inference executes outside storage work.

## ADR-005: Platform boundaries and honest admission
Accepted 2026-11-28. Windows checked; macOS/Linux source adapters are unverified.
Use GSI only. Positive local-match identity plus exclusions admits online-match
candidates when native GSI omits lobby metadata; do not label guessed modes or
claim certainty of public-lobby classification or anti-cheat approval.

## ADR-006: Admit local bot games for testing
Accepted 2026-11-28 at the user's request. Standard-map local bot/test matches
are eligible even without a positive match ID. Synthetic local archive IDs avoid
merging every game under zero; raw GSI data remains unmodified. Demo/custom and
spectator filters still apply. Local identity across agent restarts is not
asserted without a stable upstream match ID.

