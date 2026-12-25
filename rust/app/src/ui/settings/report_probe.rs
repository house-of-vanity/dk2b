use eframe::egui::{Color32, Ui, vec2};
use std::{sync::mpsc, time::Duration};

type Result = std::result::Result<u128, String>;

#[derive(Default)]
pub(super) struct Probe {
    pending: Option<(String, mpsc::Receiver<Result>)>,
    result: Option<(String, Result)>,
}

impl Probe {
    pub(super) fn button(&mut self, ui: &mut Ui, draft: &str) {
        if let Some((id, rx)) = &self.pending {
            let outcome = match rx.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("Report check interrupted".into()))
                }
                Err(mpsc::TryRecvError::Empty) => None,
            };
            if let Some(outcome) = outcome {
                self.result = Some((id.clone(), outcome));
                self.pending = None;
            }
        }
        let pending = self.pending.is_some();
        let target = dk2b_report_wire::ReportTarget::parse(draft).ok();
        let l = super::lang(ui);
        if super::action(
            ui,
            if pending {
                "hourglass"
            } else {
                "arrow-counter-clockwise"
            },
            l.text(if pending {
                "Checking…"
            } else {
                "Connection status"
            }),
            !pending && target.is_some(),
        )
        .clicked()
        {
            let Some(target) = target else { return };
            let id = target.id();
            let (tx, rx) = mpsc::channel();
            self.result = None;
            self.pending = Some((id, rx));
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let result = (|| -> anyhow::Result<u128> {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    runtime.block_on(async {
                        let endpoint = tokio::time::timeout(
                            Duration::from_secs(5),
                            buddy_net::probe_endpoint(),
                        )
                        .await??;
                        let outcome = target.check(&endpoint).await;
                        endpoint.close().await;
                        Ok(outcome?.as_millis())
                    })
                })()
                .map_err(|error| format!("{error:#}"));
                let _ = tx.send(result);
                ctx.request_repaint();
            });
        }
        if self.pending.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }

    pub(super) fn status(&self, ui: &mut Ui, draft: &str) {
        let l = super::lang(ui);
        let key = dk2b_report_wire::ReportTarget::parse(draft)
            .ok()
            .map(|t| t.id());
        ui.allocate_ui(vec2(ui.available_width(), 16.), |ui| {
            if self
                .pending
                .as_ref()
                .is_some_and(|(id, _)| Some(id) == key.as_ref())
            {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.small(l.text("Checking…"));
                });
            } else if let Some((id, result)) = &self.result
                && Some(id) == key.as_ref()
            {
                match result {
                    Ok(ms) => {
                        ui.colored_label(Color32::LIGHT_GREEN, format!("OK · {ms} ms RTT"));
                    }
                    Err(error) => {
                        ui.colored_label(Color32::LIGHT_RED, l.text("Offline"))
                            .on_hover_text(error);
                    }
                }
            }
        });
    }
}
