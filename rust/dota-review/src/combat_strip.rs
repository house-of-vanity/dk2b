use crate::{
    i18n::lang,
    icons::{Catalog, Icons},
    scoreboard::{Combat, FinalPlayerStats},
    theme::MINT,
};
use egui::{self, Align, Align2, Color32, FontId, Layout, Rect, Sense, Ui, vec2};

const HEIGHT: f32 = 24.;
#[derive(Clone, Default)]
pub struct DraftMember {
    pub name: String,
    pub avatar: Option<String>,
}

pub fn show(
    ui: &mut Ui,
    id: egui::Id,
    combat: &Combat,
    cursor: Option<f64>,
    members: &[Option<DraftMember>; 10],
    final_stats: Option<&[FinalPlayerStats; 10]>,
    icons: &mut dyn Icons,
    catalog: &dyn Catalog,
) -> Option<f64> {
    let width = ui.available_width();
    if combat.kills.is_empty() {
        draft(
            ui,
            combat,
            width.min(425.),
            members,
            final_stats,
            icons,
            catalog,
        );
        return None;
    }
    if width < 650. {
        let seek = crate::kill_feed::show(ui, id, combat, cursor, icons, catalog);
        draft(
            ui,
            combat,
            width.min(425.),
            members,
            final_stats,
            icons,
            catalog,
        );
        return seek;
    }
    let draft_width = (width * 0.46).min(425.);
    let feed_width = width - draft_width - ui.spacing().item_spacing.x;
    ui.horizontal(|ui| {
        let seek = ui
            .allocate_ui_with_layout(
                vec2(feed_width, HEIGHT),
                Layout::top_down(Align::Min),
                |ui| {
                    ui.set_width(feed_width);
                    ui.set_clip_rect(
                        ui.clip_rect()
                            .intersect(ui.max_rect().expand2(vec2(0., 4.))),
                    );
                    crate::kill_feed::show(ui, id, combat, cursor, icons, catalog)
                },
            )
            .inner;
        draft(
            ui,
            combat,
            draft_width,
            members,
            final_stats,
            icons,
            catalog,
        );
        seek
    })
    .inner
}

fn draft(
    ui: &mut Ui,
    combat: &Combat,
    width: f32,
    members: &[Option<DraftMember>; 10],
    final_stats: Option<&[FinalPlayerStats; 10]>,
    icons: &mut dyn Icons,
    catalog: &dyn Catalog,
) {
    let (strip, _) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::hover());
    let gap = 2.;
    let side_width = (width - 10.) / 2.;
    let label_width = 37.;
    let cell = ((side_width - label_width - 4. * gap - 4.) / 5.).max(1.);
    let language = lang(ui);
    for (side, team) in ["Radiant", "Dire"].into_iter().enumerate() {
        let left = strip.left() + side as f32 * (side_width + 10.);
        ui.painter().text(
            egui::pos2(left, strip.center().y),
            Align2::LEFT_CENTER,
            team,
            FontId::proportional(10.),
            ui.visuals().weak_text_color(),
        );
        let mut group: Option<Rect> = None;
        for index in 0..5 {
            let slot = side * 5 + index;
            let rect = Rect::from_min_size(
                egui::pos2(
                    left + label_width + 2. + index as f32 * (cell + gap),
                    strip.top() + 2.,
                ),
                vec2(cell, HEIGHT - 4.),
            );
            let response = ui.interact(rect, ui.id().with(("archive_pick", slot)), Sense::hover());
            let hero = combat.heroes[slot].as_deref();
            hero_tile(ui, icons, rect, hero, slot as u8, response.hovered());
            let member = members[slot].as_ref();
            if member.is_some() {
                group = Some(group.map_or(rect, |g| g.union(rect)));
                if index == 4 || members[slot + 1].is_none() {
                    if let Some(bounds) = group.take() {
                        ui.painter().rect_stroke(
                            bounds.expand(1.),
                            3.,
                            egui::Stroke::new(1.25_f32, crate::GREEN),
                            egui::StrokeKind::Outside,
                        );
                    }
                }
            }
            response.on_hover_ui(|ui| {
                if let Some(member) = member.filter(|m| !m.name.is_empty()) {
                    ui.horizontal(|ui| {
                        if let Some(texture) = member
                            .avatar
                            .as_deref()
                            .and_then(|hash| icons.get(ui.ctx(), "avatars", hash))
                        {
                            ui.add(
                                egui::Image::new(&texture)
                                    .fit_to_exact_size(vec2(19., 19.))
                                    .corner_radius(3),
                            );
                        }
                        ui.strong(&member.name);
                    });
                }
                if let Some(hero) = hero {
                    ui.label(crate::hud::hero_name(hero, catalog, language));
                } else {
                    ui.weak(format!("{team} {}", index + 1));
                }
                if let Some(stats) = final_stats {
                    crate::scoreboard::stats_tooltip(ui, &stats[slot], true);
                }
            });
        }
    }
}

pub fn hero_tile(
    ui: &egui::Ui,
    icons: &mut dyn Icons,
    rect: Rect,
    hero: Option<&str>,
    slot: u8,
    hovered: bool,
) {
    ui.painter()
        .rect_filled(rect, 1., Color32::from_rgb(39, 32, 32));
    if let Some(texture) = hero.and_then(|id| icons.get(ui.ctx(), "heroes", id)) {
        let size = texture.size_vec2();
        let aspect = rect.aspect_ratio() / (size.x / size.y);
        let uv = if aspect < 1. {
            Rect::from_min_max(
                egui::pos2((1. - aspect) / 2., 0.),
                egui::pos2((1. + aspect) / 2., 1.),
            )
        } else {
            Rect::from_min_max(
                egui::pos2(0., (1. - 1. / aspect) / 2.),
                egui::pos2(1., (1. + 1. / aspect) / 2.),
            )
        };
        ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
    } else {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            hero.map(|s| s.chars().take(3).collect::<String>())
                .unwrap_or_else(|| (slot % 5 + 1).to_string()),
            FontId::proportional(8.),
            Color32::LIGHT_GRAY,
        );
    }
    ui.painter().rect_stroke(
        rect,
        1.,
        egui::Stroke::new(
            if hovered { 1.5_f32 } else { 0.6_f32 },
            if hovered {
                MINT
            } else if slot < 5 {
                Color32::from_rgb(80, 120, 90)
            } else {
                Color32::from_rgb(140, 80, 70)
            },
        ),
        egui::StrokeKind::Inside,
    );
}
