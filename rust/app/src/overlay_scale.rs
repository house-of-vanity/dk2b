//! Use the HUD zoom as part of its viewport DPI, before egui lays out text
//! and tessellates shapes. Native window positions stay in desktop points.
use eframe::egui::{self, Context, Event, Pos2, RawInput, ViewportId};

#[derive(Default)]
struct Scale {
    factor: f32,
    applied: f32,
    pointer: Option<Pos2>,
}
#[derive(Default)]
struct ViewportScales(std::collections::HashMap<ViewportId, Scale>);

pub(crate) fn configure(ctx: &Context, viewport: ViewportId, factor: f32) {
    ctx.plugin_or_default::<ViewportScales>()
        .lock()
        .0
        .entry(viewport)
        .or_default()
        .factor = factor;
}

pub(crate) fn factor(ctx: &Context) -> f32 {
    let viewport = ctx.viewport_id();
    ctx.plugin_opt::<ViewportScales>()
        .and_then(|plugin| plugin.lock().0.get(&viewport).map(|scale| scale.factor))
        .unwrap_or(1.)
}

impl egui::Plugin for ViewportScales {
    fn debug_name(&self) -> &'static str {
        "HUD display scale"
    }

    fn input_hook(&mut self, input: &mut RawInput) {
        let Some(view) = self.0.get_mut(&input.viewport_id) else {
            return;
        };
        let scale = view.factor;
        let info = input.viewports.entry(input.viewport_id).or_default();
        info.native_pixels_per_point = Some(info.native_pixels_per_point.unwrap_or(1.) * scale);
        input.screen_rect = input.screen_rect.map(|r| r / scale);
        if let Some(insets) = &mut input.safe_area_insets {
            insets.0 /= scale;
        }
        if view.applied != scale
            && let Some(pos) = view.pointer
        {
            input.events.insert(0, Event::PointerMoved(pos));
        }
        view.applied = scale;
        for event in &mut input.events {
            match event {
                Event::PointerMoved(pos) | Event::PointerButton { pos, .. } => {
                    view.pointer = Some(*pos);
                    *pos = *pos / scale;
                }
                Event::PointerGone => view.pointer = None,
                Event::Touch { pos, .. } => *pos = *pos / scale,
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta,
                    ..
                } => *delta /= scale,
                _ => {}
            }
        }
    }

    fn on_end_pass(&mut self, ctx: &Context) {
        if let Some(view) = self.0.get(&ctx.viewport_id()) {
            ctx.output_mut(|output| {
                if let Some(ime) = &mut output.ime {
                    ime.rect = ime.rect * view.factor;
                    ime.cursor_rect = ime.cursor_rect * view.factor;
                }
            });
        }
    }
}
