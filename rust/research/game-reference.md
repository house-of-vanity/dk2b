# Match-scoped game reference

`provider.version` is the GSI payload/API version, not the gameplay patch. At
capture time the daemon reads `game/dota/steam.inf` from the discovered Steam
installation. ClientVersion, ServerVersion and SourceRevision identify the
build. The captured `dk2b_game_version` extension is stored with GSI snapshots;
legacy packets remain unknown rather than inheriting the installed game today.
The installed version is refreshed off the UI thread; an active match retains
its captured identity.

The background resolver finds a matching `steam.inf` in the bounded recent
history of SteamTracking/GameTracking-Dota2. It verifies all three build fields
and downloads items, shared abilities and English gameplay descriptions from
that one immutable commit. Own-hero definitions supplement descriptions with
damage types, effective base values and targeting metadata from the same commit.
Unknown numeric values remain unknown. Valve localization placeholders are not
invented numbers. Recipe alternatives are retained along with the canonical path.

Verified snapshots are cached by build identity under `knowledge/versions`.
`match_references` binds a sealed JSON bundle to each match with first-write-wins
semantics. BLAKE3 covers version, source and all definitions. Model errors do not
discard the binding. Reports embed the bundle; replay simulations copy the same
binding into their isolated SQLite database. Local chat, report analysis and
report reference cards cannot replace missing historical facts with current data.

If the build cannot be identified, is older than the resolver's bounded mirror
history, the mirror is delayed, or a download fails, the existing OpenDota cache
is usable as an explicitly unverified snapshot. It never claims build equality.
Fallbacks are frozen in the match database but are not put into the reusable
verified-build cache. Future matches try verification again. Existing old reports
with no embedded reference return missing facts instead of current definitions.

The planner builds its eligible shop from data rather than a hardcoded item
list. The model receives item mechanics, recipes, own ability definitions and
the version/source/hash. Each recommendation identifies evidence and any owned
components it claims to consume. The response validator rejects unknown evidence,
unowned components and nonexistent recipe relationships before publication.
This validates structural claims; free-form tactical reasoning remains model
output and is not a proof that a purchase is optimal.

Self and problem focuses share the same inventory/context and reference. A
component is never promoted to a completed item merely because it represents
half of the cost. Physical hero slots establish possession; purchaser identifies
provenance. Courier attribution still requires explicit ownership.

The integration smoke test uses a fake Steam installation, cached fixture facts,
an isolated recorder and a loopback model. It covers opening suppression, manual
refresh, independent purchases, transferred items, collapse/resume, durable
references and historical simulation. The ignored public-network Rust smoke
test separately verifies the real installed build and Hoodwink/Gleipnir facts.
