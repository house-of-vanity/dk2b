# Hover retention and match-review layout

Entity tooltips used to be called only while the entire answer was hovered and the pointer resolved to the entity text. The popup could cover that text, dropping the parent hover and removing itself, then reappearing on the next frame. Every visible entity now registers a stable response every frame and calls the tooltip API regardless of parent hover. Cards include an interactive reference control so egui retains them when the pointer moves onto the card and nested property explanations.

Saved matches no longer sits inside one vertical page scroll. A virtualized recording sidebar, selected-match details and conversation have separate bounded panes. At narrow widths, details use the compact hero HUD, leaving height for the conversation. The composer remains below the chat viewport. Reading width is capped by the actual available column width, never expanded to 1000px. A minimum scroll viewport height prevents compact overlay chats shrinking into the remaining 100px; the overlay window can measure that height and grow. Reading height adapts to monitor space and collapsed/full HUD mode.

Regression tests move the pointer from entity text onto the resulting card for several frames, for both ROOT and a separate 360px overlay viewport. A narrow 320px conversation test checks wrapping, column bounds and a reserved 360px reading height even when the initial viewport is only 180px tall.

Hero primary attributes use distinct heart/wind/brain/scales glyphs and red/green/blue/purple colors. Melee uses a gold sword and ranged a blue crosshair. Unknown property icons and backgrounds are omitted for all entity kinds, reserving empty fixed slots so known properties do not move.

34 unit tests and strict Clippy pass with these changes. The native application still needs real-user interaction feedback for OS-specific issues beyond the headless viewport tests.

## Single-card ownership and icon alignment

Entity references now use one active-card controller per viewport, shared between HUD and chat. Hovering a new entity replaces the existing card; the popup is drawn once after viewport content. Pointer travel and card hover retain it, while vanished/scrolled sources close it. Wrapped entity hit areas are cached per text row, avoiding large rectangles over neighboring names. Regression tests cover the exact Lion-to-Dragon-Lance replacement and continued hover on ROOT and overlay viewports.

Header flags use a deterministic semantic order and identical 24px slots. Glyph ink bounds, rather than font ascent/descent, are centered inside each slot. A font-loaded test verifies the visible centers of different glyphs. 36 unit tests and strict Clippy pass.
