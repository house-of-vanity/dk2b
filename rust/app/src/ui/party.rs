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
        let l = lang(ui);
        let code = party
            .invite_code
            .as_deref()
            .filter(|_| party.invite_expires > crate::party_transport::invites::now());
        let label = if party.invite_pending {
            l.text("Please wait")
        } else {
            code.unwrap_or(l.text("Show my ID"))
        };
        let button = ui.add_enabled(
            !party.endpoint_id.is_empty() && !party.invite_pending,
            Button::new(RichText::new(label).monospace()),
        );
        let button = button.on_hover_text(l.text(if code.is_some() {
            "Copy my ID"
        } else {
            "Invite code is valid for 5 minutes"
        }));
        let mut command = None;
        if button.clicked() {
            if let Some(code) = code {
                ui.ctx().copy_text(code.to_owned());
                self.copied_at = Some(Instant::now());
            } else {
                command = Some(PartyCommand::PublishInviteCode);
            }
        }
        if !party.endpoint_id.is_empty() {
            button.context_menu(|ui| {
                if ui.button(l.text("Copy full ID")).clicked() {
                    ui.ctx().copy_text(party.endpoint_id.clone());
                    ui.close();
                }
            });
        }
        if self
            .copied_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            ui.small(l.text("Copied"));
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
        ui.horizontal(|ui| {
            let (portrait, _) = ui.allocate_exact_size(egui::vec2(24., 24.), egui::Sense::hover());
            avatar(
                ui,
                icons,
                portrait,
                party.avatar_hash.as_deref(),
                &party.nickname,
                !party.endpoint_id.is_empty(),
            );
            let width = ui.available_width() - 26. - ui.spacing().item_spacing.x;
            let edit = ui
                .add_sized(
                    [width, 22.],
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
            if !name.trim().is_empty()
                && name.trim() != party.nickname
                && (super::settings::action(ui, "check", l.text("Save name"), !saving).clicked()
                    || (!saving
                        && edit.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))))
            {
                command = Some(PartyCommand::SetNickname(name.trim().to_owned()));
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("ID").small().color(MUTED));
            if let Some(change) = self.presence(ui, party) {
                command = Some(change);
            }
            let ready = !party.endpoint_id.is_empty();
            if let Some(action) = self.invite_control(ui, party) {
                command = Some(action);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let rotate = super::desktop::icon_action(ui, "sparkle", l.text("New ID…"), ready);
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
        });
        if let Some(error) = &party.invite_error {
            ui.add(
                egui::Label::new(RichText::new(diagnostic(l, error)).color(AMBER).small()).wrap(),
            );
        }
        command
    }
}
