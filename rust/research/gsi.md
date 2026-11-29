# GSI and platform discovery

Checked 2026-11-28 against source repositories, not assumptions about hidden game data.

## Input fields and classification

- [Dota2GSI Map source](https://github.com/antonpup/Dota2GSI/blob/master/Dota2GSI/Nodes/Map.cs) parses `name`, `matchid`, `game_state`, `win_team`, `customgamename`, clocks and map state. Its current map parser does not establish `game_mode` or `lobby_type` as GSI fields. These fields exist in match APIs but must not be assumed present in GSI.
- [Dota2GSI Player source](https://github.com/antonpup/Dota2GSI/blob/master/Dota2GSI/Nodes/Player.cs) distinguishes a local flat player object and nested `teamN/playerN` objects for spectators. Rejecting nested spectator data is supported by this distinction.
- [xzion/dota2-gsi](https://github.com/xzion/dota2-gsi) documents `player.activity == playing`, map custom game name, full multiplayer spectator data, GSI config location and payload updates. The flat/local-player shape alone does not prove a public matchmaking lobby.
- [ValveSoftware GSI issue](https://github.com/ValveSoftware/Dota2-Gameplay/issues/7805) contains the `-gamestateintegration` launch option in a user report to the upstream project. This remains a setup instruction to verify in the user's real game, not a launch option this application changes silently.

Inference: A nonzero match ID plus a real local playing account, ordinary map and no custom game marker filters common demo/bot/custom/spectator cases. It is not a mathematical proof of a public lobby versus private or replayed match. If current GSI does not expose sufficient metadata, strict certainty requires an additional trustworthy source or explicitly documented classification limits. Do not fabricate a Turbo/All Pick label when mode is missing.

## Integration mechanics

- Installation selection prefers Steam libraries containing `appmanifest_570.acf`
  over leftover `game/dota/cfg` folders. Verified against a real machine where
  Steam moved Dota from C: to D: but left the old directory on C: behind.

- Config location follows [Dota2GSI's integration instructions](https://github.com/antonpup/Dota2GSI#how-to-use): `<dota 2 beta>/game/dota/cfg/gamestate_integration/gamestate_integration_<name>.cfg`.
- The Rust platform module installs only `gamestate_integration_doka2_buddy.cfg`, verifies its marker before replacing it, and uses a same-directory temporary file, `sync_all`, then rename. This avoids partially written config contents.
- [Rust rename documentation](https://doc.rust-lang.org/std/fs/fn.rename.html) documents file replacement and underlying platform differences. The implementation uses replacement of a regular file, never a directory and never a different application's file.
- Steam roots cover Windows standard installs and drive-root Steam directories, macOS Application Support, Linux conventional and Flatpak Steam roots. Every discovered root reads `steamapps/libraryfolders.vdf` and older `config/libraryfolders.vdf`. Explicit `DOKA_STEAM_DIR` and `DOKA_DOTA_DIR` support installations outside these conventions.
- Windows registry detection is intentionally absent in the first implementation. Custom Steam client locations need the override if they are outside scanned conventions. macOS/Linux are source-level implementations pending testing there.
- Steam64 conversion uses checked integer subtraction and a u32 bound, avoiding the source JS helper's acceptance of negative and out-of-range account IDs. This is an intentional correctness improvement, not a claim of byte-identical migration.

## Anti-cheat boundary

[Steam's VAC policy](https://help.steampowered.com/en/faqs/view/571A-97DA-70E9-FF74) does not grant a blanket exception to third-party apps or AI advice. The intended implementation consumes GSI through loopback HTTP and draws a separate OS window. It does not inject DLLs, hook rendering, read game memory or automate inputs. That design reduces interference but cannot promise immunity from all game-policy enforcement.
