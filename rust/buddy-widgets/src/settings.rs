//! Shared settings design primitives. Game plugins may reuse these without
//! adopting another game's art, layout or business logic.
use egui::{self, Align, Button, Color32, Frame, Layout, RichText, Stroke, Ui, vec2};
pub const ACCENT: Color32 = Color32::from_rgb(143, 224, 188);
pub const GOLD: Color32 = Color32::from_rgb(235, 193, 118);
pub const ROW: f32 = 24.;
pub const ACTION: f32 = 24.;

pub fn card_frame() -> Frame {
    Frame::new()
        .fill(Color32::from_rgb(39, 33, 32))
        .stroke(Stroke::new(1_f32, Color32::from_rgb(96, 75, 62)))
        .corner_radius(7)
        .inner_margin(9)
}
pub fn card<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(5., 4.);
        body(ui)
    })
}
pub fn title(ui: &mut Ui, icon: &str, title: &str) -> egui::Response {
    ui.colored_label(ACCENT, RichText::new(icon).size(15.));
    ui.label(RichText::new(title).strong().size(15.))
}
pub fn heading(ui: &mut Ui, icon: &str, text: &str) {
    ui.horizontal(|ui| {
        title(ui, icon, text);
    });
    ui.separator();
}
pub fn property<R>(
    ui: &mut Ui,
    name: &str,
    content: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    ui.horizontal(|ui| {
        let width = (ui.available_width() * 0.34).clamp(82., 116.);
        ui.allocate_ui_with_layout(
            vec2(width, ROW),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(width);
                ui.add(
                    egui::Label::new(
                        RichText::new(name)
                            .small()
                            .color(ui.visuals().weak_text_color()),
                    )
                    .truncate(),
                )
                .on_hover_text(name);
            },
        );
        content(ui)
    })
}
pub fn icon_action(ui: &mut Ui, icon: &str, hint: &str, enabled: bool) -> egui::Response {
    let r = ui
        .add_enabled_ui(enabled, |ui| {
            ui.add_sized(
                [ACTION, ROW],
                Button::new(RichText::new(icon).size(15.)).frame(false),
            )
        })
        .inner;
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, hint));
    if enabled {
        r.on_hover_text(hint)
    } else {
        r.on_disabled_hover_text(hint)
    }
}
/// One compact, consistent place for non-routine status/error/help text.
pub fn notice(ui: &mut Ui, icon: &str, text: &str, color: Color32) {
    if text.is_empty() {
        return;
    }
    Frame::new()
        .fill(color.gamma_multiply(0.08))
        .corner_radius(4)
        .inner_margin(4)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(color, icon);
                ui.add(egui::Label::new(RichText::new(text).small().color(color)).truncate())
                    .on_hover_text(text);
            });
        });
}
