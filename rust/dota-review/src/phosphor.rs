//! Official Phosphor regular font, MIT licensed. Pinned source: assets/phosphor/metadata.json.
use egui;
pub fn install(fonts: &mut egui::FontDefinitions) {
    fonts.font_data.insert(
        "phosphor".into(),
        egui::FontData::from_static(include_bytes!("../../app/assets/phosphor/Phosphor.ttf"))
            .into(),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .push("phosphor".into());
}
pub fn glyph(name: &str) -> &'static str {
    match name {
        "desktop" => "\u{e560}",
        "coins" => "\u{e78e}",
        "drop" => "\u{e210}",
        "timer" => "\u{e492}",
        "lightning" => "\u{e2de}",
        "heart" => "\u{e2a8}",
        "sword" => "\u{e5ba}",
        "skull" => "\u{e916}",
        "shield" => "\u{e40a}",
        "crosshair" => "\u{e1d6}",
        "wind" => "\u{e5d2}",
        "arrow-up" => "\u{e08e}",
        "gear" => "\u{e270}",
        "chat-circle" => "\u{e168}",
        "clock-counter-clockwise" => "\u{e1a0}",
        "sign-out" => "\u{e42a}",
        "arrow-clockwise" => "\u{e036}",
        "arrow-counter-clockwise" => "\u{e038}",
        "trash" => "\u{e4a6}",
        "x" => "\u{e4f6}",
        "minus" => "\u{e32a}",
        "arrows-out" => "\u{e0a2}",
        "arrows-in" => "\u{e09a}",
        "target" => "\u{e47c}",
        "brain" => "\u{e74e}",
        "person-simple-run" => "\u{e730}",
        "magic-wand" => "\u{e6b6}",
        "hand" => "\u{e298}",
        "cursor-click" => "\u{e7c8}",
        "copy" => "\u{e1ca}",
        "eye-slash" => "\u{e224}",
        "game-controller" => "\u{e26e}",
        "user-plus" => "\u{e4d0}",
        "magnifying-glass" => "\u{e30c}",
        "dots-three" => "\u{e1fe}",
        "floppy-disk" => "\u{e248}",
        "warning" => "\u{e4e0}",
        "code" => "\u{e1bc}",
        "caret-down" => "\u{e136}",
        "warning-circle" => "\u{e4e2}",
        "plug" => "\u{e946}",
        "eye" => "\u{e220}",
        "users" => "\u{e4d6}",
        "scales" => "\u{e750}",
        "fire" => "\u{e242}",
        "hourglass" => "\u{e2b2}",
        "castle-turret" => "\u{e9d0}",
        "circle" => "\u{e18a}",
        "check" => "\u{e182}",
        "database" => "\u{e1de}",
        "book-open" => "\u{e0e6}",
        "sparkle" => "\u{e6a2}",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_font_loads_and_renders() {
        let ctx = egui::Context::default();
        let mut fonts = egui::FontDefinitions::default();
        install(&mut fonts);
        ctx.set_fonts(fonts);
        let output = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label(format!(
                    "{} {} {}",
                    glyph("coins"),
                    glyph("shield"),
                    glyph("gear")
                ));
            });
        });
        assert!(!output.shapes.is_empty());
    }
}
