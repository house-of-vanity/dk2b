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
    pub(super) fn finish_dev_note_view(&mut self, ctx: &egui::Context) {
        if ctx.data(|d| d.get_temp::<u64>(egui::Id::new("dev_note_rendered")))
            != Some(ctx.cumulative_frame_nr())
        {
            self.close_dev_note();
        }
    }
    pub(super) fn dev_mode(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|s| s.dev_mode)
    }
    pub(super) fn close_dev_note(&mut self) {
        if self.dev_note.open {
            self.send(ClientCommand::FinishDevNote(self.dev_note.id.clone()));
            self.dev_note.open = false;
        }
    }
    pub(super) fn dev_note_block(&mut self, ui: &mut egui::Ui, preview: bool, interactive: bool) {
        let ctx = ui.ctx().clone();
        if !preview {
            let frame = ctx.cumulative_frame_nr();
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("dev_note_rendered"), frame));
        }
        let size = egui::vec2(18., 20.);
        if !self.dev_mode() && !preview {
            ui.allocate_space(size);
            self.close_dev_note();
            return;
        }
        let l = i18n::current(&ctx);
        let live_match = self.snapshot.as_ref().and_then(|s| s.live_match_id);
        if !preview
            && self.dev_note.open
            && (live_match != Some(self.dev_note.match_id) || !interactive)
        {
            self.close_dev_note();
        }
        let available = !preview && live_match.is_some() && interactive;
        let hint = if live_match.is_none() {
            "Waiting for a match"
        } else if !interactive {
            "Alt+I · Use overlay"
        } else {
            "Developer note · click to mark this moment"
        };
        let anchor = ui
            .scope(|ui| {
                ui.spacing_mut().button_padding = egui::Vec2::ZERO;
                ui.spacing_mut().interact_size = size;
                ui.add_sized(
                    size,
                    egui::Button::new(egui::RichText::new("β").size(13.).color(
                        if available || preview {
                            egui::Color32::from_rgb(255, 195, 95)
                        } else {
                            MUTED
                        },
                    ))
                    .frame(false)
                    .sense(if preview {
                        egui::Sense::hover()
                    } else {
                        egui::Sense::click()
                    }),
                )
            })
            .inner;
        if preview {
            anchor.on_hover_text(l.text("Report button"));
            return;
        }
        let pressed_open = anchor.id.with("pressed_with_note_open");
        if anchor.is_pointer_button_down_on() && ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.data_mut(|d| d.insert_temp(pressed_open, self.dev_note.open));
        }
        // Native focus can leave the editor on mouse-down, before the button
        // receives mouse-up. Closing the existing note must still be one action.
        let click_frame = anchor.id.with("handled_click_frame");
        let frame = ctx.cumulative_frame_nr();
        if anchor.clicked() && ctx.data(|d| d.get_temp::<u64>(click_frame)) != Some(frame) {
            ctx.data_mut(|d| d.insert_temp(click_frame, frame));
            if self.dev_note.open
                || ctx
                    .data_mut(|d| d.remove_temp::<bool>(pressed_open))
                    .unwrap_or(false)
            {
                self.close_dev_note();
                return;
            }
            if !available {
                self.toasts.warning(l.text(hint).to_owned());
                return;
            }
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
        if !self.dev_note.open {
            if egui::Tooltip::should_show_tooltip(&anchor, false) {
                crate::overlay_tooltip::at_button(&anchor, anchor.id.with("hint"), false, |ui| {
                    ui.label(l.text(hint));
                });
            }
            return;
        }
        let (mut cancel, mut close, mut changed) = (false, false, false);
        let editor = &mut self.dev_note;
        let parent_viewport = ctx.viewport_id();
        let popup = crate::overlay_tooltip::at_button(
            &anchor,
            egui::Id::new("developer_note_editor"),
            true,
            |ui| {
                ui.horizontal(|ui| {
                    ui.strong(l.text("Developer note"));
                    if let Some(clock) = editor.clock {
                        ui.monospace(clock_label(clock));
                    }
                });
                let id = ui.make_persistent_id("developer_note_text");
                let field = ui.add(
                    egui::TextEdit::multiline(&mut editor.comment)
                        .id(id)
                        .desired_rows(3)
                        .desired_width(ui.available_width())
                        .char_limit(2000)
                        .hint_text(l.text("Comment (optional)")),
                );
                crate::overlay_tooltip::focus_field(
                    ui,
                    parent_viewport,
                    field.id,
                    &mut editor.focus,
                );
                if !editor.focus && ui.input(|i| i.focused) {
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
