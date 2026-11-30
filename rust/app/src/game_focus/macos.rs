use super::{Foreground, OVERLAY_TITLE};
use eframe::egui::{self, Rect};
use objc2::{
    MainThreadMarker,
    rc::{Retained, autoreleasepool},
};
use objc2_app_kit::{NSApplication, NSRunningApplication, NSWorkspace};
use objc2_core_foundation::{
    CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGRect,
};
use objc2_core_graphics::{
    CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGNullWindowID, kCGWindowBounds, kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerPID,
};
use std::cell::RefCell;

struct Game {
    app: Retained<NSRunningApplication>,
    rect: Rect,
}

// The UI thread samples AppKit and places the viewport from that same sample.
thread_local! { static LAST: RefCell<Option<Game>> = const { RefCell::new(None) }; }
pub(super) fn game_rect() -> Option<Rect> {
    LAST.with_borrow(|game| game.as_ref().map(|g| g.rect))
}

type Window = CFDictionary<CFString, CFType>;
fn number(window: &Window, key: &CFString) -> Option<i32> {
    window.get(key)?.downcast_ref::<CFNumber>()?.as_i32()
}

fn bounds(window: &Window) -> Option<Rect> {
    // SAFETY: this immutable dictionary key is exported by CoreGraphics.
    let value = window.get(unsafe { kCGWindowBounds })?;
    let dict = value.downcast_ref::<CFDictionary>()?;
    let mut rect = CGRect::default();
    // SAFETY: the window server supplies a CGRect dictionary and out points to
    // a valid local CGRect. Only a successful conversion is used.
    if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(dict), &mut rect) } {
        return None;
    }
    // Quartz screen coordinates are already global, top-left-origin points,
    // including on Retina and on displays above/to the left of the primary.
    let rect = Rect::from_min_size(
        egui::pos2(rect.origin.x as f32, rect.origin.y as f32),
        egui::vec2(rect.size.width as f32, rect.size.height as f32),
    );
    (rect.is_finite() && rect.is_positive()).then_some(rect)
}

/// A minimized game can still own the menu bar. Its real window must be on the
/// current Space. When the HUD has key focus, check the window underneath it.
fn visible_game(pid: i32, overlay: Option<i32>) -> Option<Rect> {
    let entries = CGWindowListCopyWindowInfo(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        kCGNullWindowID,
    )?;
    // SAFETY: CoreGraphics specifies an array of window dictionaries with
    // CFString keys and CoreFoundation values, ordered from front to back.
    let entries = unsafe { CFRetained::cast_unchecked::<CFArray<Window>>(entries) };
    // SAFETY: these immutable string constants are exported by CoreGraphics.
    let (owner, layer, id) = unsafe { (kCGWindowOwnerPID, kCGWindowLayer, kCGWindowNumber) };
    let mut windows = entries.iter();
    if let Some(hud) = overlay {
        let window = windows.find(|w| number(w, id) == Some(hud))?;
        let center = bounds(&window)?.center();
        for window in windows.filter(|w| number(w, layer) == Some(0)) {
            let rect = bounds(&window)?;
            if rect.contains(center) {
                return (number(&window, owner) == Some(pid)).then_some(rect);
            }
        }
        return None;
    }
    windows
        .filter(|w| number(w, owner) == Some(pid) && number(w, layer) == Some(0))
        .filter_map(|w| bounds(&w))
        .max_by(|a, b| a.area().total_cmp(&b.area()))
}

fn is_dota(app: &NSRunningApplication) -> bool {
    if let Some(bundle) = app.bundleIdentifier() {
        return bundle.to_string() == "com.valvesoftware.dota2";
    }
    // Some Launch Services records omit the bundle identifier.
    app.executableURL()
        .and_then(|url| url.path())
        .is_some_and(|path| {
            std::path::Path::new(&path.to_string()).ends_with("dota2.app/Contents/MacOS/dota2")
        })
}

fn sample(last: &mut Option<Game>) -> Foreground {
    let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
        return Foreground::Unknown;
    };
    if app.isHidden() || app.isTerminated() {
        return Foreground::Other;
    }
    let pid = app.processIdentifier();
    if pid <= 0 {
        return Foreground::Unknown;
    }
    if u32::try_from(pid).ok() == Some(std::process::id()) {
        let Some(thread) = MainThreadMarker::new() else {
            return Foreground::Unknown;
        };
        let Some(window) = NSApplication::sharedApplication(thread).keyWindow() else {
            return Foreground::Unknown;
        };
        if !window.isVisible()
            || window.isMiniaturized()
            || !matches!(
                window.title().to_string().as_str(),
                OVERLAY_TITLE | super::PICKER_TITLE
            )
        {
            return Foreground::Other;
        }
        let Some(game) = last.as_mut() else {
            return Foreground::Unknown;
        };
        if game.app.isHidden() || game.app.isTerminated() {
            return Foreground::Other;
        }
        let Ok(hud) = i32::try_from(window.windowNumber()) else {
            return Foreground::Unknown;
        };
        let Some(rect) = visible_game(game.app.processIdentifier(), Some(hud)) else {
            return Foreground::Other;
        };
        game.rect = rect;
        return Foreground::Overlay;
    }
    if is_dota(&app)
        && let Some(rect) = visible_game(pid, None)
    {
        *last = Some(Game { app, rect });
        return Foreground::Dota;
    }
    Foreground::Other
}

pub(super) fn foreground() -> Foreground {
    autoreleasepool(|_| {
        LAST.with_borrow_mut(|last| {
            let front = sample(last);
            if !matches!(front, Foreground::Dota | Foreground::Overlay) {
                *last = None;
            }
            front
        })
    })
}
