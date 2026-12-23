use dk2b_overlay_wire as wire;
use egui::{Align2, Color32, Event, FontId, PointerButton, Pos2, Rect, Vec2, pos2, vec2};
use std::sync::Arc;

const SIZE: Vec2 = vec2(252., 72.);

pub struct Hud {
    origin: Pos2,
    grab: Option<Vec2>,
    cards: [wire::Frame; 2],
}

impl Hud {
    pub fn new() -> Self {
        Self {
            origin: pos2(28., 36.),
            grab: None,
            cards: [card(false), card(true)],
        }
    }

    pub fn frame(&mut self, input: &wire::Input, visible: bool, interactive: bool) -> wire::Frame {
        let limit = (vec2(input.extent[0] as f32, input.extent[1] as f32) - SIZE).max(Vec2::ZERO);
        if !interactive || !visible {
            self.grab = None;
        } else {
            for event in &input.events {
                match *event {
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        ..
                    } if Rect::from_min_size(self.origin, SIZE).contains(pos) => {
                        self.grab = Some(pos - self.origin);
                    }
                    Event::PointerMoved(pos)
                    | Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        ..
                    } => {
                        if let Some(grab) = self.grab {
                            self.origin = (pos.to_vec2() - grab).clamp(Vec2::ZERO, limit).to_pos2();
                        }
                        if matches!(event, Event::PointerButton { .. }) {
                            self.grab = None;
                        }
                    }
                    Event::WindowFocused(false) | Event::PointerGone => self.grab = None,
                    _ => {}
                }
            }
        }
        let mut frame = self.cards[usize::from(interactive)].clone();
        frame.origin = self.origin.into();
        frame.visible = visible;
        frame.interactive = visible && interactive;
        frame
    }
}

fn card(interactive: bool) -> wire::Frame {
    let ctx = egui::Context::default();
    let bounds = Rect::from_min_size(Pos2::ZERO, SIZE);
    let output = ctx.run(
        egui::RawInput {
            screen_rect: Some(bounds),
            ..Default::default()
        },
        |ctx| {
            let p = ctx.layer_painter(egui::LayerId::background());
            p.rect_filled(bounds, 8, Color32::from_rgb(24, 32, 43));
            if interactive {
                p.rect_stroke(
                    bounds,
                    8,
                    (1., Color32::from_rgb(151, 110, 125)),
                    egui::StrokeKind::Inside,
                );
            }
            let accent = if interactive {
                Color32::from_rgb(104, 226, 178)
            } else {
                Color32::LIGHT_GRAY
            };
            p.text(
                pos2(14., 10.),
                Align2::LEFT_TOP,
                if interactive {
                    "HUD · Перетаскивание"
                } else {
                    "HUD · Закреплён"
                },
                FontId::proportional(19.),
                accent,
            );
            p.text(
                pos2(14., 42.),
                Align2::LEFT_TOP,
                "Alt+D   Видимость     Alt+I   Захват",
                FontId::proportional(13.),
                Color32::WHITE,
            );
        },
    );
    let textures = output
        .textures_delta
        .set
        .into_iter()
        .map(|(id, delta)| {
            let egui::ImageData::Color(image) = delta.image;
            Arc::new(wire::Texture {
                pos: None,
                change: None,
                id,
                size: image.size,
                rgba: image.pixels.iter().flat_map(|p| p.to_array()).collect(),
                options: delta.options,
            })
        })
        .collect();
    let meshes = ctx
        .tessellate(output.shapes, output.pixels_per_point)
        .into_iter()
        .filter_map(|p| {
            if let egui::epaint::Primitive::Mesh(mesh) = p.primitive {
                Some((p.clip_rect, Arc::new(mesh)))
            } else {
                None
            }
        })
        .collect();
    wire::Frame {
        size: SIZE.into(),
        opacity: 1.,
        pixels_per_point: 1.,
        texture_version: 1 + u64::from(interactive),
        meshes: Arc::new(meshes),
        textures: Arc::new(textures),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interaction_stays_visible_and_releasing_the_mouse_locks_the_position() {
        let mut hud = Hud::new();
        let mut input = wire::Input {
            extent: [800, 520],
            ..Default::default()
        };
        assert!(!hud.frame(&input, false, false).visible);
        for _ in 0..120 {
            let frame = hud.frame(&input, true, true);
            assert!(frame.visible && frame.interactive && !frame.meshes.is_empty());
            assert_eq!(frame.origin, [28., 36.]);
        }
        let button = |pressed, pos| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        input.events = vec![
            button(true, pos2(38., 46.)),
            Event::PointerMoved(pos2(218., 206.)),
        ];
        assert_eq!(hud.frame(&input, true, true).origin, [208., 196.]);
        input.events = vec![
            button(false, pos2(220., 210.)),
            Event::PointerMoved(pos2(650., 330.)),
        ];
        assert_eq!(hud.frame(&input, true, true).origin, [210., 200.]);
        let frame = hud.frame(&input, true, false);
        assert!(frame.visible && !frame.interactive);
        assert_eq!(frame.origin, [210., 200.]);
    }
}
