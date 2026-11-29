//! Bundled fallback covers Japanese on every supported OS, including offline installs.
use eframe::egui;

pub fn append(fonts: &mut egui::FontDefinitions) {
    const NAME: &str = "noto_sans_jp";
    fonts.font_data.insert(
        NAME.into(),
        egui::FontData::from_static(include_bytes!(
            "../../assets/noto-sans-jp/NotoSansJP-Regular.otf"
        ))
        .into(),
    );
    for family in fonts.families.values_mut() {
        if !family.iter().any(|name| name == NAME) {
            family.push(NAME.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn japanese_glyphs_exist_in_all_families() {
        let ctx = egui::Context::default();
        let mut fonts = egui::FontDefinitions::default();
        append(&mut fonts);
        ctx.set_fonts(fonts);
        let _ = ctx.run(Default::default(), |ctx| {
            ctx.fonts_mut(|f| {
                for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                    let font = egui::FontId::new(14., family);
                    for c in "日本語アイテムおすすめ接続戦闘".chars() {
                        assert!(f.has_glyph(&font, c), "Missing glyph {c}");
                    }
                }
            });
        });
    }
}
