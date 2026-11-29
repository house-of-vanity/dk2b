use crate::{
    app::{Icons, Inbox, Lang, MINT},
    entities::Catalog,
};
use egui::{Color32, Ui};
use std::{
    hash::{Hash, Hasher},
    sync::Arc,
};

/// Desktop paragraph layout preserves wrapping, Markdown emphasis and inline icons.
pub fn show(
    ui: &mut Ui,
    text: &str,
    catalog: &Catalog,
    icons: &mut Icons,
    inbox: &Inbox,
    _lang: Lang,
) {
    let normal = egui::TextFormat {
        font_id: egui::TextStyle::Body.resolve(ui.style()),
        color: ui.visuals().text_color(),
        ..Default::default()
    };
    let mut emphasis = normal.clone();
    emphasis.color = MINT;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hash);
    ui.available_width().to_bits().hash(&mut hash);
    ui.ctx().pixels_per_point().to_bits().hash(&mut hash);
    normal.hash(&mut hash);
    let key = hash.finish();
    let paragraph = match icons
        .paragraphs
        .get(&key)
        .filter(|(source, _)| source == text)
    {
        Some((_, layout)) => layout.clone(),
        None => {
            let layout = Arc::new(crate::chat_layout::MessageLayout::new(
                ui,
                text,
                Some(catalog),
                ui.available_width().max(1.),
                normal,
                emphasis,
            ));
            if icons.paragraphs.len() >= 128 {
                icons.paragraphs.clear();
            }
            icons
                .paragraphs
                .insert(key, (text.to_owned(), layout.clone()));
            layout
        }
    };
    let (rect, owner) = ui.allocate_exact_size(paragraph.size, egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    for run in &paragraph.runs {
        ui.painter().galley(
            rect.min + run.origin.to_vec2(),
            run.galley.clone(),
            Color32::WHITE,
        );
    }
    icons.inbox = inbox.clone();
    for (index, cell) in paragraph.cells.iter().enumerate() {
        let bounds = cell.bounds.translate(rect.min.to_vec2());
        let image = cell.image.translate(rect.min.to_vec2());
        let color = match cell.entity.kind.as_str() {
            "heroes" => Color32::from_rgb(178, 153, 239),
            "abilities" => Color32::from_rgb(115, 184, 255),
            _ => MINT,
        };
        if let Some(texture) = icons.get(ui.ctx(), &cell.entity.kind, &cell.entity.name) {
            ui.painter().image(
                texture.id(),
                image,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            ui.painter()
                .rect_filled(image, 2., color.gamma_multiply(0.25));
        }
        ui.painter().galley_with_override_text_color(
            rect.min + cell.label.origin.to_vec2(),
            cell.label.galley.clone(),
            color,
        );
        let response = ui.interact(bounds, owner.id.with(index), egui::Sense::hover());
        if response.hovered() {
            ui.painter().hline(
                bounds.x_range(),
                bounds.bottom(),
                egui::Stroke::new(1.0_f32, color),
            );
        }
        response.on_hover_ui(|ui| {
            crate::entity_tooltip::show(ui, icons, catalog, &cell.entity);
        });
    }
}
