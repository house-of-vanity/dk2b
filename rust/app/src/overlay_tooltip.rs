//! Native, non-activating tooltip surfaces for the external HUD.
use eframe::egui::{self, RichText};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Attachment {
    Hud,
    Button,
}

/// Work in desktop points, including monitor origins left of or above the primary.
fn placement(
    anchor: egui::Rect,
    natural: egui::Vec2,
    bounds: egui::Rect,
    hud: egui::Rect,
    attachment: Attachment,
) -> (egui::Rect, f32) {
    let hud = if attachment == Attachment::Button {
        anchor
    } else {
        hud
    };
    let hud = egui::Rect::from_min_max(
        hud.min.clamp(bounds.min, bounds.max),
        hud.max.clamp(bounds.min, bounds.max),
    );
    let edge = (hud.width().min(hud.height()) * 0.08).clamp(0., 8.);
    let protected = match attachment {
        Attachment::Hud => hud.shrink(edge),
        Attachment::Button => hud.expand(5.),
    };
    // The card may cross a narrow outer rim of the HUD. Its center and
    // controls stay visible even when the preferred side runs out of room.
    let spaces = [
        egui::Rect::from_min_max(egui::pos2(bounds.left(), protected.bottom()), bounds.max),
        egui::Rect::from_min_max(bounds.min, egui::pos2(bounds.right(), protected.top())),
        egui::Rect::from_min_max(egui::pos2(protected.right(), bounds.top()), bounds.max),
        egui::Rect::from_min_max(bounds.min, egui::pos2(protected.left(), bounds.bottom())),
    ];
    let mut best = (egui::Rect::NOTHING, 0.);
    let mut best_distance = f32::INFINITY;
    let mut best_covers_anchor = true;
    let sides = match attachment {
        Attachment::Hud => [0, 1, 2, 3],
        Attachment::Button => [2, 1, 0, 3],
    };
    for side in sides {
        let space = spaces[side];
        if !space.is_positive() {
            continue;
        }
        let scale = 1.0_f32
            .min(space.width() / natural.x.max(1.))
            .min(space.height() / natural.y.max(1.));
        let size = (natural * scale).min(space.size());
        let desired = match side {
            0 => egui::pos2(anchor.left(), hud.bottom() + 5.),
            1 => egui::pos2(anchor.left(), hud.top() - 5. - size.y),
            2 => egui::pos2(hud.right() + 5., anchor.top()),
            _ => egui::pos2(hud.left() - 5. - size.x, anchor.top()),
        };
        let pos = desired.clamp(space.min, (space.max - size).max(space.min));
        let rect = egui::Rect::from_min_size(pos, size);
        let covers_anchor = rect.intersects(anchor);
        if (side == 0 || attachment == Attachment::Button) && scale == 1. && !covers_anchor {
            return (rect, scale);
        }
        let distance = rect.distance_sq_to_pos(anchor.center());
        if scale > best.1
            || (scale == best.1
                && ((!covers_anchor && best_covers_anchor)
                    || (covers_anchor == best_covers_anchor && distance < best_distance)))
        {
            best = (rect, scale);
            best_distance = distance;
            best_covers_anchor = covers_anchor;
        }
    }
    best
}

pub fn show(
    ctx: &egui::Context,
    anchor: egui::Rect,
    source: egui::Id,
    mut content: impl FnMut(&mut egui::Ui),
) -> Option<egui::Rect> {
    show_card(
        ctx,
        anchor,
        source,
        false,
        196.,
        Attachment::Hud,
        &mut content,
    )
}

/// The same native card surface can own search fields and clickable entity grids.
pub fn interactive(
    ctx: &egui::Context,
    anchor: egui::Rect,
    source: egui::Id,
    content: impl FnMut(&mut egui::Ui),
) -> Option<egui::Rect> {
    show_card(ctx, anchor, source, true, 340., Attachment::Hud, content)
}

pub fn at_button(
    button: &egui::Response,
    source: egui::Id,
    interactive: bool,
    content: impl FnMut(&mut egui::Ui),
) -> Option<egui::Rect> {
    let anchor = button
        .ctx
        .layer_transform_to_global(button.layer_id)
        .map_or(button.rect, |t| t * button.rect);
    let width = if interactive { 250. } else { 196. };
    show_card(
        &button.ctx,
        anchor,
        source,
        interactive,
        width,
        Attachment::Button,
        content,
    )
}

/// A short icon label fits next to its button even when the HUD is scaled up.
pub fn button_label(button: &egui::Response, label: &str) {
    if !button.hovered() {
        return;
    }
    let ctx = &button.ctx;
    let anchor = ctx.layer_transform_to_global(button.layer_id)
        .map_or(button.rect, |t| t * button.rect);
    let width = ctx.fonts_mut(|fonts| {
        fonts.layout_no_wrap(label.to_owned(), egui::FontId::proportional(10.), egui::Color32::WHITE)
            .size().x.ceil() + 12.
    });
    show_card(ctx, anchor, button.id, false, width, Attachment::Button, |ui| {
        ui.label(label);
    });
}

/// Give the first keystroke to the field, including when a native card was
/// initially opened hidden for measurement. Only activate a native child.
pub fn focus_field(ui: &egui::Ui, parent: egui::ViewportId, field: egui::Id, pending: &mut bool) {
    let native = ui.ctx().viewport_id() != parent;
    if *pending && !ui.is_sizing_pass() && (!native || ui.is_visible()) {
        if native {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        ui.memory_mut(|m| m.request_focus(field));
        *pending = false;
    }
}

fn compact_frame(ui: &mut egui::Ui, width: f32, content: impl FnOnce(&mut egui::Ui)) {
    let frame = egui::Frame::new()
        .fill(egui::Color32::from_rgb(16, 23, 32))
        .inner_margin(5.)
        .corner_radius(4);
    frame.show(ui, |ui| {
        ui.set_width((width - frame.total_margin().sum().x).max(1.));
        ui.style_mut().override_font_id = Some(egui::FontId::proportional(10.));
        ui.spacing_mut().item_spacing = egui::vec2(3., 1.);
        ui.spacing_mut().interact_size.y = 14.;
        for font in ui.style_mut().text_styles.values_mut() {
            font.size = 10.;
        }
        content(ui);
    });
}

fn show_card(
    ctx: &egui::Context,
    anchor: egui::Rect,
    source: egui::Id,
    interactive: bool,
    preferred_width: f32,
    attachment: Attachment,
    mut content: impl FnMut(&mut egui::Ui),
) -> Option<egui::Rect> {
    let window = ctx.input(|i| i.viewport().inner_rect);
    let id = egui::ViewportId::from_hash_of((
        "hud_native_tooltip",
        ctx.viewport_id(),
        interactive.then_some(source),
    ));
    if ctx.embed_viewports() || window.is_none() {
        if !interactive {
            let bounds = ctx.content_rect();
            let width = preferred_width.min(bounds.width());
            let area_id = source.with(("hud_hover_card", ctx.viewport_id()));
            let size = ctx
                .memory(|m| m.area_rect(area_id))
                .map_or(egui::vec2(width, 70.), |r| r.size());
            let hud = ctx
                .data(|d| d.get_temp(egui::Id::new(("hud_bounds", ctx.viewport_id()))))
                .unwrap_or(anchor);
            let (rect, _) = placement(anchor, size, bounds, hud, attachment);
            return Some(
                egui::Area::new(area_id)
                    .order(egui::Order::Tooltip)
                    .movable(false)
                    .interactable(false)
                    .fixed_pos(rect.min)
                    .constrain_to(bounds)
                    .show(ctx, |ui| compact_frame(ui, width, &mut content))
                    .response
                    .rect,
            );
        }
        if attachment == Attachment::Button {
            let bounds = ctx.content_rect();
            let area_id = source.with("button_card");
            let frame = egui::Frame::popup(&ctx.style());
            let width = preferred_width.min(bounds.width());
            let size = ctx
                .memory(|m| m.area_rect(area_id))
                .map_or(egui::vec2(width, 70.), |r| r.size());
            let (rect, _) = placement(anchor, size, bounds, anchor, attachment);
            return Some(
                egui::Area::new(area_id)
                    .order(egui::Order::Foreground)
                    .movable(false)
                    .interactable(interactive)
                    .fixed_pos(rect.min)
                    .constrain_to(bounds)
                    .show(ctx, |ui| {
                        frame.show(ui, |ui| {
                            ui.set_width((width - frame.total_margin().sum().x).max(1.));
                            content(ui);
                        })
                    })
                    .response
                    .rect,
            );
        }
        return Some(
            egui::Area::new(source.with("interactive_card"))
                .order(egui::Order::Foreground)
                .movable(false)
                .fixed_pos(anchor.left_bottom() + egui::vec2(0., 3.))
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_width(preferred_width);
                        content(ui);
                    })
                })
                .response
                .rect,
        );
    }
    let window = window.unwrap();
    let origin = window.min;
    let hud_scale = crate::overlay_scale::factor(ctx);
    let desktop_anchor = (anchor * hud_scale).translate(origin.to_vec2());
    let bounds = crate::game_focus::tooltip_bounds(ctx, desktop_anchor);
    if !bounds.is_positive() {
        return None;
    }
    let bounds = if bounds.width().min(bounds.height()) > 10. {
        bounds.shrink(3.)
    } else {
        bounds
    };
    let width = preferred_width.min(bounds.width()).max(12.);
    let key = source.with(("tip_size", ctx.viewport_id()));
    let previous = ctx.data(|d| d.get_temp::<egui::Vec2>(key));
    let estimate = previous.unwrap_or(egui::vec2(width, 80.));
    let (initial, scale) = placement(desktop_anchor, estimate, bounds, window, attachment);
    crate::overlay_scale::configure(ctx, id, scale);
    let measured = ctx.show_viewport_immediate(
        id,
        egui::ViewportBuilder::default()
            .with_title(if interactive {
                crate::game_focus::PICKER_TITLE
            } else {
                "dk2b tooltip"
            })
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_active(interactive)
            .with_taskbar(false)
            .with_mouse_passthrough(!interactive)
            .with_position(initial.min)
            .with_inner_size(initial.size())
            .with_visible(previous.is_some()),
        |tip, _| {
            let panel = egui::Area::new(egui::Id::new("tooltip_content"))
                .fixed_pos(egui::Pos2::ZERO)
                .movable(false)
                .constrain(false)
                .show(tip, |ui| {
                    compact_frame(ui, width, |ui| {
                        if interactive && previous.is_none() {
                            ui.set_invisible();
                        }
                        content(ui);
                    })
                });
            let natural = panel.response.rect.size().ceil();
            let (placed, fitted) = placement(desktop_anchor, natural, bounds, window, attachment);
            if placed.min != initial.min {
                tip.send_viewport_cmd(egui::ViewportCommand::OuterPosition(placed.min));
            }
            if placed.size() != initial.size() {
                tip.send_viewport_cmd(egui::ViewportCommand::InnerSize(placed.size()));
            }
            let visible = (fitted - scale).abs() < 0.001;
            if visible != previous.is_some() {
                tip.send_viewport_cmd(egui::ViewportCommand::Visible(visible));
            }
            natural
        },
    );
    if previous != Some(measured) {
        ctx.data_mut(|d| d.insert_temp(key, measured));
        ctx.request_repaint();
    }
    let (placed, _) = placement(desktop_anchor, measured, bounds, window, attachment);
    Some(placed.translate(-origin.to_vec2()) / hud_scale)
}

pub trait Hover: Sized {
    fn hud_hover(self, text: impl ToString) -> Self;
    fn hud_hover_ui(self, content: impl FnMut(&mut egui::Ui)) -> Self;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beta_cards_stay_five_points_from_the_button_at_game_edges() {
        let bounds = egui::Rect::from_min_size(egui::pos2(-1400., 80.), egui::vec2(1280., 720.));
        for size in [egui::vec2(196., 35.), egui::vec2(250., 110.)] {
            for dx in [0., 400., 1262.] {
                for dy in [0., 300., 704.] {
                    let anchor = egui::Rect::from_min_size(
                        bounds.min + egui::vec2(dx, dy),
                        egui::vec2(18., 16.),
                    );
                    let hud = anchor.expand2(egui::vec2(260., 140.));
                    let (card, scale) = placement(anchor, size, bounds, hud, Attachment::Button);
                    assert_eq!(scale, 1.);
                    assert!(bounds.contains_rect(card));
                    assert!(!card.intersects(anchor));
                    assert!(card.intersects(anchor.expand(5.01)));
                    if dx < 1200. {
                        assert_eq!(card.left(), anchor.right() + 5.);
                    }
                }
            }
        }
    }

    #[test]
    fn measured_cards_fit_all_edges_corners_and_negative_monitor_origins() {
        for origin in [egui::Pos2::ZERO, egui::pos2(-1600., -200.)] {
            let bounds = egui::Rect::from_min_size(origin, egui::vec2(400., 320.));
            for y in [10., 160., 310.] {
                for x in [10., 200., 390.] {
                    let anchor = egui::Rect::from_center_size(
                        origin + egui::vec2(x, y),
                        egui::vec2(18., 18.),
                    );
                    for size in [
                        egui::vec2(196., 80.),
                        egui::vec2(120., 240.),
                        egui::vec2(600., 800.),
                    ] {
                        let (rect, zoom) = placement(anchor, size, bounds, anchor, Attachment::Hud);
                        assert!(bounds.expand(0.01).contains_rect(rect));
                        assert!((rect.size() - size * zoom).length() < 0.01);
                        if size.x <= 196. {
                            assert_eq!(zoom, 1.);
                            assert!(!rect.intersects(anchor), "{rect:?} overlaps {anchor:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn bottom_farm_tooltip_moves_beside_the_hud_and_preserves_its_center() {
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
        let hud =
            egui::Rect::from_min_max(egui::pos2(290., 440.), bounds.max - egui::vec2(220., 0.));
        for source in [
            hud.left_bottom() + egui::vec2(20., -8.),
            hud.center(),
            hud.right_top() + egui::vec2(-8., 8.),
        ] {
            let anchor = egui::Rect::from_center_size(source, egui::vec2(14., 14.));
            for size in [
                egui::vec2(196., 70.),
                egui::vec2(196., 300.),
                egui::vec2(600., 900.),
            ] {
                let (card, zoom) = placement(anchor, size, bounds, hud, Attachment::Hud);
                assert!(bounds.expand(0.01).contains_rect(card));
                assert!(!card.intersect(hud.shrink(8.)).is_positive());
                if size.x == 196. {
                    assert_eq!(zoom, 1.);
                }
                if size.x == 196. && source == hud.left_bottom() + egui::vec2(20., -8.) {
                    assert!(card.right() <= hud.left() + 8.);
                }
            }
        }
    }
}
impl Hover for egui::Response {
    fn hud_hover_ui(self, mut content: impl FnMut(&mut egui::Ui)) -> Self {
        if self.ctx.viewport_id() == egui::ViewportId::ROOT
            && !crate::vulkan_overlay::is_context(&self.ctx)
        {
            return self.on_hover_ui(|ui| content(ui));
        }
        if self.hovered() {
            let anchor = self
                .ctx
                .layer_transform_to_global(self.layer_id)
                .map_or(self.rect, |t| t * self.rect);
            show(&self.ctx, anchor, self.id, content);
        }
        self
    }
    fn hud_hover(self, text: impl ToString) -> Self {
        if self.ctx.viewport_id() == egui::ViewportId::ROOT
            && !crate::vulkan_overlay::is_context(&self.ctx)
        {
            return self.on_hover_text(text.to_string());
        }
        if self.hovered() {
            let anchor = self
                .ctx
                .layer_transform_to_global(self.layer_id)
                .map_or(self.rect, |t| t * self.rect);
            show(&self.ctx, anchor, self.id, |ui| {
                ui.add(egui::Label::new(RichText::new(text.to_string()).size(10.)).wrap());
            });
        }
        self
    }
}
