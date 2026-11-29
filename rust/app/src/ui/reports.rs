use super::*;
use crate::{
    model::{ReportDraft, ReportStatus},
    phosphor::glyph,
};

#[derive(Default)]
pub(super) struct State {
    open: bool,
    draft: Option<ReportDraft>,
    clock: Option<f64>,
    awaiting: Option<String>,
}

impl State {
    fn select(&mut self, detail: &MatchDetail, snapshot: &UiSnapshot) {
        let cursor = ReviewCursor {
            packet_id: detail.packet_id,
            requested_clock: detail.requested_clock,
        };
        if self.draft.as_ref().is_some_and(|d| {
            d.match_id == detail.summary.id
                && d.cursor == cursor
                && !snapshot.report_delivery.as_ref().is_some_and(|r| {
                    r.draft.report_id == d.report_id && r.status == ReportStatus::Sent
                })
        }) {
            return;
        }
        self.clock = cursor.requested_clock.or(detail.clock);
        self.draft = Some(
            snapshot
                .report_delivery
                .as_ref()
                .filter(|d| {
                    d.status != ReportStatus::Sent
                        && d.draft.match_id == detail.summary.id
                        && d.draft.cursor == cursor
                })
                .map_or_else(
                    || ReportDraft {
                        report_id: uuid::Uuid::new_v4().to_string(),
                        match_id: detail.summary.id,
                        cursor,
                        comment: String::new(),
                        include_chat: true,
                    },
                    |d| d.draft.clone(),
                ),
        );
    }
}

impl BuddyApp {
    pub(super) fn report_updates(&mut self, snapshot: &UiSnapshot, ctx: &egui::Context) {
        if self.settings_ui.pending_endpoint.as_ref() == Some(&snapshot.report_endpoint)
            && !snapshot.health.db_path.is_empty()
        {
            self.settings_ui.pending_endpoint = None;
            self.toasts
                .success("Report settings saved", "Настройки отчётов сохранены");
        }
        if let Some(id) = &self.report_ui.awaiting {
            if let Some(delivery) = snapshot
                .report_delivery
                .as_ref()
                .filter(|d| &d.draft.report_id == id)
            {
                match delivery.status {
                    ReportStatus::Sent => {
                        self.toasts.success("Report delivered", "Отчёт доставлен");
                        if self
                            .report_ui
                            .draft
                            .as_ref()
                            .is_some_and(|draft| &draft.report_id == id)
                        {
                            self.report_ui.draft = None;
                            self.report_ui.open = false;
                        }
                        self.report_ui.awaiting = None;
                    }
                    ReportStatus::Failed => {
                        let language = i18n::current(ctx);
                        let detail = delivery.error.as_deref().unwrap_or_default();
                        self.toasts.error(format!(
                            "{} · {detail}",
                            language.pick("Report delivery failed", "Не удалось отправить отчёт")
                        ));
                        self.report_ui.awaiting = None;
                    }
                    _ => {}
                }
            } else if snapshot.error.is_some() {
                self.report_ui.awaiting = None;
            }
        }
    }

    pub(super) fn report_button(
        &mut self,
        ui: &mut egui::Ui,
        detail: &MatchDetail,
        supported: bool,
    ) {
        let l = lang(ui);
        let label = if ui.available_width() >= 280. {
            l.pick("Report", "Отчёт")
        } else {
            glyph("chat-circle")
        };
        let anchor = ui
            .add_enabled(supported, egui::Button::new(label).small())
            .on_hover_text(l.pick("Report this moment", "Отправить отчёт об этом моменте"));
        let Some(snapshot) = self.snapshot.as_ref() else {
            return;
        };
        if anchor.clicked() {
            self.report_ui.open = !self.report_ui.open;
            if self.report_ui.open {
                self.report_ui.select(detail, snapshot);
            }
        }
        if self
            .report_ui
            .draft
            .as_ref()
            .is_some_and(|d| d.match_id != detail.summary.id)
        {
            self.report_ui.open = false;
        }
        let Some(draft) = self.report_ui.draft.as_mut() else {
            return;
        };
        let delivery = snapshot
            .report_delivery
            .as_ref()
            .filter(|r| r.draft.report_id == draft.report_id);
        let failed = delivery.is_some_and(|record| record.status == ReportStatus::Failed);
        let pending = self.report_ui.awaiting.as_ref() == Some(&draft.report_id)
            || delivery.is_some_and(|r| {
                matches!(r.status, ReportStatus::Preparing | ReportStatus::Sending)
            });
        let sending_other = self
            .report_ui
            .awaiting
            .as_ref()
            .is_some_and(|id| id != &draft.report_id)
            || snapshot.report_delivery.as_ref().is_some_and(|r| {
                r.draft.report_id != draft.report_id
                    && matches!(r.status, ReportStatus::Preparing | ReportStatus::Sending)
            });
        let width = (ui.ctx().content_rect().width() - 24.).clamp(120., 350.);
        let mut submit = None;
        let mut settings = false;
        egui::Popup::from_response(&anchor)
            .id(anchor.id.with("report_form"))
            .open_bool(&mut self.report_ui.open)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::emath::RectAlign::BOTTOM_END)
            .layout(egui::Layout::top_down(egui::Align::Min))
            .width(width)
            .show(|ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.strong(l.pick("Match report", "Отчёт о матче"));
                    if let Some(clock) = self.report_ui.clock {
                        ui.weak(crate::history_row::clock_label(clock));
                    }
                });
                ui.add_enabled(
                    !pending && !failed,
                    egui::TextEdit::multiline(&mut draft.comment)
                        .desired_width(width)
                        .desired_rows(3)
                        .char_limit(4000)
                        .hint_text(l.pick(
                            "What happened at this moment?",
                            "Что произошло в этот момент?",
                        )),
                );
                ui.add_enabled(
                    !pending && !failed,
                    egui::Checkbox::new(
                        &mut draft.include_chat,
                        l.pick(
                            "Include my AI chat for this match",
                            "Приложить мою переписку с ИИ по матчу",
                        ),
                    ),
                );
                ui.small(l.pick(
                    "The full recorded match will be sent to the report server.",
                    "Вся запись матча будет отправлена на сервер отчётов.",
                ));
                // Reserve space so background progress does not move controls.
                let (fraction, label) = if pending {
                    match delivery.and_then(|r| r.progress) {
                        Some((sent, total)) if sent == total => (
                            1.0,
                            format!(
                                "{} · {} {}",
                                l.pick("Saving on server", "Сохранение на сервере"),
                                delivery
                                    .and_then(|r| r.waiting_since_ms)
                                    .map_or(0, |started| crate::model::now_ms()
                                        .saturating_sub(started)
                                        / 1000),
                                l.pick("s", "с")
                            ),
                        ),
                        Some((sent, total)) => (
                            sent as f32 / total.max(1) as f32,
                            format!(
                                "{} {:.0}% · {:.1}/{:.1} MiB",
                                l.pick("Sending", "Отправка"),
                                100.0 * sent as f64 / total.max(1) as f64,
                                sent as f64 / 1048576.0,
                                total as f64 / 1048576.0
                            ),
                        ),
                        None => (
                            0.0,
                            l.pick("Preparing and compressing…", "Подготовка и сжатие…")
                                .to_owned(),
                        ),
                    }
                } else {
                    (0.0, String::new())
                };
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .desired_width(width)
                        .text(label),
                );
                if let Some(error) = delivery.and_then(|r| r.error.as_deref()) {
                    ui.colored_label(egui::Color32::LIGHT_RED, diagnostic(l, error));
                }
                if snapshot.report_endpoint.is_empty() {
                    settings = ui
                        .button(l.pick("Set report server", "Указать сервер отчётов"))
                        .clicked();
                } else {
                    ui.horizontal_wrapped(|ui| {
                        if pending {
                            ui.spinner();
                            ui.label(if delivery.is_some_and(|r| r.waiting_since_ms.is_some()) {
                                l.pick("Verifying delivery…", "Проверка доставки…")
                            } else if delivery.is_none_or(|r| r.status == ReportStatus::Preparing) {
                                l.pick("Preparing…", "Подготовка…")
                            } else {
                                l.pick("Sending…", "Отправка…")
                            });
                        } else {
                            let same_server =
                                delivery.is_none_or(|r| r.endpoint == snapshot.report_endpoint);
                            let fits = draft.comment.len() <= dk2b_report_types::MAX_COMMENT_BYTES;
                            if !fits {
                                ui.colored_label(
                                    egui::Color32::LIGHT_RED,
                                    l.pick("Shorten the comment", "Сократите комментарий"),
                                );
                            }
                            let enabled = !sending_other
                                && !draft.comment.trim().is_empty()
                                && fits
                                && (!failed || same_server);
                            let label = if failed {
                                l.pick("Retry upload", "Повторить отправку")
                            } else {
                                l.pick("Send report", "Отправить отчёт")
                            };
                            if ui
                                .add_enabled(enabled, egui::Button::new(label))
                                .on_disabled_hover_text(if sending_other {
                                    l.pick(
                                        "Another report is being sent",
                                        "Отправляется другой отчёт",
                                    )
                                } else {
                                    ""
                                })
                                .clicked()
                            {
                                submit = Some(draft.clone());
                            }
                            if failed && ui.button(l.pick("New report", "Новый отчёт")).clicked()
                            {
                                draft.report_id = uuid::Uuid::new_v4().to_string();
                            }
                        }
                    });
                }
            });
        if let Some(draft) = submit {
            self.report_ui.awaiting = Some(draft.report_id.clone());
            self.send(ClientCommand::SendReport(draft));
        }
        if settings {
            self.report_ui.open = false;
            self.tab = Tab::Settings;
        }
    }
}
