use super::*;
use crate::phosphor::glyph;
use buddy_widgets::shell;
use egui::{Align, Button, Frame, Layout, Stroke, Ui};

// Dota's visual identity is separate from semantic status colors and from
// the shared Buddy host. Use the same library/header geometry as Ravenswatch.
const CANVAS: Color32 = Color32::from_rgb(20, 19, 20);
const INK: Color32 = Color32::from_rgb(29, 24, 24);
pub(super) const SURFACE: Color32 = Color32::from_rgb(39, 32, 32);
const EDGE: Color32 = Color32::from_rgb(101, 75, 58);
const GOLD: Color32 = Color32::from_rgb(233, 190, 129);
const PAPER: Color32 = Color32::from_rgb(240, 223, 199);
const CRIMSON: Color32 = Color32::from_rgb(92, 40, 35);
const MINT: Color32 = Color32::from_rgb(143, 224, 188);
pub(super) const TITLE_FAMILY: &str = "Dota Chronicle";

pub(super) fn display(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(TITLE_FAMILY.into()))
}

pub(super) fn add_display_font(fonts: &mut egui::FontDefinitions) {
    const NAME: &str = "cormorant_sc_semibold";
    fonts.font_data.insert(
        NAME.into(),
        egui::FontData::from_static(include_bytes!(
            "../../assets/cormorant-sc/CormorantSC-SemiBold.ttf"
        ))
        .into(),
    );
    let mut family = vec![NAME.into()];
    family.extend(fonts.families[&egui::FontFamily::Proportional].clone());
    fonts
        .families
        .insert(egui::FontFamily::Name(TITLE_FAMILY.into()), family);
}

pub(super) fn theme(style: &mut egui::Style) {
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

pub(super) fn header_frame(ctx: &egui::Context) -> Frame {
    Frame::new().fill(INK).inner_margin(egui::Margin::symmetric(
        shell::HEADER_MARGIN_X,
        shell::header_margin_y(ctx.content_rect().height()),
    ))
}
pub(super) fn content_frame(ctx: &egui::Context) -> Frame {
    Frame::new()
        .fill(CANVAS)
        .inner_margin(shell::content_margin(ctx.content_rect().height()))
}

// A narrow double-edged bronze frame with angular, braided corner accents.
// This is artwork only: the painter never creates interaction hit targets.
pub(super) fn ornamental_border(p: &egui::Painter, rect: egui::Rect) {
    if rect.width() < 38. || rect.height() < 38. {
        return;
    }
    let rect = rect.shrink(2.);
    p.rect_stroke(rect, 2., Stroke::new(1_f32, EDGE), egui::StrokeKind::Inside);
    for (corner, dx, dy) in [
        (rect.left_top(), 1., 1.),
        (rect.right_top(), -1., 1.),
        (rect.left_bottom(), 1., -1.),
        (rect.right_bottom(), -1., -1.),
    ] {
        let at = |x: f32, y: f32| corner + egui::vec2(x * dx, y * dy);
        p.add(egui::Shape::line(
            vec![
                at(0., 18.),
                at(6., 12.),
                at(6., 6.),
                at(12., 6.),
                at(18., 0.),
            ],
            Stroke::new(1.5_f32, GOLD),
        ));
        p.add(egui::Shape::line(
            vec![at(0., 10.), at(10., 0.)],
            Stroke::new(1_f32, EDGE),
        ));
        p.add(egui::Shape::closed_line(
            vec![at(4., 8.), at(8., 4.), at(12., 8.), at(8., 12.)],
            Stroke::new(1_f32, GOLD),
        ));
    }
}

pub(super) fn surface() -> Frame {
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1.0_f32, EDGE))
        .corner_radius(3)
        .inner_margin(6)
}

pub(super) fn primary(text: &str) -> Button<'_> {
    Button::new(RichText::new(text).strong().color(CANVAS)).fill(GOLD)
}

pub(super) fn match_columns(ui: &mut Ui, mut render: impl FnMut(&mut Ui, bool)) {
    let height = ui.available_height();
    let size = ui.ctx().content_rect().size();
    let sidebar = shell::library_width(size.x, size.y).min(ui.available_width() * 0.34);
    let layout = Layout::top_down(Align::Min);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(sidebar, height), layout, |ui| {
            ui.set_width(sidebar);
            render(ui, true);
        });
        ui.separator();
        ui.allocate_ui_with_layout(ui.available_size(), layout, |ui| render(ui, false));
    });
}

pub(super) fn icon_action(ui: &mut Ui, icon: &str, label: &str, enabled: bool) -> egui::Response {
    let symbol = glyph(icon);
    debug_assert!(!symbol.is_empty(), "missing action icon {icon}");
    let response = ui.add_enabled(
        enabled,
        Button::new(RichText::new(symbol).size(15.))
            .frame(false)
            .min_size(egui::vec2(23., 22.)),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if response.enabled() {
        response.on_hover_text(label)
    } else {
        response.on_disabled_hover_text(label)
    }
}

pub(super) fn text_action(ui: &mut Ui, icon: &str, label: &str, enabled: bool) -> egui::Response {
    ui.add_enabled(
        enabled,
        Button::new(format!("{}  {label}", glyph(icon))).frame(false),
    )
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
pub(super) struct ChatReveal {
    expanded: bool,
    from: f32,
    started: f64,
}

impl ChatReveal {
    fn key(ui: &Ui, id: i64, archive: bool) -> egui::Id {
        ui.id().with(("match_discussion", id, archive))
    }

    pub(super) fn read(ui: &Ui, id: i64, archive: bool) -> Self {
        ui.data(|d| d.get_temp(Self::key(ui, id, archive)))
            .unwrap_or_default()
    }

    pub(super) fn progress(self, ui: &Ui) -> f32 {
        self.fraction(ui.input(|i| i.time))
    }

    fn fraction(self, now: f64) -> f32 {
        let duration = if self.expanded { 0.200 } else { 0.100 };
        let t = ((now - self.started) / duration).clamp(0., 1.) as f32;
        let target = if self.expanded { 1. } else { 0. };
        egui::lerp(self.from..=target, egui::emath::easing::cubic_in_out(t))
    }
}

impl BuddyApp {
    pub(super) fn top_bar(&mut self, ui: &mut Ui) {
        self.hosted_top_bar(ui, None);
    }

    pub(super) fn hosted_top_bar(
        &mut self,
        ui: &mut Ui,
        switcher: Option<&mut dyn FnMut(&mut Ui)>,
    ) {
        if let Some(switcher) = switcher {
            self.game_header(ui, switcher);
            return;
        }
        let l = lang(ui);
        ui.horizontal(|ui| {
            {
                ui.label(RichText::new("DK2B").strong().size(16.).color(MINT));
                ui.label(
                    RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                        .small()
                        .color(MUTED),
                );
                ui.separator();
            }
            for (tab, icon, key) in [
                (Tab::Live, "lightning", "Game"),
                (Tab::History, "clock-counter-clockwise", "History"),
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
                        Stroke::new(2.0_f32, GOLD),
                    );
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_action(ui, "gear", l.text("Settings"), true).clicked() {
                    self.tab = Tab::Settings;
                }
                ui.menu_button("⋯", |ui| {
                    self.overlay_profile_menu(ui);
                    ui.separator();
                    if ui
                        .button(format!("{}  {}", glyph("sign-out"), l.text("Exit DK2B")))
                        .clicked()
                    {
                        self.quit(ui.ctx());
                    }
                });
                Self::opacity_control(ui, &mut self.prefs.opacity);
                switch(ui, &mut self.overlay, l.text("Overlay")).on_hover_text(
                    crate::plugin::controls(ui.ctx())
                        .map_or_else(|| "Alt+D".to_owned(), |(n, _)| n[0].clone()),
                );
            });
        });
    }

    fn game_header(&mut self, ui: &mut Ui, switcher: &mut dyn FnMut(&mut Ui)) {
        let l = lang(ui);
        // Match Raven's crown margins, gap, tab group and 36-point tool targets.
        ui.spacing_mut().item_spacing = shell::HEADER_GAP.into();
        ui.spacing_mut().button_padding = egui::vec2(11., 6.);
        ui.horizontal(|ui| {
            if ui.available_width() >= shell::CREST_MIN_WIDTH {
                let (r, _) =
                    ui.allocate_exact_size(shell::HEADER_CREST.into(), egui::Sense::hover());
                let c = r.center();
                let p = ui.painter();
                let stone = egui::Rect::from_center_size(c, egui::vec2(27., 27.));
                p.rect(
                    stone,
                    2.,
                    CRIMSON,
                    Stroke::new(1.2_f32, GOLD),
                    egui::StrokeKind::Inside,
                );
                for (a, b) in [
                    ((-8., 9.), (8., -9.)),
                    ((-9., -7.), (-3., -4.)),
                    ((3., 4.), (9., 7.)),
                ] {
                    p.line_segment(
                        [c + egui::vec2(a.0, a.1), c + egui::vec2(b.0, b.1)],
                        Stroke::new(2.5_f32, GOLD),
                    );
                }
            }
            let (tabs, _) =
                ui.allocate_exact_size(shell::HEADER_TAB_GROUP.into(), egui::Sense::hover());
            ui.painter().rect(
                tabs,
                5.,
                CANVAS,
                Stroke::new(1_f32, EDGE),
                egui::StrokeKind::Inside,
            );
            for (i, (tab, key)) in [(Tab::Live, "Game"), (Tab::History, "History")]
                .into_iter()
                .enumerate()
            {
                let active = self.tab == tab;
                let rect = egui::Rect::from_min_size(
                    tabs.min + egui::vec2(3. + i as f32 * 120., 3.),
                    egui::vec2(118., 36.),
                );
                let button = Button::new(
                    RichText::new(l.text(key))
                        .font(display(18.))
                        .color(if active { GOLD } else { PAPER }),
                )
                .fill(if active {
                    CRIMSON
                } else {
                    Color32::TRANSPARENT
                })
                .stroke(if active {
                    Stroke::new(1_f32, EDGE)
                } else {
                    Stroke::NONE
                })
                .corner_radius(3);
                if ui
                    .put(rect, button)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.tab = tab;
                    if tab == Tab::History {
                        self.browsing_matches = true;
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                switcher(ui);
                let menu = ui.add_sized(
                    shell::HEADER_TOOL,
                    Button::new(RichText::new(glyph("dots-three")).size(20.)).frame(false),
                );
                menu.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, l.text("Overlay"))
                });
                let menu = menu.on_hover_text(l.text("Overlay"));
                egui::Popup::menu(&menu).show(|ui| {
                    self.overlay_profile_menu(ui);
                    ui.separator();
                    if ui
                        .button(format!("{}  {}", glyph("sign-out"), l.text("Exit DK2B")))
                        .clicked()
                    {
                        self.quit(ui.ctx());
                        ui.close();
                    }
                });
                let toggle = ui.add_sized(
                    shell::HEADER_TOOL,
                    Button::new(
                        RichText::new(glyph("eye"))
                            .size(20.)
                            .color(if self.overlay { GOLD } else { MUTED }),
                    )
                    .selected(self.overlay),
                );
                toggle.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::Checkbox,
                        true,
                        self.overlay,
                        l.text("Overlay"),
                    )
                });
                if toggle.on_hover_text(l.text("Overlay")).clicked() {
                    self.overlay = !self.overlay;
                }
                let drop = ui.add_sized(
                    shell::HEADER_TOOL,
                    Button::new(RichText::new(glyph("drop")).size(20.)).frame(false),
                );
                drop.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        l.text("Transparency"),
                    )
                });
                egui::Popup::from_toggle_button_response(
                    &drop.on_hover_text(l.text("Transparency")),
                )
                .show(|ui| {
                    Self::opacity_control(ui, &mut self.prefs.opacity);
                });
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
            if ui.available_width() >= 760. {
                match_columns(ui, |ui, sidebar| {
                    if sidebar {
                        self.match_list(ui, &s);
                    } else {
                        ui.with_layout(Layout::top_down(Align::Center), |ui| {
                            ui.add_space(ui.available_height() * 0.30);
                            ui.heading(tr(ui, "Waiting for a match"));
                            ui.label(tr(ui, "Select a recording to review or discuss it."));
                            if ui.button(tr(ui, "History")).clicked() {
                                self.tab = Tab::History;
                                self.browsing_matches = true;
                            }
                        });
                    }
                });
                return;
            }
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
        if ui.available_width() >= 940. {
            match_columns(ui, |ui, sidebar| {
                if sidebar {
                    surface().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        crate::overlay_dashboard::team_overview(
                            ui,
                            &s,
                            raw,
                            &mut self.icons,
                            &self.chat_text,
                            None,
                        );
                    });
                } else {
                    self.live_detail(ui, &s, raw, id, false);
                }
            });
        } else {
            self.live_detail(ui, &s, raw, id, true);
        }
    }

    fn live_detail(
        &mut self,
        ui: &mut Ui,
        s: &UiSnapshot,
        raw: &serde_json::Value,
        id: i64,
        team_popup: bool,
    ) {
        let motion = ChatReveal::read(ui, id, false);
        let fraction = motion.progress(ui);
        let hero = surface()
            .inner_margin(egui::Margin::symmetric(6, 3))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(glyph("timer")).color(MUTED));
                    ui.monospace(crate::hud::game_clock(raw));
                    if team_popup {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let open = ui.button(format!("{}  {}", glyph("users"), tr(ui, "Team")));
                            egui::Popup::from_toggle_button_response(&open)
                                .width(340.)
                                .show(|ui| {
                                    crate::overlay_dashboard::team_overview(
                                        ui,
                                        s,
                                        raw,
                                        &mut self.icons,
                                        &self.chat_text,
                                        None,
                                    );
                                });
                        });
                    }
                });
                crate::hud::packet(
                    ui,
                    raw,
                    Some(&s.health),
                    &mut self.icons,
                    &self.chat_text,
                    fraction,
                );
            })
            .response
            .rect;

        let area = ui.available_rect_before_wrap();
        let grid = crate::overlay_dashboard::desktop_shop::Grid::new(ui);
        let shop_height = grid.height();
        {
            let full = egui::Rect::from_min_size(area.min, egui::vec2(area.width(), shop_height));
            let mut shop = ui.new_child(egui::UiBuilder::new().id_salt("shop").max_rect(full));
            shop.shrink_clip_rect(area);
            if let Some(cmd) = crate::overlay_dashboard::desktop_shop::show(
                &mut shop,
                &grid,
                s,
                raw,
                &mut self.icons,
                &self.chat_text,
                fraction == 0.,
            ) {
                self.send(cmd);
            }
        }
        self.match_discussion(ui, id, None, motion, hero, shop_height);
    }

    pub(super) fn match_discussion(
        &mut self,
        ui: &mut Ui,
        id: i64,
        review: Option<&MatchDetail>,
        motion: ChatReveal,
        hero: egui::Rect,
        background_height: f32,
    ) {
        let pane = ui.available_rect_before_wrap();
        let fraction = motion.progress(ui);
        let inset = pane.width() * 0.05;
        let mut chat = pane.shrink2(egui::vec2(inset, 0.));
        let offset =
            (background_height + ui.spacing().item_spacing.y).min((pane.height() - 68.).max(0.));
        chat.min.y += offset * (1. - fraction);
        let mut body = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("discussion", id, review.is_some()))
                .max_rect(chat)
                .sense(egui::Sense::click()),
        );
        body.shrink_clip_rect(chat);
        let toggle = surface()
            .inner_margin(5)
            .show(&mut body, |ui| {
                ui.set_min_size(ui.available_size());
                self.chat_panel(ui, Some(id), Some(motion.expanded), review)
            })
            .inner;
        let composer = desktop_composer_id(Some(id), review.is_some());
        let input = ui.ctx().read_response(composer);
        let mut expanded = motion.expanded;
        if !egui::Popup::is_any_open(ui.ctx()) {
            let click_in_chat =
                ui.input(|i| i.pointer.primary_clicked()) && ui.rect_contains_pointer(chat);
            if toggle {
                expanded = !motion.expanded;
            } else if click_in_chat {
                expanded = true;
            } else if ui.input(|i| i.pointer.primary_clicked()) {
                if ui.rect_contains_pointer(hero) || ui.rect_contains_pointer(pane) {
                    expanded = false;
                }
            } else if input.as_ref().is_some_and(|r| r.gained_focus()) {
                expanded = true;
            }
            if expanded
                && (click_in_chat || toggle)
                && let Some(input) = input.filter(|r| r.enabled())
            {
                input.request_focus();
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                expanded = false;
                ui.memory_mut(|m| m.surrender_focus(composer));
            }
        }
        if expanded != motion.expanded {
            let next = ChatReveal {
                expanded,
                from: fraction,
                started: ui.input(|i| i.time),
            };
            let key = ChatReveal::key(ui, id, review.is_some());
            ui.data_mut(|d| d.insert_temp(key, next));
        }
        if fraction != if expanded { 1. } else { 0. } {
            ui.ctx().request_repaint();
        }
        ui.advance_cursor_after_rect(pane);
    }
}
