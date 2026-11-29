use super::{GREEN, MUTED};
use crate::i18n::{diagnostic, lang, tr};
use crate::icons::Icons;
use crate::model::{PartyCommand, PartyPeer, PartySnapshot, now_ms};
use crate::phosphor::glyph;
use eframe::egui::{self, Button, Color32, RichText, Ui};
use std::time::{Duration, Instant};

const AMBER: Color32 = Color32::from_rgb(239, 190, 105);
const CHIP: Color32 = Color32::from_rgb(30, 42, 55);

#[derive(Default)]
pub(super) struct PartyUi {
    endpoint_input: String,
    nickname_draft: Option<String>,
    copied_at: Option<Instant>,
    confirm_rotate: bool,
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

fn member_chip(
    ui: &mut Ui,
    icons: &mut Icons,
    width: f32,
    name: &str,
    hash: Option<&str>,
    status: &str,
    online: bool,
) {
    let (cell, response) = ui.allocate_exact_size(egui::vec2(width, 24.), egui::Sense::hover());
    ui.painter().rect_filled(cell, 4, CHIP);
    let portrait = egui::Rect::from_min_size(cell.min + egui::vec2(1., 1.), egui::vec2(22., 22.));
    avatar(ui, icons, portrait, hash, name, online);
    let origin = egui::pos2(portrait.right() + 5., cell.center().y);
    let color = if online {
        Color32::from_gray(231)
    } else {
        MUTED
    };
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_owned(),
        egui::FontId::proportional(13.),
        color,
    );
    job.wrap = egui::text::TextWrapping {
        max_width: (cell.right() - origin.x - 4.).max(0.),
        max_rows: 1,
        break_anywhere: true,
        ..Default::default()
    };
    let label = ui.painter().layout_job(job);
    ui.painter()
        .galley(origin - egui::vec2(0., label.size().y / 2.), label, color);
    let title = format!("{name} · {status}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &title));
    response.on_hover_text(title);
}

impl PartyUi {
    /// The manager remains in the desktop viewport when the overlay is detached.
    pub(super) fn footer(
        &mut self,
        ctx: &egui::Context,
        party: &PartySnapshot,
        icons: &mut Icons,
    ) -> Option<PartyCommand> {
        let mut command = None;
        egui::TopBottomPanel::bottom("party_footer")
            .frame(
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(8, 2))
                    .fill(Color32::from_rgb(14, 21, 30)),
            )
            .show(ctx, |ui| {
                let language = lang(ui);
                let count = party.members.len() + 1;
                ui.spacing_mut().item_spacing = egui::vec2(5., 2.);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}  {}",
                            glyph("users"),
                            language.pick("Party", "Пати")
                        ))
                        .strong(),
                    );
                    ui.weak(format!("{count}/5"));
                    let width =
                        ((ui.available_width() - 175.) / count as f32 - 6.).clamp(32., 105.);
                    let local_name = if party.nickname.is_empty() {
                        language.pick("You", "Вы")
                    } else {
                        &party.nickname
                    };
                    member_chip(
                        ui,
                        icons,
                        width,
                        local_name,
                        party.avatar_hash.as_deref(),
                        language.pick("You", "Вы"),
                        !party.endpoint_id.is_empty(),
                    );
                    for peer in &party.members {
                        let status = if peer.online {
                            language.pick("Connected", "На связи")
                        } else {
                            language.pick("Reconnecting", "Переподключение")
                        };
                        member_chip(
                            ui,
                            icons,
                            width,
                            &peer_name(peer),
                            peer.avatar_hash.as_deref(),
                            status,
                            peer.online,
                        );
                        if ui
                            .push_id(&peer.endpoint_id, |ui| ping_button(ui, peer))
                            .inner
                        {
                            command = Some(PartyCommand::Ping(peer.endpoint_id.clone()));
                        }
                    }
                    let add = if !party.incoming.is_empty() {
                        RichText::new(format!("{} {}", glyph("chat-circle"), party.incoming.len()))
                            .color(AMBER)
                    } else if party.error.is_some() {
                        RichText::new("+ !").color(AMBER)
                    } else {
                        RichText::new("+")
                    };
                    let open = ui
                        .add(Button::new(add).min_size(egui::vec2(25., 20.)))
                        .on_hover_text(if party.incoming.is_empty() {
                            language.pick("Contacts and invitations", "Контакты и приглашения")
                        } else {
                            language.pick("Incoming invitation", "Входящее приглашение")
                        });
                    egui::Popup::from_toggle_button_response(&open)
                        .id(egui::Id::new("party_contacts_popup"))
                        .align(egui::emath::RectAlign::TOP_START)
                        .gap(4.)
                        .width(355.)
                        .layout(egui::Layout::top_down(egui::Align::Min))
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| self.contacts(ui, party, icons, &mut command));
                    if party.party_id.is_some() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .small_button(glyph("sign-out"))
                                .on_hover_text(language.pick("Leave party", "Выйти из пати"))
                                .clicked()
                            {
                                command = Some(PartyCommand::Leave);
                            }
                        });
                    }
                });
            });
        command
    }

    fn contacts(
        &mut self,
        ui: &mut Ui,
        party: &PartySnapshot,
        icons: &mut Icons,
        command: &mut Option<PartyCommand>,
    ) {
        let language = lang(ui);
        ui.set_width(355.);
        ui.spacing_mut().item_spacing.y = 5.;
        ui.horizontal(|ui| {
            ui.strong(language.pick("Party contacts", "Напарники"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.copy_id(ui, party)
            });
        });
        if let Some(error) = party.error.as_ref() {
            ui.colored_label(AMBER, diagnostic(language, error));
        } else if party.endpoint_id.is_empty() {
            ui.weak(language.pick(
                "Connecting to the party network…",
                "Подключение к сети пати…",
            ));
        }
        let network_ready = !party.endpoint_id.is_empty();
        let can_invite = network_ready && party.members.len() + party.outgoing.len() < 4;
        ui.horizontal(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.endpoint_input)
                    .hint_text(language.pick("Partner’s Endpoint ID", "Endpoint ID напарника"))
                    .char_limit(128)
                    .desired_width(175.),
            );
            let id = self.endpoint_input.trim();
            let entered = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let new_id = !id.is_empty() && id != party.endpoint_id;
            let invite_available = new_id
                && can_invite
                && !party
                    .outgoing
                    .iter()
                    .chain(&party.members)
                    .any(|p| p.endpoint_id == id);
            if ui
                .add_enabled(
                    invite_available,
                    Button::new(language.pick("Invite", "Пригласить")),
                )
                .clicked()
                || (invite_available && entered)
            {
                *command = Some(PartyCommand::Invite(id.into()));
            }
            let save = new_id
                && network_ready
                && !party.contacts.iter().any(|peer| peer.endpoint_id == id);
            if ui
                .add_enabled(save, Button::new(language.pick("Save", "Сохранить")))
                .clicked()
            {
                *command = Some(PartyCommand::AddContact(id.into()));
            }
        });
        if party.contacts.is_empty() && party.incoming.is_empty() && party.outgoing.is_empty() {
            ui.weak(language.pick("No saved partners yet", "Сохранённых напарников пока нет"));
            return;
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("party_contacts_list")
            .max_height((ui.ctx().content_rect().height() - 150.).clamp(80., 280.))
            .show(ui, |ui| {
                for peer in &party.incoming {
                    peer_row(ui, icons, peer, |ui| {
                        if ui
                            .small_button(language.pick("Decline", "Отклонить"))
                            .clicked()
                        {
                            *command = Some(PartyCommand::Decline(peer.endpoint_id.clone()));
                        }
                        if ui
                            .small_button(language.pick("Accept", "Принять"))
                            .clicked()
                        {
                            *command = Some(PartyCommand::Accept(peer.endpoint_id.clone()));
                        }
                    });
                }
                for peer in &party.outgoing {
                    peer_row(ui, icons, peer, |ui| {
                        ui.colored_label(AMBER, language.pick("Invited", "Приглашён"));
                    });
                }
                for peer in &party.contacts {
                    if party
                        .incoming
                        .iter()
                        .chain(&party.outgoing)
                        .any(|p| p.endpoint_id == peer.endpoint_id)
                    {
                        continue;
                    }
                    let member = party
                        .members
                        .iter()
                        .any(|p| p.endpoint_id == peer.endpoint_id);
                    peer_row(ui, icons, peer, |ui| {
                        if member {
                            ui.weak(language.pick("In party", "В пати"));
                        } else {
                            if ui
                                .small_button(glyph("x"))
                                .on_hover_text(
                                    language.pick("Forget contact", "Удалить из контактов"),
                                )
                                .clicked()
                            {
                                *command =
                                    Some(PartyCommand::ForgetContact(peer.endpoint_id.clone()));
                            }
                            if ui
                                .add_enabled(
                                    can_invite,
                                    Button::new(language.pick("Invite", "Пригласить")).small(),
                                )
                                .clicked()
                            {
                                *command = Some(PartyCommand::Invite(peer.endpoint_id.clone()));
                            }
                        }
                        if ping_button(ui, peer) {
                            *command = Some(PartyCommand::Ping(peer.endpoint_id.clone()));
                        }
                    });
                }
            });
    }

    fn copy_id(&mut self, ui: &mut Ui, party: &PartySnapshot) {
        let copied = self
            .copied_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(2));
        let label = if copied {
            tr(ui, "Copied", "Скопировано")
        } else {
            tr(ui, "Copy my ID", "Скопировать мой ID")
        };
        if ui
            .add_enabled(!party.endpoint_id.is_empty(), Button::new(label).small())
            .on_hover_text(&party.endpoint_id)
            .clicked()
        {
            ui.ctx().copy_text(party.endpoint_id.clone());
            self.copied_at = Some(Instant::now());
        }
    }

    pub(super) fn settings(
        &mut self,
        ui: &mut Ui,
        party: &PartySnapshot,
        icons: &mut Icons,
    ) -> Option<PartyCommand> {
        let language = lang(ui);
        let mut command = None;
        let mut name = self
            .nickname_draft
            .as_deref()
            .unwrap_or(&party.nickname)
            .to_owned();
        ui.horizontal(|ui| {
            let (portrait, _) = ui.allocate_exact_size(egui::vec2(32., 32.), egui::Sense::hover());
            avatar(
                ui,
                icons,
                portrait,
                party.avatar_hash.as_deref(),
                &party.nickname,
                !party.endpoint_id.is_empty(),
            );
            let width = (ui.available_width() - 92.).clamp(52., 240.);
            let edit = ui.add(
                egui::TextEdit::singleline(&mut name)
                    .hint_text(language.pick("Nickname", "Никнейм"))
                    .desired_width(width)
                    .char_limit(48),
            );
            let entered = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if edit.changed() {
                self.nickname_draft = Some(name.clone());
            }
            let changed = !name.trim().is_empty() && name.trim() != party.nickname;
            if ui
                .add_enabled(
                    changed,
                    Button::new(language.pick("Save name", "Сохранить ник")),
                )
                .clicked()
                || (changed && entered)
            {
                command = Some(PartyCommand::SetNickname(name.trim().to_owned()));
            }
        });
        if self
            .nickname_draft
            .as_ref()
            .is_some_and(|draft| draft.trim() == party.nickname)
        {
            self.nickname_draft = None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("ID");
            ui.monospace(short_id(&party.endpoint_id))
                .on_hover_text(&party.endpoint_id);
            self.copy_id(ui, party);
            if ui
                .add_enabled(
                    !party.endpoint_id.is_empty(),
                    Button::new(language.pick("New ID…", "Новый ID…")).small(),
                )
                .clicked()
            {
                self.confirm_rotate = true;
            }
        });
        if self.confirm_rotate {
            ui.colored_label(
                AMBER,
                language.pick(
                    "Changing ID leaves the party. Share the new ID with your partners.",
                    "При смене ID вы выйдете из пати. Поделитесь новым ID с напарниками.",
                ),
            );
            ui.horizontal(|ui| {
                if ui
                    .button(language.pick("Generate new ID", "Создать новый ID"))
                    .clicked()
                {
                    command = Some(PartyCommand::RotateIdentity);
                    self.confirm_rotate = false;
                }
                if ui.button(language.pick("Cancel", "Отмена")).clicked() {
                    self.confirm_rotate = false;
                }
            });
        }
        command
    }
}

fn ping_button(ui: &mut Ui, peer: &PartyPeer) -> bool {
    let mut button = Button::new(glyph("target")).small();
    let language = lang(ui);
    let mut hint = language
        .pick("Ping this agent", "Проверить связь с агентом")
        .to_owned();
    let mut pending = false;
    if let Some(probe) = &peer.probe {
        match (
            &probe.error,
            probe.completed_at,
            &probe.version,
            probe.rtt_ms,
        ) {
            (Some(error), _, _, _) => {
                button = Button::new(RichText::new("!").color(AMBER)).small();
                hint = format!(
                    "{} · {}",
                    language.pick("No reply", "Нет ответа"),
                    diagnostic(language, error)
                );
            }
            (None, Some(at), Some(version), Some(rtt)) => {
                hint = format!(
                    "{} · dk2b {version} · {rtt} {}",
                    language.pick("Last reply", "Последний ответ"),
                    language.pick("ms", "мс")
                );
                let elapsed = now_ms().saturating_sub(at);
                if (0..2500).contains(&elapsed) {
                    button = Button::new(RichText::new(glyph("check")).color(Color32::BLACK))
                        .fill(GREEN)
                        .small();
                    ui.ctx()
                        .request_repaint_after(Duration::from_millis((2500 - elapsed) as u64));
                }
            }
            (None, None, _, _) => {
                pending = true;
                button = Button::new(glyph("hourglass")).small();
                hint = language
                    .pick("Waiting for reply…", "Ожидание ответа…")
                    .into();
            }
            _ => {}
        }
    }
    let response = ui.add_enabled(!pending, button.min_size(egui::vec2(24., 20.)));
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            !pending,
            format!("{} {}", language.pick("Ping", "Пинг"), peer_name(peer)),
        )
    });
    if peer.probe.is_some() && response.contains_pointer() {
        // Keep the result visible when the pointer stays on the button after
        // clicking. Ordinary egui hover tips wait for a new pointer movement.
        egui::Tooltip::for_widget(&response).show(|ui| ui.label(hint));
    } else {
        response.clone().on_hover_text(hint);
    }
    response.clicked()
}

fn peer_row(ui: &mut Ui, icons: &mut Icons, peer: &PartyPeer, actions: impl FnOnce(&mut Ui)) {
    let language = lang(ui);
    ui.push_id(&peer.endpoint_id, |ui| {
        ui.horizontal(|ui| {
            let name = peer_name(peer);
            let (portrait, response) =
                ui.allocate_exact_size(egui::vec2(28., 28.), egui::Sense::hover());
            avatar(
                ui,
                icons,
                portrait,
                peer.avatar_hash.as_deref(),
                &name,
                peer.online,
            );
            let status = if peer.online {
                language.pick("Connected", "На связи")
            } else {
                language.pick("Offline", "Не в сети")
            };
            response.on_hover_text(status);
            let width = (ui.available_width() - 163.).max(30.);
            ui.allocate_ui_with_layout(
                egui::vec2(width, 28.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 0.;
                    ui.add(egui::Label::new(name).truncate())
                        .on_hover_text(&peer.endpoint_id);
                    ui.label(RichText::new(status).size(10.).color(if peer.online {
                        GREEN
                    } else {
                        MUTED
                    }));
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
        });
    });
}
