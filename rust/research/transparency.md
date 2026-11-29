# Windows compositor transparency

The original transparent-viewport/clear-alpha settings and later root alpha
request were insufficient on the observed Windows/OpenGL setup: panel alpha
still blended against a black native backing. The root GL alpha request alone
was therefore not a verified fix.

Windows now uses WS_EX_LAYERED + SetLayeredWindowAttributes(LWA_ALPHA) on the
app's own overlay HWND. Lookup is restricted to EnumThreadWindows on the current
UI thread and the exact title `dk2b overlay`. Existing extended styles, including
click-through, are preserved. The small unsafe FFI boundary is confined to
native_overlay.rs, with lifetime/ownership SAFETY comments. No game process,
window procedure, rendering hook or memory is touched.

On Windows HUD paint is opaque and the OS composites the whole widget once;
text/icons fade along with the background. The slider is named widget transparency
and capped at 80% so the overlay cannot become impossible to find. Legacy near-zero
background-opacity preferences migrate to a readable native opacity. macOS/Linux
retain background paint alpha pending native testing there.

Verified 2026-11-28 with an isolated yellow/blue checkerboard native window behind
the HUD. The checkerboard visibly continues through the new HUD, while the old
running overlay remains opaque elsewhere on the same captured desktop. The
`--ui-proof` development mode makes this reproducible without starting Dota.

Primary implementation references: the local pinned winit Windows window code,
and Microsoft Win32 WS_EX_LAYERED/SetLayeredWindowAttributes APIs. The alternative
wgpu HWND path was rejected because the pinned DX12 backend reports only opaque
alpha for ordinary HWND surfaces; replacing the renderer alone is not a fix.
