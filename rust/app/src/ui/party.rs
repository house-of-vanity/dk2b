use super::{GREEN, MUTED};
use crate::i18n::{diagnostic, lang};
use crate::icons::Icons;
use crate::model::{PartyCommand, PartyPeer, PartySnapshot};
use crate::overlay_tooltip::Hover as _;
use crate::phosphor::glyph;
use eframe::egui::{self, Button, Color32, RichText, Ui};
use std::time::{Duration, Instant};

const AMBER: Color32 = Color32::from_rgb(239, 190, 105);
const CHIP: Color32 = Color32::from_rgb(30, 42, 55);

#[derive(Default)]
pub(super) struct PartyUi {
    endpoint_input: String,
    contact_filter: String,
    show_games: bool,
    adding_contact: bool,
    popup_at_games: bool,
    list_rows: usize,
    pending_invisible: Option<(bool, Instant)>,
    nickname_draft: Option<String>,
    copied_at: Option<Instant>,
    profile_input: String,
}

fn short_id(id: &str) -> String {
    let mut prefix: String = id.chars().take(10).collect();
    if prefix.len() < id.len() {
        prefix.push('…');
    }
    prefix
}

fn peer_name(peer: &PartyPeer) -> String {
    if peer.nickname.is_empty() {
        short_id(&peer.endpoint_id)
    } else {
        peer.nickname.clone()
    }
}

fn avatar(
    ui: &Ui,
    icons: &mut Icons,
    rect: egui::Rect,
    hash: Option<&str>,
    name: &str,
    online: bool,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    if let Some(texture) = hash.and_then(|hash| icons.get(ui.ctx(), "avatars", hash)) {
        egui::Image::new(&texture)
            .tint(if online {
                Color32::WHITE
            } else {
                Color32::from_gray(180)
            })
            .corner_radius(3)
            .paint_at(ui, rect);
    } else {
        let initials = name
            .split_whitespace()
            .filter_map(|s| s.chars().next())
            .take(2)
            .collect::<String>();
        ui.painter()
            .rect_filled(rect, 3, Color32::from_rgb(44, 62, 71));
        ui.painter_at(rect).text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            if initials.is_empty() {
                glyph("users").into()
            } else {
                initials.to_uppercase()
            },
            egui::FontId::proportional(rect.height() * 0.52),
            Color32::from_rgb(201, 220, 219),
        );
    }
    let center = rect.right_bottom() - egui::vec2(2., 2.);
    ui.painter().circle_filled(center, 3.8, CHIP);
    ui.painter()
        .circle_filled(center, 2.6, if online { GREEN } else { MUTED });
}

include!("party/network.rs");

impl PartyUi {
    pub(super) fn observe_presence(&mut self, invisible: bool, failed: bool) {
        if self
            .pending_invisible
            .is_some_and(|(wanted, _)| wanted == invisible || failed)
        {
            self.pending_invisible = None;
        }
    }

    fn presence(&mut self, ui: &mut Ui, network: &PartySnapshot) -> Option<PartyCommand> {
        let pending = self
            .pending_invisible
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(5));
        let invisible = pending.map_or(network.invisible, |(value, _)| value);
        let (icon, tint, key) = if invisible {
            ("eye-slash", MUTED, "Invisible")
        } else {
            ("eye", GREEN, "Online")
        };
        let label = lang(ui).text(key);
        let response = ui.add(
            Button::new(RichText::new(glyph(icon)).size(16.).color(tint))
                .frame(false)
                .min_size(egui::vec2(23., 22.)),
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, true, invisible, label)
        });
        if response.on_hover_text(label).clicked() {
            self.pending_invisible = Some((!invisible, Instant::now()));
            return Some(PartyCommand::SetInvisible(!invisible));
        }
        None
    }

    fn invite_control(&mut self, ui: &mut Ui, party: &PartySnapshot) -> Option<PartyCommand> {
        let code = party
            .invite_code
            .as_deref()
            .filter(|_| party.invite_expires > crate::party_transport::invites::now());
        let mut command = None;
        match crate::plugin::compact_invite_code(ui, code, party.invite_pending, &party.endpoint_id)
        {
            crate::plugin::InviteAction::Generate => {
                command = Some(PartyCommand::PublishInviteCode)
            }
            crate::plugin::InviteAction::Copied => self.copied_at = Some(Instant::now()),
            crate::plugin::InviteAction::None => {}
        }
        command
    }

    pub(super) fn settings(
        &mut self,
        ui: &mut Ui,
        party: &PartySnapshot,
        icons: &mut Icons,
        saving: bool,
        _toasts: &mut super::toasts::Toasts,
    ) -> Option<PartyCommand> {
        let l = lang(ui);
        let mut command = None;
        if self
            .nickname_draft
            .as_ref()
            .is_some_and(|draft| draft.trim() == party.nickname)
        {
            self.nickname_draft = None;
        }
        let mut name = self
            .nickname_draft
            .as_deref()
            .unwrap_or(&party.nickname)
            .to_owned();
        use buddy_widgets::settings::{ACTION, ROW, icon_action, notice};
        ui.horizontal(|ui| {
            let (portrait, _) = ui.allocate_exact_size(egui::vec2(29., 29.), egui::Sense::hover());
            avatar(
                ui,
                icons,
                portrait,
                party.avatar_hash.as_deref(),
                &party.nickname,
                !party.endpoint_id.is_empty(),
            );
            let width =
                (ui.available_width() - 3. * (ACTION + ui.spacing().item_spacing.x)).max(35.);
            let edit = ui
                .add_sized(
                    [width, ROW],
                    egui::TextEdit::singleline(&mut name)
                        .id_salt("profile_name")
                        .desired_width(f32::INFINITY)
                        .hint_text(l.text("Nickname"))
                        .char_limit(48),
                )
                .on_hover_text(l.text("Nickname"));
            if edit.changed() {
                self.nickname_draft = Some(name.clone());
            }
            let dirty = !name.trim().is_empty() && name.trim() != party.nickname && !saving;
            if icon_action(ui, glyph("check"), l.text("Save name"), dirty).clicked()
                || (dirty && edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                command = Some(PartyCommand::SetNickname(name.trim().to_owned()));
            }
            if let Some(change) = self.presence(ui, party) {
                command = Some(change);
            }
            let rotate = icon_action(
                ui,
                glyph("sparkle"),
                l.text("New ID…"),
                !party.endpoint_id.is_empty(),
            );
            egui::Popup::menu(&rotate).width(244.).show(|ui| {
                ui.label(l.text(
                    "Changing ID disconnects contacts. Share the new ID with your contacts.",
                ));
                ui.horizontal(|ui| {
                    if ui.button(l.text("Generate new ID")).clicked() {
                        command = Some(PartyCommand::RotateIdentity);
                        ui.close();
                    }
                    if ui.button(l.text("Cancel")).clicked() {
                        ui.close();
                    }
                });
            });
        });
        let code = party
            .invite_code
            .as_deref()
            .filter(|_| party.invite_expires > crate::party_transport::invites::now());
        let enabled = !party.endpoint_id.is_empty() && !party.invite_pending;
        ui.push_id("friend-invitations", |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(buddy_widgets::settings::ACCENT, glyph("users"));
                ui.strong(l.text("Contacts"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let add = icon_action(ui, glyph("user-plus"), l.text("Add friend"), enabled);
                    egui::Popup::from_toggle_button_response(&add)
                        .width(252.)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.set_width(252.);
                            ui.strong(l.text("Add friend"));
                            ui.separator();
                            ui.horizontal(|ui| {
                                let gap = ui.spacing().item_spacing.x;
                                let response = ui.add_sized(
                                    [(ui.available_width() - ACTION - gap).max(24.), ROW],
                                    egui::TextEdit::singleline(&mut self.profile_input)
                                        .id_salt("friend-code-input")
                                        .hint_text(l.text("ABCD-EFGH"))
                                        .desired_width(f32::INFINITY)
                                        .font(egui::TextStyle::Monospace)
                                        .char_limit(128),
                                );
                                let id = self.profile_input.trim();
                                let valid = enabled
                                    && crate::party_transport::invites::valid_input(id)
                                    && !crate::party_transport::invites::normalize(id)
                                        .ok()
                                        .is_some_and(|code| {
                                            party.invite_code.as_ref() == Some(&code)
                                        })
                                    && crate::party_transport::canonical_id(id).map_or(
                                        true,
                                        |canonical| {
                                            canonical != party.endpoint_id
                                                && !party
                                                    .contacts
                                                    .iter()
                                                    .chain(&party.outgoing)
                                                    .any(|p| p.endpoint_id == canonical)
                                        },
                                    );
                                if icon_action(ui, glyph("user-plus"), l.text("Add friend"), valid)
                                    .clicked()
                                    || (valid
                                        && response.lost_focus()
                                        && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                {
                                    command = Some(PartyCommand::RequestContact(
                                        crate::party_transport::invites::normalize(id)
                                            .unwrap_or_else(|_| id.to_owned()),
                                    ));
                                    self.profile_input.clear();
                                    ui.close();
                                }
                            });
                        });
                    let invite = icon_action(
                        ui,
                        glyph("copy"),
                        l.text("Invite friend"),
                        !party.endpoint_id.is_empty(),
                    );
                    egui::Popup::from_toggle_button_response(&invite)
                        .width(252.)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.set_width(252.);
                            ui.strong(l.text("Invite friend"));
                            ui.separator();
                            ui.small(l.text("Invite code is valid for 5 minutes"));
                            ui.horizontal(|ui| {
                                match crate::plugin::compact_invite_code(
                                    ui,
                                    code,
                                    party.invite_pending,
                                    &party.endpoint_id,
                                ) {
                                    crate::plugin::InviteAction::Generate => {
                                        command = Some(PartyCommand::PublishInviteCode)
                                    }
                                    crate::plugin::InviteAction::Copied => {
                                        self.copied_at = Some(Instant::now())
                                    }
                                    _ => {}
                                }
                            });
                            if self
                                .copied_at
                                .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
                            {
                                ui.small(l.text("Copied"));
                            }
                        });
                });
            });
        });
        if let Some(error) = &party.invite_error {
            notice(ui, glyph("warning-circle"), &diagnostic(l, error), AMBER);
        }
        command
    }
}
