# Ravenswatch Buddy on Steam Deck

Install dk2b-ravenswatch (which depends on dk2b-buddy).
In Desktop Mode, start Steam and run buddy-add-to-steam as the logged-in
Steam user. On SteamOS registration is also attempted on desktop login.
Switch to Gaming Mode and open Ravenswatch Buddy (Steam Deck) under Non-Steam.

If multiple Steam accounts exist, the native Steam UI must select the active
account: right-click the dedicated desktop entry then select Add to Steam,
or choose Steam > Add a Game > Add a Non-Steam Game.
The helper never edits shortcuts.vdf or game launch options. Existing shortcuts
are preserved. An unconfirmed request is not repeated automatically; use the
Steam UI if the shortcut is missing.

For optional in-game integration, set Ravenswatch's launch options to
/usr/bin/buddy play -- %command% if compatible with your existing options.
No launch options are changed at installation time.
