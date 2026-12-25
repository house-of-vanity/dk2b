use crate::readiness;
use egui::{self, Align2, Color32, FontId, Rect, TextureHandle, Ui};
use serde_json::Value;
const MUTED: Color32 = Color32::from_rgb(154, 169, 186);
const GOLD: Color32 = Color32::from_rgb(239, 197, 105);
const BLUE: Color32 = Color32::from_rgb(102, 171, 255);
const MINT: Color32 = Color32::from_rgb(143, 224, 188);
pub trait Icons {
    fn get(&mut self, ctx: &egui::Context, kind: &str, name: &str) -> Option<TextureHandle>;
    fn ability(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        state: &readiness::State,
    ) -> Option<(TextureHandle, Color32)> {
        self.get(ctx, "abilities", name).map(|t| {
            (
                t,
                match state {
                    readiness::State::Unlearned => Color32::from_gray(115),
                    readiness::State::NoMana(_) => Color32::from_rgb(110, 150, 225),
                    _ => Color32::WHITE,
                },
            )
        })
    }
    fn spell_art(
        &mut self,
        ui: &Ui,
        name: &str,
        state: &readiness::State,
        total: Option<f64>,
        art: Rect,
    ) {
        if let Some(texture) = self.get(ui.ctx(), "abilities", name) {
            paint_fitted(ui.painter(), art, &texture, Color32::WHITE);
        } else {
            ui.painter().rect_filled(art, 2., Color32::from_gray(38));
            ui.painter().text(
                art.center(),
                Align2::CENTER_CENTER,
                crate::phosphor::glyph("lightning"),
                FontId::proportional(14.),
                MUTED,
            );
        }
        readiness_badge(ui, art, state, total);
    }
}
pub trait Catalog {
    fn definition(&self, kind: &str, name: &str) -> Option<Value>;
    fn attach_hero_tooltip(
        &self,
        response: &egui::Response,
        painted: Rect,
        name: &str,
        _snapshot: &Value,
    ) -> bool {
        self.attach_tooltip(response, painted, "heroes", name, None)
    }
    fn attach_tooltip(
        &self,
        response: &egui::Response,
        painted: Rect,
        kind: &str,
        name: &str,
        status: Option<(String, Color32)>,
    ) -> bool;
}
pub fn cooldown_duration(observed: &Value, catalog: &dyn Catalog, name: &str) -> Option<f64> {
    let positive = |v: &Value| {
        v.as_f64()
            .or_else(|| v.as_str()?.parse().ok())
            .filter(|n: &f64| n.is_finite() && *n > 0.)
    };
    positive(&observed["max_cooldown"]).or_else(|| {
        let def = catalog.definition("abilities", name)?;
        let cd = &def["cd"];
        let duration = match cd.as_array().map(Vec::as_slice) {
            Some([v]) => v,
            Some(a) => a.get(observed["level"].as_u64()?.checked_sub(1)? as usize)?,
            None => cd,
        };
        positive(duration)
    })
}
/// Contain artwork in a cell without distorting its native aspect ratio.
pub fn fitted_rect(bounds: egui::Rect, size: egui::Vec2) -> egui::Rect {
    let factor = (bounds.width() / size.x.max(1.))
        .min(bounds.height() / size.y.max(1.))
        .max(0.);
    egui::Rect::from_center_size(bounds.center(), size * factor)
}
pub fn paint_fitted(
    painter: &egui::Painter,
    bounds: egui::Rect,
    texture: &TextureHandle,
    tint: egui::Color32,
) -> egui::Rect {
    let rect = fitted_rect(bounds, texture.size_vec2());
    painter.image(
        texture.id(),
        rect,
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        tint,
    );
    rect
}
pub fn cooldown_sector(painter: &egui::Painter, art: Rect, remaining: f64, total: Option<f64>) {
    let shade = Color32::from_black_alpha(170);
    let radius = art.width().min(art.height()) * 0.5;
    let Some(total) = total.filter(|s| *s >= remaining && *s > 0.) else {
        // The seconds are known, but an unknown duration cannot define a sweep angle.
        painter.circle_filled(art.center(), (radius - 1.).max(0.), shade);
        return;
    };
    // A triangle fan also covers sectors larger than half a turn.
    let fraction = (remaining / total).clamp(0., 1.) as f32;
    let sweep = fraction * std::f32::consts::TAU;
    let count = (fraction * 20.).ceil().max(1.) as usize;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(art.center(), shade);
    for i in 0..=count {
        let angle = sweep * i as f32 / count as f32 - std::f32::consts::FRAC_PI_2;
        mesh.colored_vertex(
            art.center() + egui::vec2(angle.cos(), angle.sin()) * radius,
            shade,
        );
    }
    for i in 1..=count as u32 {
        mesh.add_triangle(0, i, i + 1);
    }
    painter.add(mesh);
}

pub fn readiness_badge(
    ui: &Ui,
    art: Rect,
    state: &readiness::State,
    total: Option<f64>,
) -> Color32 {
    let painter = ui.painter_at(art);
    let color = match state {
        readiness::State::Unlearned | readiness::State::Unknown => MUTED,
        readiness::State::Passive => Color32::from_gray(117),
        readiness::State::NoMana(_) => BLUE,
        readiness::State::Ready => MINT,
        readiness::State::Cooldown(_) => GOLD,
        _ => Color32::LIGHT_RED,
    };
    let outline = match state {
        readiness::State::Ready
        | readiness::State::Unknown
        | readiness::State::Unlearned
        | readiness::State::Passive => color.gamma_multiply(0.4),
        _ => color.gamma_multiply(0.85),
    };
    painter.rect_stroke(
        art,
        2,
        egui::Stroke::new(1.0_f32, outline),
        egui::StrokeKind::Inside,
    );
    if let readiness::State::Cooldown(time) = *state {
        cooldown_sector(&painter, art, time, total);
        let digits = format!("{:.0}", time.ceil());
        let font =
            FontId::monospace(((art.width() - 2.) / (digits.len() as f32 * 0.65)).clamp(1., 11.));
        painter.text(
            art.center() + egui::vec2(0., 1.),
            Align2::CENTER_CENTER,
            &digits,
            font.clone(),
            Color32::BLACK,
        );
        painter.text(
            art.center(),
            Align2::CENTER_CENTER,
            digits,
            font,
            Color32::WHITE,
        );
    }
    color
}
