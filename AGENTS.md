# dk2b interface guidelines

Apply these rules to the desktop window and the in-game overlay.

- Adapt the layout to the available width. Keep controls reachable at the minimum supported size and allow space for both English and Russian labels.
- Give immediate feedback when a control is used. Run slow operations off the UI thread so the interface stays interactive while they finish.
- Open temporary controls, such as the transparency slider, in an anchored popup or popover. Opening or dismissing it must preserve the position of the control that opened it and the surrounding content.
- Show brief confirmations and errors in a toast. Give persistent or changing status, such as a countdown or connection state, a reserved space sized for its expected values.
- Keep controls and scroll positions stable during background updates. Change layout dimensions when the user resizes the window, explicitly expands content, or selects a view that needs a different layout. Check those transitions at narrow and wide window sizes.

- For hosted game UI work, follow [the plugin desktop UI contract](docs/plugin-ui.md). Preserve the shared navigation and root scale, while allowing each game a distinct theme and content layout.
