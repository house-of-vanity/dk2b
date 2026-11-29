use super::*;
use crate::model::{OverlayPlan, ReplayRun};

/// A frozen view of one packet. Periodic live updates and seeks in the main
/// window never replace its inputs. Only an explicit Refresh captures a new one.
pub(super) struct ArchiveOverlay {
    view: UiSnapshot,
    match_id: i64,
    cursor: ReviewCursor,
    hero: String,
    clock: Option<f64>,
    recorded: Option<OverlayPlan>,
    simulated: Option<OverlayPlan>,
    source: Source,
    request_id: Option<String>,
    pending: bool,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Recorded,
    Simulated,
}

fn cursor(detail: &MatchDetail) -> ReviewCursor {
    ReviewCursor {
        packet_id: detail.packet_id,
        requested_clock: detail.requested_clock,
    }
}

fn observed_hero(detail: &MatchDetail) -> &str {
    detail.latest["hero"]["name"].as_str().unwrap_or("")
}

impl ArchiveOverlay {
    fn capture(detail: &MatchDetail) -> Self {
        let recorded = detail.replay.recorded.clone();
        Self {
            view: UiSnapshot {
                protocol_version: crate::model::PROTOCOL_VERSION,
                live_match_id: Some(detail.summary.id),
                live: Some(detail.latest.clone()),
                farm: detail.replay.farm,
                metrics: detail.replay.metrics.clone(),
                teammates: detail.teammates.clone(),
                overlay_plan: recorded.clone(),
                ..Default::default()
            },
            match_id: detail.summary.id,
            cursor: cursor(detail),
            hero: observed_hero(detail).to_owned(),
            clock: detail.clock,
            recorded,
            simulated: detail.replay.simulated.clone(),
            source: Source::Recorded,
            request_id: None,
            pending: false,
            error: None,
        }
    }

    fn select(&mut self, source: Source) {
        self.source = source;
        self.view.overlay_plan = match source {
            Source::Recorded => self.recorded.clone(),
            Source::Simulated => self.simulated.clone(),
        };
    }

    fn matches(&self, detail: &MatchDetail) -> bool {
        self.match_id == detail.summary.id && self.cursor == cursor(detail)
    }

    fn refresh(&mut self, detail: &MatchDetail) -> ClientCommand {
        *self = Self::capture(detail);
        self.select(Source::Simulated);
        let request_id = uuid::Uuid::new_v4().to_string();
        self.request_id = Some(request_id.clone());
        self.pending = true;
        ClientCommand::SimulateOverlay {
            request_id,
            match_id: self.match_id,
            cursor: self.cursor,
        }
    }

    pub(super) fn receive(&mut self, run: &ReplayRun) {
        if self.request_id.as_deref() != Some(&run.request_id)
            || self.match_id != run.match_id
            || self.cursor != run.cursor
        {
            return;
        }
        self.pending = run.pending;
        self.error.clone_from(&run.error);
        if !run.pending {
            self.request_id = None;
            if let Some(plan) = &run.plan {
                self.simulated = Some(plan.clone());
                if self.source == Source::Simulated {
                    self.view.overlay_plan = Some(plan.clone());
                }
            }
        }
    }

    pub(super) fn interrupted(&mut self, error: &str) {
        if self.pending {
            self.pending = false;
            self.error = Some(error.to_owned());
        }
    }

    fn header(
        &mut self,
        ui: &mut egui::Ui,
        selected: Option<&MatchDetail>,
        catalog: &crate::chat_text::ChatText,
    ) -> bool {
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            ui.heading(hero_name(&self.hero, catalog, lang(ui)));
            if let Some(clock) = self.cursor.requested_clock.or(self.clock) {
                ui.monospace(clock_label(clock));
            }
            ui.weak(localized_format!(
                ui,
                "Match #{}",
                "Матч №{}",
                self.match_id
            ));
        });
        if let (Some(requested), Some(observed)) = (self.cursor.requested_clock, self.clock)
            && requested != observed
        {
            ui.weak(localized_format!(
                ui,
                "Snapshot at {}",
                "Снимок на {}",
                clock_label(observed)
            ));
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(
                    self.source == Source::Recorded,
                    tr(ui, "Recorded", "Запись"),
                )
                .clicked()
            {
                self.select(Source::Recorded);
            }
            let available = self.simulated.is_some() || self.pending || self.error.is_some();
            if ui
                .add_enabled(
                    available,
                    egui::Button::selectable(
                        self.source == Source::Simulated,
                        tr(ui, "Simulation", "Пересчёт"),
                    ),
                )
                .clicked()
            {
                self.select(Source::Simulated);
            }
            ui.separator();
            let can_refresh = selected.is_some_and(|d| !self.pending || !self.matches(d));
            let label = format!(
                "{} {}",
                crate::phosphor::glyph("arrow-clockwise"),
                tr(ui, "Refresh", "Обновить")
            );
            refresh = ui
                .add_enabled(can_refresh, egui::Button::new(label))
                .on_hover_text(tr(
                    ui,
                    "Recalculate the moment selected in Saved matches",
                    "Пересчитать момент, выбранный в истории матчей",
                ))
                .clicked();
            if self.pending {
                ui.add(egui::Spinner::new().size(15.));
            }
        });
        if let Some(selected) = selected.filter(|d| !self.matches(d)) {
            let hero = hero_name(observed_hero(selected), catalog, lang(ui));
            let clock = selected
                .requested_clock
                .or(selected.clock)
                .map(clock_label)
                .unwrap_or_else(|| "—".into());
            let id = selected.summary.id;
            ui.weak(localized_format!(
                ui,
                "Selected in history: {hero} · #{id} · {clock}",
                "Выбрано в истории: {hero} · №{id} · {clock}"
            ));
        }
        if self.source == Source::Simulated
            && let Some(error) = &self.error
            && self
                .view
                .overlay_plan
                .as_ref()
                .and_then(|p| p.error.as_ref())
                != Some(error)
        {
            ui.colored_label(Color32::LIGHT_RED, diagnostic(lang(ui), error));
        }
        refresh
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
            ctx.send_viewport_cmd_to(
                egui::ViewportId::from_hash_of("dk2b_archive"),
                egui::ViewportCommand::Focus,
            );
        } else {
            self.archive_overlay = Some(ArchiveOverlay::capture(detail));
        }
    }

    pub(super) fn archive_viewport(&mut self, ctx: &egui::Context) {
        let title = i18n::current(ctx).pick("dk2b · Archive overlay", "dk2b · Архивный оверлей");
        let builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_transparent(false)
            .with_inner_size([430.0, 580.0])
            .with_min_inner_size([285.0, 230.0]);
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("dk2b_archive"),
            builder,
            |ctx, _| {
                if ctx.input(|i| i.viewport().close_requested()) {
                    self.archive_overlay = None;
                    return;
                }
                self.archive_panel(ctx);
                self.chat_text.show_active_card(ctx, &mut self.icons);
            },
        );
    }

    pub(super) fn archive_panel(&mut self, ctx: &egui::Context) {
        let selected = self
            .snapshot
            .as_ref()
            .and_then(|s| s.selected.as_ref())
            .filter(|d| self.selected_cursor_ready(d));
        let Some(window) = &mut self.archive_overlay else {
            return;
        };
        let ai_enabled = self.snapshot.as_ref().is_some_and(|s| s.overlay_ai_enabled);
        let mut refresh = false;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .fill(Color32::from_rgb(18, 25, 35))
                    .inner_margin(12),
            )
            .show(ctx, |ui| {
                refresh = window.header(ui, selected, &self.chat_text);
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt((
                        "archive_dashboard",
                        window.match_id,
                        window.cursor.packet_id,
                    ))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        crate::overlay_dashboard::show_replay(
                            ui,
                            &window.view,
                            &mut self.icons,
                            &self.chat_text,
                            window.cursor.requested_clock.or(window.clock),
                        );
                        if window.source == Source::Recorded && window.recorded.is_none() {
                            ui.weak(tr(
                                ui,
                                "No purchase or combo plan was recorded at this moment.",
                                "Для этого момента план покупок и связка не сохранены.",
                            ));
                        }
                        if !ai_enabled {
                            ui.weak(tr(
                                ui,
                                "AI is off in Settings.",
                                "ИИ выключен в настройках.",
                            ));
                        }
                    });
            });
        if refresh && let Some(selected) = selected {
            if ai_enabled {
                let command = window.refresh(selected);
                if self.tx.send(command).is_err() {
                    window.interrupted("Daemon connection worker stopped");
                }
            } else {
                *window = ArchiveOverlay::capture(selected);
            }
            ctx.request_repaint();
        }
    }
}
