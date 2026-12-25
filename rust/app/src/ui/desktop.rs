use super::*;
use crate::phosphor::glyph;
use buddy_widgets::shell;
use egui::{Align, Button, Frame, Layout, Stroke, Ui};

use dota_review::theme::{CANVAS, CRIMSON, EDGE, GOLD, INK, MINT, PAPER};
pub(super) use dota_review::theme::{
    OverviewColumn, SURFACE, add_display_font, display, overview_columns, surface, theme,
};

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
                at(4., 13.),
                at(4., 4.),
                at(13., 4.),
                at(18., 0.),
            ],
            Stroke::new(1.5_f32, GOLD),
        ));
        p.add(egui::Shape::line(
            vec![at(0., 5.), at(5., 0.)],
            Stroke::new(1_f32, EDGE),
        ));
        p.add(egui::Shape::closed_line(
            vec![at(1., 4.), at(4., 1.), at(6., 4.), at(4., 6.)],
            Stroke::new(1_f32, GOLD),
        ));
    }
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
                ui.menu_button(glyph("dots-three"), |ui| {
                    if ui
                        .button(format!("{}  {}", glyph("sign-out"), l.text("Exit DK2B")))
                        .clicked()
                    {
                        self.quit(ui.ctx());
                    }
                });
                if icon_action(ui, "gear", l.text("Settings"), true).clicked() {
                    self.tab = Tab::Settings;
                }
                ui.menu_button(
                    format!("{} {}", glyph("desktop"), glyph("caret-down")),
                    |ui| self.overlay_profile_menu(ui),
                )
                .response
                .on_hover_text(l.text("Overlay profile"));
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
                let at = |x: f32, y: f32| c + egui::vec2(x, y);
                p.add(egui::Shape::convex_polygon(
                    vec![at(-14., -12.), at(12., -15.), at(15., 12.), at(-12., 15.)],
                    Color32::from_rgb(125, 40, 34),
                    Stroke::new(1.2_f32, Color32::from_rgb(174, 96, 67)),
                ));
                p.add(egui::Shape::convex_polygon(
                    vec![at(-12., -6.), at(-7., -11.), at(12., 6.), at(7., 11.)],
                    CANVAS,
                    Stroke::NONE,
                ));
                p.add(egui::Shape::convex_polygon(
                    vec![at(3., -11.), at(10., -12.), at(8., -4.)],
                    CANVAS,
                    Stroke::NONE,
                ));
                p.add(egui::Shape::convex_polygon(
                    vec![at(-10., 10.), at(-4., 5.), at(-3., 12.)],
                    CANVAS,
                    Stroke::NONE,
                ));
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
                let exit = ui.add_sized(
                    shell::HEADER_TOOL,
                    Button::new(RichText::new(glyph("dots-three")).size(20.)).frame(false),
                );
                egui::Popup::menu(&exit.on_hover_text(l.text("Exit DK2B"))).show(|ui| {
                    if ui
                        .button(format!("{}  {}", glyph("sign-out"), l.text("Exit DK2B")))
                        .clicked()
                    {
                        self.quit(ui.ctx());
                        ui.close();
                    }
                });
                switcher(ui);
                let profile = ui.add_sized(
                    shell::HEADER_TOOL,
                    Button::new(
                        RichText::new(format!("{} {}", glyph("desktop"), glyph("caret-down")))
                            .size(15.),
                    )
                    .frame(false),
                );
                let profile = profile.on_hover_text(l.text("Overlay profile"));
                egui::Popup::menu(&profile).show(|ui| self.overlay_profile_menu(ui));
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
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.30);
                ui.heading(tr(ui, "Waiting for a match"));
                if ui.button(tr(ui, "History")).clicked() {
                    self.tab = Tab::History;
                    self.browsing_matches = true;
                }
            });
            return;
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(glyph("timer")).color(GOLD));
            ui.strong(crate::hud::game_clock(raw));
        });
        if let (Some(first), Some(last)) = (
            s.live_graphs.first().map(|p| p.clock),
            raw.pointer("/map/clock_time")
                .and_then(serde_json::Value::as_f64),
        ) {
            let heroes = s
                .live_combat
                .as_ref()
                .map(|c| c.heroes.clone())
                .unwrap_or_default();
            let label = ui.id().with("live_clock");
            let (seek, _) = super::timeline::rail(
                ui,
                [first, last],
                last,
                &s.live_timeline,
                &heroes,
                label,
                Some(super::timeline_analytics::Analytics {
                    items: &s.live_activity.items,
                    deaths: &s.live_death_analytics.deaths,
                    icons: &mut self.icons,
                    chat: &self.chat_text,
                    local_hero: raw
                        .pointer("/hero/name")
                        .and_then(serde_json::Value::as_str),
                }),
            );
            if let Some(clock) = seek.filter(|t| *t < last) {
                let target = MatchSelection {
                    id,
                    clock: Some(clock),
                };
                self.tab = Tab::History;
                self.browsing_matches = false;
                self.review_target = Some(target);
                self.send(target.command());
            }
        }
        self.overview_pane(ui, id, None, true, |app, ui| {
            let now = raw
                .pointer("/map/clock_time")
                .and_then(serde_json::Value::as_f64);
            let mut selected = None;
            overview_columns(ui, true, |ui, column| {
                if column == OverviewColumn::Stats {
                    surface().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        crate::hud::review_packet(ui, raw, &mut app.icons, &app.chat_text, false);
                    });
                    crate::overlay_dashboard::farm_summary(ui, &s);
                    app.scoreboard(ui, raw, &s.teammates, s.live_combat.as_ref(), now);
                    selected =
                        super::review_graphs::show(ui, &s.live_graphs, now, true).or(selected);
                } else if column == OverviewColumn::Recommendations {
                    selected = super::recommendation_log::show(
                        ui,
                        &s.live_recommendations,
                        now,
                        &mut app.icons,
                        &app.chat_text,
                    )
                    .or(selected);
                } else {
                    if column == OverviewColumn::MapWithLog {
                        selected = super::recommendation_log::compact(
                            ui,
                            &s.live_recommendations,
                            now,
                            &mut app.icons,
                            &app.chat_text,
                        )
                        .or(selected);
                    }
                    let grid = crate::overlay_dashboard::desktop_shop::Grid::new(ui);
                    if let Some(cmd) = crate::overlay_dashboard::desktop_shop::show(
                        ui,
                        &grid,
                        &s,
                        raw,
                        &mut app.icons,
                        &app.chat_text,
                        true,
                    ) {
                        app.send(cmd);
                    }
                    let started = s.matches.iter().find(|m| m.id == id).map(|m| m.first_seen);
                    let background = super::review_map::background(ui, raw, started);
                    let map_peers: Vec<_> = s
                        .teammates
                        .iter()
                        .map(|m| dota_review::scoreboard::Peer {
                            state: &m.frame.state,
                            team: &m.frame.team,
                            nickname: &m.nickname,
                            clock: m.frame.clock,
                            stale: m.stale,
                        })
                        .collect();
                    selected = super::review_activity::show(
                        ui,
                        &s.live_activity,
                        now,
                        true,
                        background.as_ref(),
                        dota_review::review_activity::MapPlayers {
                            vision: None,
                            raw,
                            peers: &map_peers,
                        },
                        &mut app.icons,
                        &app.chat_text,
                    )
                    .or(selected);
                    if !s.teammates.is_empty() {
                        egui::CollapsingHeader::new(tr(ui, "Teammates")).show(ui, |ui| {
                            crate::overlay_dashboard::teammates(
                                ui,
                                &s.teammates,
                                raw,
                                None,
                                &mut app.icons,
                                &app.chat_text,
                            );
                        });
                    }
                }
            });
            if let Some(clock) = selected.filter(|t| now.is_none_or(|n| *t < n)) {
                let target = MatchSelection {
                    id,
                    clock: Some(clock),
                };
                app.tab = Tab::History;
                app.browsing_matches = false;
                app.review_target = Some(target);
                app.send(target.command());
            }
        });
    }

    // The Dota plugin owns a floating AI conversation. It never replaces or resizes the match view.
    pub(super) fn overview_pane(
        &mut self,
        ui: &mut Ui,
        id: i64,
        review: Option<&MatchDetail>,
        fit_overview: bool,
        overview: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let pane = ui.available_rect_before_wrap();
        if pane.height() <= 0. || pane.width() <= 0. {
            return;
        }
        let key = egui::Id::new(("overview_chat_expanded", id, review.is_some()));
        let mut expanded = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
        let icon = egui::Rect::from_min_size(
            pane.right_bottom() - egui::vec2(37., 37.),
            egui::vec2(32., 32.),
        );
        let width = (pane.width() * 0.56)
            .clamp(220., 650.)
            .min((pane.width() - 12.).max(40.));
        let height = (pane.height() * 0.78)
            .clamp(150., 510.)
            .min((pane.height() - 12.).max(40.));
        let chat = egui::Rect::from_min_max(icon.max - egui::vec2(width, height), icon.max);
        let composer = desktop_composer_id(Some(id), review.is_some());
        let outside = ui.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !chat.contains(p) && !icon.contains(p))
        });
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if expanded && (escape || (outside && !egui::Popup::is_any_open(ui.ctx()))) {
            expanded = false;
            ui.memory_mut(|m| m.surrender_focus(composer));
        }
        // The dashboard gets the entire view, less its own tiny technical footer, regardless of chat state.
        let footer_h = 14_f32.min(pane.height());
        let footer =
            egui::Rect::from_min_max(egui::pos2(pane.left(), pane.bottom() - footer_h), pane.max);
        let area = egui::Rect::from_min_max(pane.min, egui::pos2(pane.right(), footer.top()));
        if let Some(raw) = review
            .map(|d| &d.latest)
            .or_else(|| self.snapshot.as_ref().and_then(|s| s.live.as_ref()))
        {
            let (label, tooltip) = super::review_map::technical_label(raw);
            ui.painter_at(footer).text(
                footer.left_center() + egui::vec2(4., 0.),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(10.),
                ui.visuals().weak_text_color(),
            );
            ui.interact(
                footer,
                ui.id().with("map-technical-footer"),
                egui::Sense::hover(),
            )
            .on_hover_text(tooltip);
        }
        if area.is_positive() && !fit_overview {
            let mut content = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("offline-analysis-content", id))
                    .max_rect(area)
                    .layout(Layout::top_down(Align::Min)),
            );
            content.shrink_clip_rect(area);
            content.set_width(area.width());
            content.set_max_height(area.height());
            overview(self, &mut content);
        } else if area.is_positive() {
            let fit_id = ui.id().with(("overview_fit", id, review.is_some()));
            let fit = dota_review::dashboard::fit(
                ui,
                area,
                fit_id,
                ("overview_content", id, review.is_some()),
                |content| overview(self, content),
            );
            #[cfg(test)]
            ui.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new("overview-fit-bounds"),
                    (area, fit.measured, fit.transform),
                )
            });
            #[cfg(not(test))]
            let _ = fit;
        }
        let anim = ui
            .ctx()
            .animate_bool_with_time(key.with("animation"), expanded, 0.12);
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                egui::Id::new("floating-chat-bounds"),
                (icon, chat, expanded, anim),
            )
        });
        if anim > 0.001 {
            let visible =
                egui::Rect::from_min_max(icon.min + (chat.min - icon.min) * anim, chat.max);
            let ctx = ui.ctx().clone();
            let mut collapse = false;
            egui::Area::new(key.with("floating-panel"))
                .fixed_pos(visible.min)
                .order(egui::Order::Foreground)
                .movable(false)
                .show(&ctx, |ui| {
                    let (r, _) = ui.allocate_exact_size(visible.size(), egui::Sense::click());
                    let p = ui.painter_at(r);
                    p.rect_filled(r, 7., dota_review::theme::CANVAS);
                    p.rect_stroke(
                        r,
                        7.,
                        egui::Stroke::new(1.0_f32, dota_review::theme::EDGE),
                        egui::StrokeKind::Inside,
                    );
                    let rect = chat.shrink(7.);
                    let mut body = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt(("overview_chat", id, review.is_some()))
                            .max_rect(rect)
                            .layout(Layout::top_down(Align::Min)),
                    );
                    body.set_clip_rect(visible.shrink(1.));
                    body.set_width(rect.width());
                    body.set_max_height(rect.height());
                    // Keep a stable conversation/composer ID during the reveal, not a new conversation.
                    collapse = self.chat_panel(&mut body, Some(id), Some(true), review);
                });
            if collapse {
                expanded = false;
                ui.memory_mut(|m| m.surrender_focus(composer));
            }
        } else {
            let ctx = ui.ctx().clone();
            let clicked = egui::Area::new(key.with("floating-button"))
                .fixed_pos(icon.min)
                .order(egui::Order::Foreground)
                .movable(false)
                .show(&ctx, |ui| {
                    let (r, response) = ui.allocate_exact_size(icon.size(), egui::Sense::click());
                    let p = ui.painter_at(r);
                    p.circle_filled(
                        r.center(),
                        r.width() * 0.49,
                        if response.hovered() {
                            dota_review::theme::SURFACE
                        } else {
                            dota_review::theme::INK
                        },
                    );
                    p.circle_stroke(
                        r.center(),
                        r.width() * 0.46,
                        egui::Stroke::new(1.0_f32, dota_review::theme::GOLD),
                    );
                    p.text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        glyph("chat-circle"),
                        egui::FontId::proportional(18.),
                        dota_review::theme::GOLD,
                    );
                    response
                        .on_hover_text(tr(ui, "Open match assistant"))
                        .clicked()
                })
                .inner;
            if clicked {
                expanded = true;
                ui.memory_mut(|m| m.request_focus(composer));
                ui.ctx().request_repaint();
            }
        }
        ui.data_mut(|d| d.insert_temp(key, expanded));
        ui.advance_cursor_after_rect(pane);
    }
}
