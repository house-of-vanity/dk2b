//! Shared application identity for desktop launchers, windows and the tray.
pub const APP_ID: &str = "cy.hexor.dk2b";

pub fn desktop_title() -> &'static str {
    if std::env::var_os("DOKA_UI_PREVIEW").is_some() {
        concat!("dk2b v", env!("CARGO_PKG_VERSION"), " — TEST PREVIEW")
    } else {
        concat!("dk2b v", env!("CARGO_PKG_VERSION"))
    }
}

pub fn rgba(size: u32) -> image::RgbaImage {
    let image = image::load_from_memory(include_bytes!("../../../packaging/assets/dk2b.png"))
        .expect("checked-in application icon must decode")
        .into_rgba8();
    image::imageops::resize(&image, size, size, image::imageops::FilterType::Lanczos3)
}

pub fn window_icon() -> eframe::egui::IconData {
    let image = rgba(256);
    eframe::egui::IconData {
        rgba: image.into_raw(),
        width: 256,
        height: 256,
    }
}

#[cfg(windows)]
#[allow(unsafe_code)] // The UTF-16 identifier is owned and NUL-terminated for this call.
pub fn set_windows_identity() {
    let id: Vec<u16> = APP_ID.encode_utf16().chain(Some(0)).collect();
    let result = unsafe {
        windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(id.as_ptr())
    };
    if result < 0 {
        eprintln!("dk2b: cannot set desktop application identity: {result:#x}");
    }
}
