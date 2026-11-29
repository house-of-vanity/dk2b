use crate::overlay_tooltip::Hover as _;
// Shared bounded fields: changing content must never negotiate widget geometry.
use eframe::egui::{self, Color32, FontId, Rect, Sense, Ui};

pub(super) fn number(value: Option<f64>) -> String {
    match value.filter(|v| v.is_finite() && *v >= 0.).map(f64::round) {
        Some(v) if v < 100_000. => format!("{v:.0}"),
        Some(v) if v < 1_000_000. => format!("{:.0}k", v / 1_000.),
        Some(v) if v < 1_000_000_000. => format!("{:.1}m", v / 1_000_000.),
        Some(_) => "≥1b".into(),
        None => "—".into(),
    }
}

pub(super) fn clock(seconds: f64) -> String {
    let seconds = seconds.max(0.).ceil() as u64;
    if seconds < 100 {
        seconds.to_string()
    } else if seconds < 6000 {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    } else {
        "99m+".into()
    }
}

/// Wheel/drag scrolls long text inside a fixed rectangle; no ellipsis or layout growth.
pub(super) fn text(ui: &mut Ui, rect: Rect, id: egui::Id, text: &str, size: f32, color: Color32) {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(size), color);
    let overflow = (galley.size().x - rect.width()).max(0.);
    let response = ui.interact(
        rect,
        id,
        if overflow > 0. {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        },
    );
    let mut offset = ui.ctx().data_mut(|d| d.get_temp::<f32>(id).unwrap_or(0.));
    if overflow > 0. && response.hovered() {
        let scroll = ui.input_mut(|i| {
            let delta = i.smooth_scroll_delta.x + i.smooth_scroll_delta.y;
            i.smooth_scroll_delta = egui::Vec2::ZERO;
            delta
        });
        offset -= scroll;
    }
    if response.dragged() {
        offset -= response.drag_delta().x;
    }
    if response.has_focus() {
        offset += ui.input(|i| {
            20. * (i.key_pressed(egui::Key::ArrowRight) as u8 as f32
                - i.key_pressed(egui::Key::ArrowLeft) as u8 as f32)
        });
    }
    offset = offset.clamp(0., overflow);
    ui.ctx().data_mut(|d| d.insert_temp(id, offset));
    ui.painter_at(rect).galley(
        egui::pos2(rect.left() - offset, rect.center().y - galley.size().y / 2.),
        galley,
        color,
    );
    if overflow > 0. {
        response.hud_hover(text);
    }
}

pub(super) fn numeric(ui: &Ui, rect: Rect, text: &str, size: f32, color: Color32) {
    ui.painter_at(rect).text(
        rect.right_center(),
        egui::Align2::RIGHT_CENTER,
        text,
        FontId::monospace(size),
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_numbers_and_clocks() {
        assert_eq!(number(Some(f64::NAN)), "—");
        assert_eq!(number(Some(99999.)), "99999");
        assert_eq!(number(Some(100000.)), "100k");
        assert_eq!(clock(99.1), "1:40");
        assert_eq!(clock(6000.), "99m+");
    }
}
