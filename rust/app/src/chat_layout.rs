//! A chat line can contain ordinary wrapping text and indivisible icon-and-name cells.
use crate::entities::{Catalog, Entity};
use eframe::egui::{self, text::LayoutJob};
use std::sync::Arc;

pub(crate) struct TextRun {
    pub origin: egui::Pos2,
    pub galley: Arc<egui::Galley>,
}

pub(crate) struct EntityCell {
    pub entity: Entity,
    pub bounds: egui::Rect,
    pub image: egui::Rect,
    pub label: TextRun,
}

#[derive(Default)]
pub(crate) struct MessageLayout {
    pub size: egui::Vec2,
    pub runs: Vec<TextRun>,
    pub cells: Vec<EntityCell>,
}

struct Lines<'a> {
    ui: &'a egui::Ui,
    width: f32,
    height: f32,
    cursor: egui::Pos2,
    layout: MessageLayout,
}

impl MessageLayout {
    pub fn new(
        ui: &egui::Ui,
        text: &str,
        catalog: Option<&Catalog>,
        width: f32,
        normal: egui::TextFormat,
        emphasis: egui::TextFormat,
    ) -> Self {
        let height = ui.fonts_mut(|fonts| {
            fonts
                .row_height(&normal.font_id)
                .max(fonts.row_height(&emphasis.font_id))
        });
        let mut lines = Lines {
            ui,
            width,
            height,
            cursor: egui::Pos2::ZERO,
            layout: Self::default(),
        };
        // Resolve names in the displayed text. Markdown may emphasize just one word
        // of a multiword item and its markers must never split the item into two cells.
        let mut visible = String::with_capacity(text.len());
        let mut spans = Vec::new();
        for (index, part) in text.split("**").enumerate() {
            if !part.is_empty() {
                visible.push_str(part);
                spans.push((
                    visible.len(),
                    if index % 2 == 0 { &normal } else { &emphasis },
                ));
            }
        }
        let mut mentions = catalog
            .map(|c| c.mentions(&visible))
            .unwrap_or_default()
            .into_iter()
            .peekable();
        let mut cursor = 0;
        while cursor < visible.len() {
            let span = spans.partition_point(|(end, _)| *end <= cursor);
            let (end, format) = spans[span];
            if let Some(mention) = mentions.next_if(|m| m.start == cursor) {
                let tail = &visible[mention.end..];
                // Keep a closing comma/period with a cell when moving it to the next line.
                let suffix = tail.trim_start_matches([',', '.', ':', ';', '!', '?', ')', ']', '…']);
                let punctuation = &tail[..tail.len() - suffix.len()];
                let next = spans.partition_point(|(end, _)| *end <= mention.end);
                let following_style = spans.get(next).map_or(&normal, |(_, style)| *style);
                lines.entity(
                    &visible[cursor..mention.end],
                    mention.entity,
                    &emphasis,
                    punctuation,
                    following_style,
                );
                cursor = mention.end;
            } else {
                let end = mentions.peek().map_or(end, |m| end.min(m.start));
                lines.plain(&visible[cursor..end], format);
                cursor = end;
            }
        }
        lines.layout.size.y = lines.cursor.y + height;
        lines.layout
    }
}

impl Lines<'_> {
    fn text(
        &self,
        text: &str,
        style: &egui::TextFormat,
        indent: f32,
        wrapping: egui::text::TextWrapping,
    ) -> Arc<egui::Galley> {
        let mut job = LayoutJob {
            wrap: wrapping,
            first_row_min_height: self.height,
            ..Default::default()
        };
        let mut style = style.clone();
        style.line_height = Some(self.height);
        job.append(text, indent, style);
        self.ui.fonts_mut(|fonts| fonts.layout_job(job))
    }

    fn plain(&mut self, text: &str, style: &egui::TextFormat) {
        if text.is_empty() {
            return;
        }
        // egui lays out all ordinary prose in this run, including explicit newlines and
        // long words. Only its first row starts after the preceding inline cell.
        let origin = egui::pos2(0.0, self.cursor.y);
        let galley = self.text(
            text,
            style,
            self.cursor.x,
            egui::text::TextWrapping::wrap_at_width(self.width),
        );
        if let Some(last) = galley.rows.last() {
            self.cursor = egui::pos2(last.rect().right(), origin.y + last.pos.y);
        }
        self.layout.size.x = self.layout.size.x.max(galley.rect.right().min(self.width));
        self.layout.runs.push(TextRun { origin, galley });
    }

    fn entity(
        &mut self,
        label: &str,
        entity: Entity,
        style: &egui::TextFormat,
        punctuation: &str,
        following_style: &egui::TextFormat,
    ) {
        let image_width = (style.font_id.size * 1.25).min(self.width * 0.3);
        let gap = (style.font_id.size * 0.16).min(self.width * 0.05);
        let image_height = (image_width * 0.78).min(self.height);
        let suffix_width = if punctuation.is_empty() {
            0.0
        } else {
            self.text(punctuation, following_style, 0.0, Default::default())
                .size()
                .x
                .min(self.width * 0.2)
        };
        let max_label_width = (self.width - image_width - gap - suffix_width).max(0.0);
        let galley = self.text(
            label,
            style,
            0.0,
            egui::text::TextWrapping::truncate_at_width(max_label_width),
        );
        let cell_width = image_width + gap + galley.size().x.min(max_label_width);
        if self.cursor.x > 0.0 && self.cursor.x + cell_width + suffix_width > self.width {
            self.cursor.x = 0.0;
            self.cursor.y += self.height;
        }
        let bounds = egui::Rect::from_min_size(self.cursor, egui::vec2(cell_width, self.height));
        let image = egui::Rect::from_center_size(
            egui::pos2(bounds.left() + image_width * 0.5, bounds.center().y),
            egui::vec2(image_width, image_height),
        );
        let origin = egui::pos2(image.right() + gap, bounds.top());
        self.layout.cells.push(EntityCell {
            entity,
            bounds,
            image,
            label: TextRun { origin, galley },
        });
        self.cursor.x = bounds.right();
        self.layout.size.x = self.layout.size.x.max(bounds.right());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlong_entity_crossing_markdown_keeps_its_identity_in_one_cell() {
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let normal = egui::TextFormat::default();
                let width = 54.0;
                let layout = MessageLayout::new(
                    ui,
                    "Buy **Black** King **Bar**, then leave.",
                    Some(Catalog::builtin()),
                    width,
                    normal.clone(),
                    normal,
                );
                assert_eq!(layout.cells.len(), 1);
                let cell = &layout.cells[0];
                assert_eq!(cell.entity.name, "black_king_bar");
                assert_eq!(cell.label.galley.job.text, "Black King Bar");
                assert_eq!(cell.label.galley.rows.len(), 1);
                assert!(cell.label.galley.elided);
                assert!(cell.bounds.left() == 0.0 && cell.bounds.right() <= width);
                assert!(cell.bounds.contains_rect(cell.image));
                assert!(cell.bounds.contains(cell.label.origin));
                assert!(layout.size.x <= width);
            });
        });
    }
}
