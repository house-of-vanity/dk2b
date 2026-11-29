use super::{GREEN, diagnostic};
use crate::{i18n, phosphor::glyph};
use eframe::egui::{self, Color32, RichText};
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};

const LIFETIME: Duration = Duration::from_secs(7);
const LIMIT: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Success,
    Warning,
    Error,
}

#[derive(PartialEq, Hash)]
enum Message {
    Diagnostic(String),
    Localized(&'static str, &'static str),
}

struct Toast {
    kind: Kind,
    message: Message,
    created: Instant,
}

#[derive(Default)]
pub(super) struct Toasts {
    active: VecDeque<Toast>,
    // Repeated OS or socket failures should stay dismissed while the condition persists.
    recent_diagnostics: VecDeque<(u64, Instant)>,
}

impl Toasts {
    pub(super) fn warning(&mut self, text: String) {
        self.add(Kind::Warning, Message::Diagnostic(text), Instant::now());
    }
    pub(super) fn error(&mut self, text: String) {
        self.add(Kind::Error, Message::Diagnostic(text), Instant::now());
    }
    pub(super) fn success(&mut self, en: &'static str, ru: &'static str) {
        self.add(Kind::Success, Message::Localized(en, ru), Instant::now());
    }
    fn expire(&mut self, now: Instant) {
        self.active
            .retain(|toast| now.duration_since(toast.created) < LIFETIME);
    }
    fn add(&mut self, kind: Kind, message: Message, now: Instant) {
        self.expire(now);
        if matches!(message, Message::Diagnostic(_)) {
            let mut hasher = DefaultHasher::new();
            (kind, &message).hash(&mut hasher);
            let key = hasher.finish();
            self.recent_diagnostics
                .retain(|(_, at)| now.duration_since(*at) < LIFETIME);
            if let Some((_, at)) = self
                .recent_diagnostics
                .iter_mut()
                .find(|(id, _)| *id == key)
            {
                *at = now;
                return;
            }
            if self.recent_diagnostics.len() == 16 {
                self.recent_diagnostics.pop_front();
            }
            self.recent_diagnostics.push_back((key, now));
        }
        if self
            .active
            .iter()
            .any(|t| t.kind == kind && t.message == message)
        {
            return;
        }
        if self.active.len() == LIMIT {
            self.active.pop_front();
        }
        self.active.push_back(Toast {
            kind,
            message,
            created: now,
        });
    }
    pub(super) fn show(&mut self, ctx: &egui::Context) {
        self.expire(Instant::now());
        if self.active.is_empty() {
            return;
        }
        let language = i18n::current(ctx);
        let width = (ctx.content_rect().width() - 32.).clamp(80., 326.);
        let mut dismiss = None;
        egui::Area::new(egui::Id::new("desktop_notifications"))
            .order(egui::Order::Foreground)
            .movable(false)
            .anchor(egui::Align2::RIGHT_BOTTOM, [-12., -54.])
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                for (i, toast) in self.active.iter().enumerate() {
                    let (color, icon) = match toast.kind {
                        Kind::Success => (GREEN, "check"),
                        Kind::Warning => (Color32::from_rgb(237, 189, 105), "gear"),
                        Kind::Error => (Color32::LIGHT_RED, "x"),
                    };
                    let text = match &toast.message {
                        Message::Diagnostic(msg) => diagnostic(language, msg),
                        Message::Localized(en, ru) => language.pick(*en, *ru).to_owned(),
                    };
                    egui::Frame::popup(ui.style())
                        .inner_margin(8)
                        .show(ui, |ui| {
                            ui.set_width(width - 16.);
                            ui.horizontal_top(|ui| {
                                ui.colored_label(color, glyph(icon));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::TOP),
                                    |ui| {
                                        if ui
                                            .small_button(glyph("x"))
                                            .on_hover_text(language.pick("Dismiss", "Закрыть"))
                                            .clicked()
                                        {
                                            dismiss = Some(i);
                                        }
                                        ui.add(
                                            egui::Label::new(RichText::new(text).size(13.))
                                                .wrap()
                                                .halign(egui::Align::LEFT),
                                        );
                                    },
                                );
                            });
                        });
                }
            });
        if let Some(i) = dismiss {
            self.active.remove(i);
        }
        if let Some(next) = self.active.front() {
            ctx.request_repaint_after(LIFETIME.saturating_sub(next.created.elapsed()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queue_deduplicates_bounds_and_expires_without_restarting_timer() {
        let mut q = Toasts::default();
        let start = Instant::now();
        for msg in ["a", "b", "c", "d"] {
            q.add(Kind::Error, Message::Diagnostic(msg.into()), start);
        }
        q.add(
            Kind::Error,
            Message::Diagnostic("d".into()),
            start + Duration::from_secs(6),
        );
        assert_eq!(q.active.len(), 3);
        assert!(matches!(&q.active[0].message, Message::Diagnostic(s) if s == "b"));
        q.expire(start + LIFETIME);
        assert!(q.active.is_empty());
    }
}
