use super::*;
use std::sync::{Arc, Weak};

pub(crate) fn viewport_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("dk2b_archive")
}

pub(super) struct ArchiveOverlay {
    pub(super) view: Arc<UiSnapshot>,
    pub(super) pause: pause_review::PauseReview,
    pub(super) shop_expanded: bool,
    pub(super) block_state: std::collections::BTreeMap<String, bool>,
    source: Weak<UiSnapshot>,
    packet: i64,
    slots: usize,
    size: egui::Vec2,
}

impl ArchiveOverlay {
    fn capture(detail: &MatchDetail, source: &Arc<UiSnapshot>, expanded: bool) -> Self {
        let mut window = Self {
            view: Default::default(),
            pause: Default::default(),
            shop_expanded: expanded,
            block_state: Default::default(),
            source: Weak::new(),
            packet: 0,
            slots: 4,
            size: egui::vec2(300., 140.),
        };
        window.update(detail, source);
        window
    }
    fn update(&mut self, detail: &MatchDetail, source: &Arc<UiSnapshot>) {
        if self.source.ptr_eq(&Arc::downgrade(source)) {
            return;
        }
        if self.view.live_match_id != Some(detail.summary.id) {
            self.slots = 4;
        }
        if self.view.live_match_id != Some(detail.summary.id) || self.packet != detail.packet_id {
            self.pause = Default::default();
        }
        self.packet = detail.packet_id;
        self.source = Arc::downgrade(source);
        let health = crate::model::Health {
            db_path: source.health.db_path.clone(),
            ..Default::default()
        };
        self.view = Arc::new(UiSnapshot {
            protocol_version: crate::model::PROTOCOL_VERSION,
            live_match_id: Some(detail.summary.id),
            live: Some(detail.latest.clone()),
            farm: detail.replay.farm,
            metrics: detail.replay.metrics.clone(),
            teammates: detail.teammates.clone(),
            overlay_plan: detail.replay.recorded.clone(),
            language: source.language,
            health,
            ..Default::default()
        });
        for raw in self.view.live.iter().chain(
            self.view
                .teammates
                .iter()
                .filter(|p| !p.stale)
                .map(|p| &p.frame.state),
        ) {
            self.slots = self
                .slots
                .max(crate::readiness::spell_timing::visible_slots(&raw["abilities"]).len());
        }
    }
}

impl BuddyApp {
    pub(super) fn selected_cursor_ready(&self, detail: &MatchDetail) -> bool {
        detail.packet_id > 0
            && !self.seek_pending
            && self
                .review_target
                .is_none_or(|t| t.id == detail.summary.id && t.clock == detail.requested_clock)
    }
    pub(super) fn open_archive_overlay(&mut self, ctx: &egui::Context, detail: &MatchDetail) {
        if self.archive_overlay.is_some() {
            ctx.send_viewport_cmd_to(viewport_id(), egui::ViewportCommand::Focus);
        }
        if let Some(source) = &self.snapshot {
            self.archive_overlay = Some(ArchiveOverlay::capture(
                detail,
                source,
                self.prefs.shop_expanded,
            ));
        }
    }
    pub(super) fn archive_viewport(&mut self, ctx: &egui::Context) {
        let Some(window) = &self.archive_overlay else {
            return;
        };
        crate::overlay_scale::configure(ctx, viewport_id(), self.prefs.scale());
        let builder = egui::ViewportBuilder::default()
            .with_title(i18n::current(ctx).text("dk2b · Archive overlay"))
            .with_transparent(false)
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(window.size);
        ctx.show_viewport_immediate(viewport_id(), builder, |ctx, _| {
            if ctx.input(|i| i.viewport().close_requested()) {
                self.archive_overlay = None;
                return;
            }
            self.archive_panel(ctx);
            self.chat_text.show_active_card(ctx, &mut self.icons);
        });
    }
    pub(super) fn archive_panel(&mut self, ctx: &egui::Context) {
        let Some(mut window) = self.archive_overlay.take() else {
            return;
        };
        if let Some(source) = &self.snapshot {
            if let Some(detail) = source
                .selected
                .as_ref()
                .filter(|d| self.selected_cursor_ready(d))
            {
                window.update(detail, source);
            } else if source.selected.is_none()
                && !self.seek_pending
                && !source
                    .matches
                    .iter()
                    .any(|m| Some(m.id) == window.view.live_match_id)
            {
                return;
            }
        }
        window.pause.observe(&window.view, ctx, &self.chat_text);
        let width = self.prefs.overlay_width(window.slots);
        let margin = self.prefs.panel_margin();
        let bar = 18.;
        let mut close = false;
        egui::Area::new(egui::Id::new("archive_title"))
            .fixed_pos(egui::Pos2::ZERO)
            .movable(false)
            .show(ctx, |ui| {
                let (rect, drag) =
                    ui.allocate_exact_size(egui::vec2(width, bar), egui::Sense::drag());
                ui.painter()
                    .rect_filled(rect, 0., Color32::from_rgb(18, 25, 35));
                if drag.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                let clock = window
                    .view
                    .live
                    .as_ref()
                    .and_then(|r| r["map"]["clock_time"].as_f64())
                    .map(clock_label)
                    .unwrap_or_default();
                ui.painter().text(
                    rect.left_center() + egui::vec2(4., 0.),
                    egui::Align2::LEFT_CENTER,
                    format!("{}   {clock}", i18n::current(ctx).text("Archive overlay")),
                    egui::FontId::proportional(10.),
                    MUTED,
                );
                let hit = egui::Rect::from_min_max(
                    rect.right_top() - egui::vec2(20., 0.),
                    rect.right_bottom(),
                );
                let action = ui.put(
                    hit,
                    egui::Button::new(crate::phosphor::glyph("x")).frame(false),
                );
                close = action
                    .on_hover_text(i18n::current(ctx).text("Close"))
                    .clicked();
            });
        let panel = Self::hud_surface(
            ctx,
            egui::Id::new("archive_hud"),
            egui::pos2(0., bar),
            width - 2. * margin - 1.4,
            margin,
            1.,
            false,
            |ui| {
                self.render_overlay_view(ui, Some(&mut window));
            },
        );
        let bounds_key = egui::Id::new(("hud_bounds", ctx.viewport_id()));
        ctx.data_mut(|d| d.insert_temp(bounds_key, panel.response.rect));
        let size = egui::vec2(width, bar + panel.inner.y.ceil()) * self.prefs.scale();
        if (size - window.size).abs().max_elem() >= 1. {
            window.size = size;
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
        }
        if !close {
            self.archive_overlay = Some(window);
        }
    }
}
