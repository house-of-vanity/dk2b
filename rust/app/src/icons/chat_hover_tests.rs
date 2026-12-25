//! Pointer positions come from the text and images egui actually painted.
use super::{Entry, Icons};
use crate::chat_text::ChatText;
use eframe::egui::{self, Pos2, Rect, TextureId, epaint::Shape};
use std::{collections::HashMap, path::PathBuf, sync::mpsc, time::Instant};

const MESSAGE: &str = "At 7:33 Radiant leads 5–0. Your **Sniper** is level 8, 2/0/0, with 942 gold, **Wraith Band** and **Power Treads**, and is at 426/900 HP. The game is paused. Use **Take Aim**. Only Skeleton King and Drow are visible.";
// Texture path, visible name in the paragraph, title from the built-in catalog fallback.
const ENTITIES: [(&str, &str, &str); 6] = [
    ("heroes/sniper", "Sniper", "Sniper"),
    ("items/wraith_band", "Wraith Band", "Wraith band"),
    ("items/power_treads", "Power Treads", "Power treads"),
    ("abilities/sniper_take_aim", "Take Aim", "Sniper take aim"),
    ("heroes/skeleton_king", "Skeleton King", "Skeleton King"),
    ("heroes/drow_ranger", "Drow", "Drow Ranger"),
];

struct Fixture {
    ctx: egui::Context,
    chat: ChatText,
    icons: Icons,
    viewport: egui::ViewportId,
    time: f64,
}

impl Fixture {
    fn new(viewport: egui::ViewportId) -> Self {
        let ctx = egui::Context::default();
        crate::ui::install_font(&ctx);
        // Each entity has a distinct loaded texture, just as after a successful CDN fetch.
        let mut entries = HashMap::new();
        for (key, _, _) in ENTITIES {
            let texture = ctx.load_texture(
                key,
                egui::ColorImage::filled([2, 2], egui::Color32::WHITE),
                egui::TextureOptions::NEAREST,
            );
            entries.insert(
                key.to_owned(),
                Entry {
                    texture: Some(texture),
                    grayscale: None,
                    requested: Instant::now(),
                },
            );
        }
        Self {
            ctx,
            chat: ChatText::new(PathBuf::new()),
            icons: Icons {
                entries,
                requests: mpsc::sync_channel(1).0,
                results: mpsc::sync_channel(1).1,
            },
            viewport,
            time: 0.0,
        }
    }

    fn frame(&mut self, width: f32, pointer: Option<Pos2>) -> Vec<Shape> {
        self.frame_with_text(width, pointer, MESSAGE)
    }

    fn frame_with_text(&mut self, width: f32, pointer: Option<Pos2>, message: &str) -> Vec<Shape> {
        self.time += 0.5;
        let mut input = egui::RawInput {
            viewport_id: self.viewport,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 560.0))),
            time: Some(self.time),
            events: vec![pointer.map_or(egui::Event::PointerGone, egui::Event::PointerMoved)],
            ..Default::default()
        };
        input
            .viewports
            .entry(self.viewport)
            .or_default()
            .native_pixels_per_point = Some(if self.viewport == egui::ViewportId::ROOT {
            1.0
        } else {
            1.25
        });
        let result = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                self.chat
                    .show(ui, &mut self.icons, egui::Id::new("answer"), message);
            });
            self.chat.show_active_card(ctx, &mut self.icons);
        });
        result.shapes.into_iter().map(|s| s.shape).collect()
    }

    fn texture(&self, key: &str) -> TextureId {
        self.icons.entries[key].texture.as_ref().unwrap().id()
    }
}

#[test]
fn resizing_updates_the_card_under_a_stationary_pointer_in_the_same_frame() {
    let mut fixture = Fixture::new(egui::ViewportId::ROOT);
    let message = "The next item should be Power Treads. Wraith Band is another choice.";
    // Pick widths from the painted glyph metrics. In the narrower panel the
    // second row begins with Power Treads; after widening it starts with Wraith Band.
    let mut old_positions = Vec::new();
    let mut transition = None;
    for width in (135..=380).step_by(4).map(|width| width as f32) {
        let painted = fixture.frame_with_text(width, None, message);
        let band = icon_rect(&painted, fixture.texture("items/wraith_band"));
        if let Some(&(narrow, point)) = old_positions
            .iter()
            .find(|(_, point)| band.contains(*point))
        {
            transition = Some((narrow, width, point));
            break;
        }
        let boots = icon_rect(&painted, fixture.texture("items/power_treads"));
        old_positions.push((width, boots.center()));
    }
    let (narrow, wide, point) = transition.expect("Two rows must reflow under the same pointer");
    fixture.frame_with_text(narrow, Some(point), message);
    let before = fixture.frame_with_text(narrow, Some(point), message);
    assert_eq!(text_count(&before, "Power treads"), 1);

    let after = fixture.frame_with_text(wide, Some(point), message);
    assert!(icon_rect(&after, fixture.texture("items/wraith_band")).contains(point));
    assert_eq!(
        text_count(&after, "Power treads"),
        0,
        "Stale card after reflow"
    );
    assert_eq!(
        text_count(&after, "Wraith band"),
        1,
        "Newly visible cell lost hover"
    );
}

fn word_rect(shapes: &[Shape], word: &str) -> Rect {
    for shape in shapes {
        let Shape::Text(t) = shape else { continue };
        for row in &t.galley.rows {
            let text = row.text();
            if let Some(index) = text.find(word) {
                let index = text[..index].chars().count();
                return row.glyphs[index..index + word.chars().count()]
                    .iter()
                    .fold(Rect::NOTHING, |r, glyph| r.union(glyph.logical_rect()))
                    .translate(t.pos.to_vec2() + row.pos.to_vec2());
            }
        }
    }
    panic!("Missing painted word: {word}");
}

fn icon_rect(shapes: &[Shape], texture: TextureId) -> Rect {
    shapes
        .iter()
        .find(|s| matches!(s, Shape::Mesh(m) if m.texture_id == texture))
        .expect("Missing inline image")
        .visual_bounding_rect()
}

fn text_count(shapes: &[Shape], text: &str) -> usize {
    shapes
        .iter()
        .filter(|s| matches!(s, Shape::Text(t) if t.galley.job.text == text))
        .count()
}

#[test]
fn inline_images_and_every_word_of_their_names_move_to_the_next_row_together() {
    let mut fixture = Fixture::new(egui::ViewportId::ROOT);
    let mut band_rows = Vec::new();
    for width in (210..=610).step_by(5) {
        let painted = fixture.frame(width as f32, None);
        for (key, name, _) in ENTITIES {
            let icon = icon_rect(&painted, fixture.texture(key));
            let mut words = name.split_whitespace();
            let first = word_rect(&painted, words.next().unwrap());
            assert!(
                first.y_range().contains(icon.center().y)
                    && (first.left() - icon.right()).abs() <= 8.0,
                "{name} at {width}: icon {icon:?} detached from label {first:?}"
            );
            for word in words {
                let word_bounds = word_rect(&painted, word);
                assert!(
                    word_bounds.y_range().contains(first.center().y),
                    "{name} at {width}: {word} wrapped separately"
                );
            }
            if name == "Wraith Band" {
                band_rows.push(icon.center().y.round() as i32);
            }
        }
    }
    band_rows.sort_unstable();
    band_rows.dedup();
    assert!(
        band_rows.len() >= 3,
        "Widths must exercise real line breaks"
    );
}

#[test]
fn painted_icon_and_both_ends_of_each_name_open_only_the_matching_card() {
    for (viewport, width) in [
        (egui::ViewportId::ROOT, 435.0),
        (egui::ViewportId::ROOT, 612.0),
        (egui::ViewportId::from_hash_of("overlay"), 360.0),
    ] {
        let mut fixture = Fixture::new(viewport);
        let baseline = fixture.frame(width, None);
        for (key, name, title) in ENTITIES {
            let icon = icon_rect(&baseline, fixture.texture(key));
            let first = word_rect(&baseline, name.split(' ').next().unwrap());
            let last = word_rect(&baseline, name.split(' ').next_back().unwrap());
            for pointer in [
                icon.center(),
                egui::pos2(first.left() + 1.0, first.center().y),
                egui::pos2(last.right() - 1.0, last.center().y),
            ] {
                fixture.frame(width, None);
                fixture.frame(width, Some(pointer));
                let hover = fixture.frame(width, Some(pointer));
                assert_eq!(
                    text_count(&hover, "No cached data"),
                    1,
                    "Expected one open card at {pointer:?} in {width}px"
                );
                assert_eq!(
                    text_count(&hover, title),
                    text_count(&baseline, title) + 1,
                    "Wrong card over {name} at {pointer:?} in {width}px"
                );
            }
        }
        for word in ["Radiant", "gold", "paused"] {
            fixture.frame(width, None);
            let pointer = word_rect(&baseline, word).center();
            fixture.frame(width, Some(pointer));
            let hover = fixture.frame(width, Some(pointer));
            assert_eq!(text_count(&hover, "No cached data"), 0, "Card over {word}");
        }
    }
}

#[test]
fn standard_item_card_works_inside_scaled_dashboard_layer() {
    let mut fixture = Fixture::new(egui::ViewportId::ROOT);
    let at = egui::pos2(30., 30.);
    let draw = |fixture: &mut Fixture, pointer: Option<Pos2>| {
        fixture.time += 0.1;
        let output = fixture.ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(600., 400.))),
                time: Some(fixture.time),
                events: vec![pointer.map_or(egui::Event::PointerGone, egui::Event::PointerMoved)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let layer =
                        egui::LayerId::new(ui.layer_id().order, ui.id().with("fitted_test"));
                    ctx.set_sublayer(ui.layer_id(), layer);
                    let transform = egui::emath::TSTransform::from_translation(at.to_vec2())
                        * egui::emath::TSTransform::from_scaling(0.7);
                    ctx.set_transform_layer(layer, transform);
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .layer_id(layer)
                            .max_rect(Rect::from_min_size(Pos2::ZERO, egui::vec2(200., 120.))),
                    );
                    child.set_clip_rect(Rect::from_min_size(Pos2::ZERO, egui::vec2(200., 120.)));
                    let (r, response) =
                        child.allocate_exact_size(egui::vec2(44., 26.), egui::Sense::hover());
                    let texture = fixture.icons.get(ctx, "items", "power_treads").unwrap();
                    super::paint_fitted(child.painter(), r, &texture, egui::Color32::WHITE);
                    fixture
                        .chat
                        .attach_tooltip(&response, r, "items", "power_treads", None);
                });
                fixture.chat.show_active_card(ctx, &mut fixture.icons);
            },
        );
        output
            .shapes
            .into_iter()
            .map(|s| s.shape)
            .collect::<Vec<_>>()
    };
    let baseline = draw(&mut fixture, None);
    let icon = icon_rect(&baseline, fixture.texture("items/power_treads"));
    draw(&mut fixture, Some(icon.center()));
    let hovered = draw(&mut fixture, Some(icon.center()));
    assert_eq!(text_count(&hovered, "Power treads"), 1);
    let gone = draw(&mut fixture, None);
    assert_eq!(text_count(&gone, "Power treads"), 0);
}
