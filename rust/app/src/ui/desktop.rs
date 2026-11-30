use super::*;
use crate::phosphor::glyph;
use egui::{Align, Button, Frame, Layout, Stroke, Ui};

const CANVAS: Color32 = Color32::from_rgb(23, 26, 32);
pub(super) const SURFACE: Color32 = Color32::from_rgb(32, 36, 44);
const EDGE: Color32 = Color32::from_rgb(55, 62, 70);
const MINT: Color32 = Color32::from_rgb(143, 224, 188);

pub(super) fn theme(style: &mut egui::Style) {
    style.spacing.item_spacing = egui::vec2(6., 3.);
    style.spacing.button_padding = egui::vec2(7., 3.);
    style.spacing.interact_size.y = 22.;
    style.visuals.panel_fill = CANVAS;
    style.visuals.window_fill = SURFACE;
    style.visuals.extreme_bg_color = Color32::from_rgb(18, 21, 26);
    style.visuals.selection.bg_fill = Color32::from_rgb(43, 80, 68);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, MINT);
    style.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(42, 47, 55);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(53, 65, 65);
    style.visuals.widgets.active.weak_bg_fill = Color32::from_rgb(47, 90, 74);
}

pub(super) fn surface() -> Frame {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, EDGE))
        .corner_radius(5)
        .inner_margin(6)
}

pub(super) fn primary(text: &str) -> Button<'_> {
    Button::new(RichText::new(text).strong().color(CANVAS)).fill(MINT)
}

pub(super) fn switch(ui: &mut Ui, value: &mut bool, label: &str) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, ui.visuals().text_color());
    let (rect, mut response) =
        ui.allocate_exact_size(egui::vec2(text.size().x + 36., 22.), egui::Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *value, label)
    });
    let track = egui::Rect::from_center_size(
        rect.right_center() - egui::vec2(14., 0.),
        egui::vec2(28., 15.),
    );
    let visuals = ui.style().interact(&response);
    ui.painter().galley(
        rect.left_center() - egui::vec2(0., text.size().y / 2.),
        text,
        visuals.text_color(),
    );
    ui.painter().rect(
        track,
        8.,
        if *value { MINT } else { visuals.weak_bg_fill },
        visuals.bg_stroke,
        egui::StrokeKind::Inside,
    );
    let pos = ui.ctx().animate_bool(response.id, *value);
    let center = egui::pos2(track.left() + 7.5 + 13. * pos, track.center().y);
    ui.painter()
        .circle_filled(center, 5., if *value { CANVAS } else { MUTED });
    response
}

#[derive(Clone, Copy, Default)]
struct ChatReveal {
    expanded: bool,
    from: f32,
    started: f64,
}

impl ChatReveal {
    fn fraction(self, now: f64) -> f32 {
        let duration = if self.expanded { 0.200 } else { 0.100 };
        let t = ((now - self.started) / duration).clamp(0., 1.) as f32;
        let target = if self.expanded { 1. } else { 0. };
        egui::lerp(self.from..=target, egui::emath::easing::cubic_in_out(t))
    }
}

impl BuddyApp {
    pub(super) fn top_bar(&mut self, ui: &mut Ui) {
        let l = lang(ui);
        ui.horizontal(|ui| {
            ui.label(RichText::new("DK2B").strong().size(16.).color(MINT));
            ui.label(
                RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                    .small()
                    .color(MUTED),
            );
            ui.separator();
            for (tab, icon, key) in [
                (Tab::Live, "lightning", "Game"),
                (Tab::History, "clock-counter-clockwise", "History"),
                (Tab::Settings, "gear", "Settings"),
            ] {
                let label = format!("{}  {}", glyph(icon), l.text(key));
                let resp = ui.selectable_value(&mut self.tab, tab, label);
                if resp.clicked() && tab == Tab::History {
                    self.browsing_matches = true;
                }
                if self.tab == tab {
                    ui.painter().hline(
                        resp.rect.x_range(),
                        resp.rect.bottom(),
                        Stroke::new(2.0_f32, MINT),
                    );
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button("⋯", |ui| {
                    if ui
                        .button(l.format("{0} Quit agent", &[glyph("sign-out").into()]))
                        .clicked()
                    {
                        self.quit(ui.ctx());
                    }
                });
                Self::opacity_control(ui, &mut self.prefs.opacity);
                switch(ui, &mut self.overlay, l.text("Overlay")).on_hover_text("Alt+D");
            });
        });
    }

    pub(super) fn status_bar(&self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("desktop_status").exact_height(22.).show(ctx, |ui| {
            let l = lang(ui);
            let s = self.snapshot.as_deref();
            let recent = s.and_then(|s| s.health.last_received).is_some_and(|t| crate::model::now_ms()-t < 20_000);
            let state = if s.is_none() { "Connecting…" } else if recent { "Dota connected" } else { "Waiting for Dota" };
            ui.horizontal_centered(|ui| {
                ui.add_sized([142.,18.], egui::Label::new(RichText::new(format!("●  {}",l.text(state))).color(if recent { MINT } else { MUTED })).truncate())
                    .on_hover_text(s.map(|s| diagnostic(l, &s.health.message)).unwrap_or_default());
                ui.separator();
                ui.small(l.text(if s.is_some_and(|s| s.overlay_ai_enabled) { "AI enabled" } else { "AI off" }));
                if let Some(raw) = s.and_then(|s|s.live.as_ref()) {
                    let reference = s.and_then(|s|s.overlay_plan.as_ref()).and_then(|p|p.reference.as_ref());
                    let verified = reference.is_some_and(|v| v["verified"] == true);
                    let build = raw["dk2b_game_version"]["client"].as_str().unwrap_or("?");
                    let label = format!("Dota {build} {}", if verified { "✓" } else { "~" });
                    let hint = l.text(if verified { "Game data matches this build." } else { "Game data is not yet verified for this build. Updates are automatic." });
                    ui.add_sized([96.,18.],egui::Label::new(RichText::new(label).small().color(if verified { MINT } else { MUTED })).truncate()).on_hover_text(hint);
                }
                if self.test_preview { ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.small(l.text("Demo")).on_hover_text(l.text("TEST PREVIEW · synthetic data; demonstration text is not an AI response"));
                }); }
            });
        });
    }

    pub(super) fn shared_live(&mut self, ui: &mut Ui) {
        let Some(s) = self.snapshot.clone() else {
            ui.spinner();
            return;
        };
        let Some((raw, id)) = s.live.as_ref().zip(s.live_match_id) else {
            ui.strong(tr(ui, "Waiting for a match"));
            if let Some(game) = s.matches.first() {
                ui.small(tr(ui, "Last match"));
                if crate::history_row::show(
                    ui,
                    game,
                    false,
                    false,
                    &mut self.icons,
                    &self.chat_text,
                ) {
                    self.tab = Tab::History;
                    self.browsing_matches = false;
                    let target = MatchSelection {
                        id: game.id,
                        clock: None,
                    };
                    self.review_target = Some(target);
                    self.send(target.command());
                }
            }
            return;
        };
        let hero = surface()
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(glyph("timer")).color(MUTED));
                    ui.monospace(crate::hud::game_clock(raw));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let open = ui.button(format!("{}  {}", glyph("users"), tr(ui, "Team")));
                        egui::Popup::from_toggle_button_response(&open)
                            .width(340.)
                            .show(|ui| {
                                crate::overlay_dashboard::team_overview(
                                    ui,
                                    &s,
                                    raw,
                                    &mut self.icons,
                                    &self.chat_text,
                                    None,
                                );
                            });
                    });
                });
                crate::hud::packet(ui, raw, Some(&s.health), &mut self.icons, &self.chat_text);
            })
            .response
            .rect;

        let key = ui.id().with(("live_chat_reveal", id));
        let now = ui.input(|i| i.time);
        let mut motion = ui
            .data(|d| d.get_temp::<ChatReveal>(key))
            .unwrap_or_default();
        let fraction = motion.fraction(now);
        let width = ui.available_width();
        let grid = crate::overlay_dashboard::desktop_shop::Grid::new(ui);
        let shop_height = grid.height();
        let visible_height = shop_height * (1. - fraction);
        let (visible, _) =
            ui.allocate_exact_size(egui::vec2(width, visible_height), egui::Sense::hover());
        if visible_height > 0. {
            let full = egui::Rect::from_min_size(visible.min, egui::vec2(width, shop_height));
            let mut shop = ui.new_child(egui::UiBuilder::new().id_salt("shop").max_rect(full));
            shop.shrink_clip_rect(visible);
            if let Some(cmd) = crate::overlay_dashboard::desktop_shop::show(
                &mut shop,
                &grid,
                &s,
                raw,
                &mut self.icons,
                &self.chat_text,
                fraction == 0.,
            ) {
                self.send(cmd);
            }
        }
        let chat = ui.available_rect_before_wrap();
        // Observe the click without capturing it: input focus, send, entity cards,
        // and the team popup still receive their normal events.
        if ui.input(|i| i.pointer.button_clicked(egui::PointerButton::Primary)) {
            let expand = if ui.rect_contains_pointer(hero) {
                false
            } else if ui.rect_contains_pointer(chat) {
                true
            } else {
                motion.expanded
            };
            if motion.expanded != expand {
                motion = ChatReveal {
                    expanded: expand,
                    from: fraction,
                    started: now,
                };
                ui.data_mut(|d| d.insert_temp(key, motion));
            }
        }
        if fraction != if motion.expanded { 1. } else { 0. } {
            ui.ctx().request_repaint();
        }
        self.chat_panel(ui, Some(id), false, None);
    }
}
