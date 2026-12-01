use super::*;

/// Read from left to right: opener, mana left, follow-up casts, missing mana for all.
pub(super) fn show(
    ui: &mut Ui,
    timing: &Timing<'_>,
    budget: spell_timing::ComboMana,
    icons: &mut Icons,
) {
    let casts: Vec<_> = timing
        .slots
        .iter()
        .enumerate()
        .filter(|(i, s)| s.combo_cast && Some(*i) != budget.ultimate)
        .collect();
    let alternatives = budget.missing > 0.
        && casts.len() == 2
        && casts
            .iter()
            .all(|(_, s)| s.mana_cost.is_some_and(|c| c <= budget.remaining));
    let separator = if alternatives {
        "/"
    } else if budget.missing == 0. {
        "+"
    } else {
        "·"
    };
    let mana = format!("{} {:.0}", glyph("drop"), budget.remaining.floor());
    let deficit = format!("−{:.0}", budget.missing.ceil());
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 19.), Sense::hover());
    let painter = ui.painter_at(rect);
    let galley =
        |s: &str, color| painter.layout_no_wrap(s.to_owned(), FontId::proportional(10.), color);
    let remaining = galley(&mana, MANA_TIMER);
    let missing = (budget.missing > 0.).then(|| galley(&deficit, GOLD));
    let sep = galley(separator, MUTED);
    let arrow = galley("→", MUTED);
    let text_width = remaining.size().x
        + 4.
        + missing.as_ref().map_or(0., |g| g.size().x + 4.)
        + if budget.ultimate.is_some() {
            arrow.size().x + 4.
        } else {
            0.
        }
        + casts.len().saturating_sub(1) as f32 * (sep.size().x + 2.);
    let count = casts.len() + usize::from(budget.ultimate.is_some());
    let side = ((rect.width() - text_width) / count.max(1) as f32).clamp(1., 16.);
    let mut x = rect.left();
    let text = |x: &mut f32, g: std::sync::Arc<egui::Galley>, color| {
        let w = g.size().x;
        painter.galley(egui::pos2(*x, rect.center().y - g.size().y / 2.), g, color);
        *x += w;
    };
    let mut spell = |x: &mut f32, index: usize, affordable: bool| {
        let tile = Rect::from_center_size(
            egui::pos2(*x + side / 2., rect.center().y),
            egui::Vec2::splat(side),
        );
        if let Some(texture) = icons.get(ui.ctx(), "abilities", timing.slots[index].name) {
            painter.image(
                texture.id(),
                tile,
                Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                if affordable {
                    Color32::WHITE
                } else {
                    Color32::from_gray(95)
                },
            );
        } else {
            painter.rect_filled(tile, 2., ICON_DETAIL);
            painter.text(
                tile.center(),
                Align2::CENTER_CENTER,
                (index + 1).to_string(),
                FontId::proportional(9.),
                MUTED,
            );
        }
        if !affordable {
            painter.line_segment(
                [tile.left_bottom(), tile.right_top()],
                egui::Stroke::new(1_f32, MUTED),
            );
        }
        *x += side;
    };
    if let Some(ult) = budget.ultimate {
        spell(&mut x, ult, true);
        x += 2.;
        text(&mut x, arrow, MUTED);
        x += 2.;
    }
    text(&mut x, remaining, MANA_TIMER);
    x += 4.;
    for (n, (i, slot)) in casts.into_iter().enumerate() {
        if n > 0 {
            x += 1.;
            text(&mut x, sep.clone(), MUTED);
            x += 1.;
        }
        spell(
            &mut x,
            i,
            slot.mana_cost.is_some_and(|cost| cost <= budget.remaining),
        );
    }
    if let Some(missing) = missing {
        x += 4.;
        text(&mut x, missing, GOLD);
    }
}

pub(super) fn badge(painter: &egui::Painter, timer_at: egui::Pos2) {
    let p = |x, y| timer_at + egui::vec2(x, y);
    let bowl = vec![
        p(4.5, 0.),
        p(4.6, 2.),
        p(3.6, 4.),
        p(1.7, 5.2),
        p(-1.7, 5.2),
        p(-3.6, 4.),
        p(-4.6, 2.),
        p(-4.5, 0.),
    ];
    let mut outline = vec![p(0., -6.2)];
    outline.extend_from_slice(&bowl);
    painter.add(egui::Shape::convex_polygon(bowl, GOLD, egui::Stroke::NONE));
    painter.add(egui::Shape::closed_line(
        outline,
        egui::Stroke::new(1_f32, GOLD),
    ));
}
