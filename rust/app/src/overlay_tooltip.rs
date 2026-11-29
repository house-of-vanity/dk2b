//! Native, non-activating tooltip surfaces for the external HUD.
use eframe::egui::{self, RichText};

pub fn show(ctx: &egui::Context, anchor: egui::Rect, mut content: impl FnMut(&mut egui::Ui)) {
    let origin = ctx.input(|i| i.viewport().inner_rect.map(|r| r.min));
    let Some(origin) = origin else {
        return;
    };
    // Position in desktop points; the tooltip has its own native clipping boundary.
    let position = origin + egui::vec2(anchor.left(), anchor.bottom() + 5.);
    let id = egui::ViewportId::from_hash_of(("hud_native_tooltip", ctx.viewport_id()));
    ctx.show_viewport_immediate(
        id,
        egui::ViewportBuilder::default()
            .with_title("dk2b tooltip")
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_active(false)
            .with_taskbar(false)
            .with_mouse_passthrough(true)
            .with_position(position)
            .with_inner_size([196., 80.]),
        |tip, _| {
            let panel = egui::Area::new(egui::Id::new("tooltip_content"))
                .fixed_pos(egui::Pos2::ZERO)
                .show(tip, |ui| {
                    egui::Frame::new()
                        .fill(egui::Color32::from_rgb(16, 23, 32))
                        .inner_margin(5.)
                        .corner_radius(4)
                        .show(ui, |ui| {
                            ui.set_width(186.);
                            ui.style_mut().override_font_id = Some(egui::FontId::proportional(10.));
                            ui.spacing_mut().item_spacing = egui::vec2(3., 2.);
                            for font in ui.style_mut().text_styles.values_mut() {
                                font.size = 10.;
                            }
                            content(ui);
                        })
                });
            tip.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                196.,
                panel.response.rect.height(),
            )));
        },
    );
}

pub trait Hover: Sized {
    fn hud_hover(self, text: impl ToString) -> Self;
    fn hud_hover_ui(self, content: impl FnMut(&mut egui::Ui)) -> Self;
}
impl Hover for egui::Response {
    fn hud_hover_ui(self, mut content: impl FnMut(&mut egui::Ui)) -> Self {
        if self.ctx.viewport_id() == egui::ViewportId::ROOT {
            return self.on_hover_ui(|ui| content(ui));
        }
        if self.hovered() {
            let anchor = self
                .ctx
                .layer_transform_to_global(self.layer_id)
                .map_or(self.rect, |t| t * self.rect);
            show(&self.ctx, anchor, content);
        }
        self
    }
    fn hud_hover(self, text: impl ToString) -> Self {
        if self.ctx.viewport_id() == egui::ViewportId::ROOT {
            return self.on_hover_text(text.to_string());
        }
        if self.hovered() {
            let anchor = self
                .ctx
                .layer_transform_to_global(self.layer_id)
                .map_or(self.rect, |t| t * self.rect);
            show(&self.ctx, anchor, |ui| {
                ui.add(egui::Label::new(RichText::new(text.to_string()).size(10.)).wrap());
            });
        }
        self
    }
}
