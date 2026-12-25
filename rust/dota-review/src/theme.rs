use egui::{self, Align, Color32, Frame, Layout, Stroke, Ui};
// Dota's visual identity is separate from semantic status colors and from
// the shared Buddy host. Use the same library/header geometry as Ravenswatch.
pub const CANVAS: Color32 = Color32::from_rgb(20, 19, 20);
pub const INK: Color32 = Color32::from_rgb(29, 24, 24);
pub const SURFACE: Color32 = Color32::from_rgb(39, 32, 32);
pub const EDGE: Color32 = Color32::from_rgb(101, 75, 58);
pub const GOLD: Color32 = Color32::from_rgb(233, 190, 129);
pub const PAPER: Color32 = Color32::from_rgb(240, 223, 199);
pub const CRIMSON: Color32 = Color32::from_rgb(92, 40, 35);
pub const MINT: Color32 = Color32::from_rgb(143, 224, 188);
pub const TITLE_FAMILY: &str = "Dota Chronicle";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverviewColumn {
    Stats,
    Recommendations,
    Map,
    MapWithLog,
}

/// Keep the square map and a minimum readable stats column. On wide
/// windows the recommendation log gets its own compact right column;
/// on narrow windows its anchored popover preserves the two-column layout.
pub fn overview_columns(ui: &mut Ui, live: bool, mut render: impl FnMut(&mut Ui, OverviewColumn)) {
    let area = ui.available_rect_before_wrap();
    let width = area.width();
    let height = area.height();
    let gap = ui.spacing().item_spacing.x;
    let reserve = if live { 335. } else { 245. };
    let log = if width >= 1000. {
        (width * 0.17).clamp(174., 230.)
    } else {
        0.
    };
    let between = if log > 0. { 2. * gap } else { gap };
    let right = (height - reserve)
        .max(280.)
        .min(width - 490. - log - between);
    let left = width - right - log - between;
    #[cfg(any(test, debug_assertions, feature = "test-probes"))]
    ui.data_mut(|d| {
        d.insert_temp(
            egui::Id::new("overview-log-column"),
            (log > 0.).then(|| {
                egui::Rect::from_min_size(
                    area.min + egui::vec2(left + right + 2. * gap, 0.),
                    egui::vec2(log, height),
                )
            }),
        )
    });
    let mut measured = egui::Rect::from_min_size(area.min, egui::vec2(width, 0.));
    let mut columns = vec![(0., left, OverviewColumn::Stats)];
    if log > 0. {
        columns.push((left + gap, right, OverviewColumn::Map));
        columns.push((
            left + gap + right + gap,
            log,
            OverviewColumn::Recommendations,
        ));
    } else {
        columns.push((left + gap, right, OverviewColumn::MapWithLog));
    }
    for (x, w, kind) in columns {
        let rect = egui::Rect::from_min_size(area.min + egui::vec2(x, 0.), egui::vec2(w, height));
        let mut column = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("overview-column", kind))
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );
        column.set_width(w);
        column.set_max_width(w);
        render(&mut column, kind);
        measured = measured.union(column.min_rect());
    }
    ui.advance_cursor_after_rect(measured);
}
pub fn display(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(TITLE_FAMILY.into()))
}

pub fn add_display_font(fonts: &mut egui::FontDefinitions) {
    const NAME: &str = "cormorant_sc_semibold";
    fonts.font_data.insert(
        NAME.into(),
        egui::FontData::from_static(include_bytes!(
            "../../app/assets/cormorant-sc/CormorantSC-SemiBold.ttf"
        ))
        .into(),
    );
    let mut family = vec![NAME.into()];
    family.extend(fonts.families[&egui::FontFamily::Proportional].clone());
    fonts
        .families
        .insert(egui::FontFamily::Name(TITLE_FAMILY.into()), family);
}

pub fn theme(style: &mut egui::Style) {
    style.spacing.item_spacing = egui::vec2(6., 3.);
    style.spacing.button_padding = egui::vec2(7., 3.);
    style.spacing.interact_size.y = 22.;
    style
        .text_styles
        .insert(egui::TextStyle::Heading, display(23.));
    style.visuals.panel_fill = CANVAS;
    style.visuals.window_fill = INK;
    style.visuals.window_stroke = Stroke::new(1.0_f32, EDGE);
    style.visuals.window_corner_radius = 4.into();
    style.visuals.extreme_bg_color = Color32::from_rgb(17, 15, 16);
    style.visuals.selection.bg_fill = CRIMSON;
    style.visuals.selection.stroke = Stroke::new(1.0_f32, GOLD);
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1_f32, PAPER);
    for (widget, fill, border) in [
        (&mut style.visuals.widgets.inactive, SURFACE, EDGE),
        (
            &mut style.visuals.widgets.hovered,
            Color32::from_rgb(65, 44, 37),
            GOLD,
        ),
        (&mut style.visuals.widgets.active, CRIMSON, GOLD),
    ] {
        widget.weak_bg_fill = fill;
        widget.bg_fill = fill;
        widget.bg_stroke = Stroke::new(1_f32, border);
        widget.fg_stroke = Stroke::new(1_f32, PAPER);
        widget.corner_radius = 3.into();
    }
}

pub fn surface() -> Frame {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, EDGE))
        .corner_radius(3)
        .inner_margin(6)
}
