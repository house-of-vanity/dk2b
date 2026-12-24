# Plugin desktop UI contract

Buddy owns the window and display fit (including Gamescope native DPI), game picker, General/settings entry, shared connections footer and overlay renderer selection. Hosted plugins must not independently resize or change the root viewport scale. Standalone plugin applications may keep their own scale and window policy.

Use the optional `buddy_widgets::shell` defaults for a familiar desktop: 42-point crown, 244-point two-tab group, 36-point tool targets, and 232–284-point library sidebar. The game switcher/settings should remain at the same top-right anchor regardless of plugin. Custom games may use a different main layout or tabs; do not make a game pretend to be Dota or Ravenswatch.

A plugin supplies its own theme, display font, game controls, metrics, history/detail composition, and HUD content. The host restores its base style before applying the next theme; fonts are registered under unique names. Use semantic colors for state (e.g. victory, defeat, cooldown, mana), not the game palette. Keep dense metrics and input text in legible UI fonts. Ship license notices with each distribution format for any bundled fonts/artwork.

When introducing a plugin, extend the cross-plugin test in `buddy/src/platform/tests.rs`: test settings, switching and common anchors at 640×480, 720×412 and 1400×950, and check its interactive controls at minimum size and supported languages. The two-pixel logical anchor tolerance applies to the shared controls, not to the plugin's content. No independent networking, renderer or Settings implementation is required just to provide a custom theme.

The read-only `Plugin UI contract` CI runs on relevant pull requests and main pushes, without publishing packages. Both the UI check and releases consume `buddy/ravenswatch-revision.txt`; push the fork revision first when updating it.
