use super::*;

#[derive(Default)]
pub(super) struct Editor {
    open: bool,
    id: String,
    match_id: i64,
    clock: Option<f64>,
    comment: String,
    focus: bool,
    was_focused: bool,
}
impl BuddyApp {
    pub(super) fn dev_mode(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|s| s.dev_mode)
    }
    pub(super) fn close_dev_note(&mut self) {
        if self.dev_note.open {
            self.send(ClientCommand::FinishDevNote(self.dev_note.id.clone()));
            self.dev_note.open = false;
        }
    }
    pub(super) fn dev_note_button(&mut self, ctx: &egui::Context, bounds: egui::Rect) {
        if !self.dev_mode() {
            self.close_dev_note();
            return;
        }
        let l = i18n::current(ctx);
        let anchor = egui::Area::new(egui::Id::new("dev_beta_badge"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(bounds.right() - 15., bounds.top() + 1.))
            .movable(false)
            .constrain(false)
            .show(ctx, |ui| {
                ui.spacing_mut().button_padding = egui::Vec2::ZERO;
                ui.add_enabled(
                    self.interactive
                        && self
                            .snapshot
                            .as_ref()
                            .is_some_and(|s| s.live_match_id.is_some()),
                    egui::Button::new(
                        egui::RichText::new("β")
                            .size(12.)
                            .color(egui::Color32::from_rgb(255, 195, 95)),
                    )
                    .frame(false)
                    .min_size(egui::vec2(13., 13.)),
                )
                .on_hover_text(l.text("Developer note · click to mark this moment"))
            })
            .inner;
        if anchor.clicked() {
            self.close_dev_note();
            if let Some(s) = self.snapshot.as_ref() {
                if let Some(match_id) = s.live_match_id {
                    let clock = s
                        .live
                        .as_ref()
                        .and_then(|v| v["map"]["clock_time"].as_f64());
                    let id = uuid::Uuid::new_v4().to_string();
                    self.send(ClientCommand::SaveDevNote {
                        id: id.clone(),
                        match_id,
                        clock,
                        comment: String::new(),
                    });
                    self.dev_note = Editor {
                        open: true,
                        id,
                        match_id,
                        clock,
                        comment: String::new(),
                        focus: true,
                        was_focused: false,
                    };
                }
            }
        }
        if !self.interactive {
            self.close_dev_note();
        }
        if !self.dev_note.open {
            return;
        }
        let (mut cancel, mut close, mut changed) = (false, false, false);
        let editor = &mut self.dev_note;
        let popup = crate::overlay_tooltip::interactive(
            ctx,
            anchor.rect,
            egui::Id::new("developer_note_editor"),
            |ui| {
                ui.horizontal(|ui| {
                    ui.strong(l.text("Developer note"));
                    if let Some(clock) = editor.clock {
                        ui.monospace(clock_label(clock));
                    }
                });
                let field = ui.add(
                    egui::TextEdit::multiline(&mut editor.comment)
                        .id_salt("developer_note_text")
                        .desired_rows(3)
                        .desired_width(ui.available_width())
                        .char_limit(2000)
                        .hint_text(l.text("Comment (optional)")),
                );
                if editor.focus {
                    field.request_focus();
                    editor.focus = false;
                }
                if ui.input(|i| i.focused) {
                    editor.was_focused = true;
                } else if editor.was_focused {
                    close = true;
                }
                changed |= field.changed();
                ui.horizontal(|ui| {
                    cancel = ui.button(l.text("Cancel note")).clicked();
                    close |= ui.button(l.text("Done")).clicked();
                });
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
            },
        );
        if changed {
            self.send(ClientCommand::SaveDevNote {
                id: self.dev_note.id.clone(),
                match_id: self.dev_note.match_id,
                clock: self.dev_note.clock,
                comment: self.dev_note.comment.clone(),
            });
        }
        if cancel {
            self.send(ClientCommand::DeleteDevNote(self.dev_note.id.clone()));
            self.dev_note.open = false;
        }
        if close {
            self.close_dev_note();
        }
        if ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer.interact_pos().is_some_and(|p| {
                    !anchor.rect.contains(p) && popup.is_some_and(|r| !r.contains(p))
                })
        }) {
            self.close_dev_note();
        }
    }
}
