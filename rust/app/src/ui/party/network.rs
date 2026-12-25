impl PartyUi {
    pub(super) fn footer(
        &mut self,
        ctx: &egui::Context,
        network: &PartySnapshot,
        icons: &mut Icons,
    ) -> Option<PartyCommand> {
        self.agent_bar(ctx, network, icons, None)
    }

    pub(super) fn agent_bar(
        &mut self,
        ctx: &egui::Context,
        network: &PartySnapshot,
        icons: &mut Icons,
        mut devices: Option<&mut dyn FnMut(&mut Ui, bool)>,
    ) -> Option<PartyCommand> {
        let mut command = None;
        let hosted = devices.is_some();
        egui::TopBottomPanel::bottom("party_footer")
            .exact_height(30.)
            .frame(
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(8, 2))
                    .fill(ctx.style().visuals.panel_fill),
            )
            .show(ctx, |ui| {
                let l = lang(ui);
                if hosted {
                    ui.spacing_mut().button_padding = egui::vec2(6., 3.);
                    ui.spacing_mut().interact_size.y = 22.;
                }
                ui.spacing_mut().item_spacing = egui::vec2(5., 2.);
                ui.horizontal_centered(|ui| {
                    let friends = if !hosted {
                        l.text("Contacts")
                    } else if l == crate::i18n::Language::Russian {
                        "Друзья"
                    } else {
                        "Friends"
                    };
                    let contact_label = format!("{}  {}", glyph("users"), friends);
                    let contacts = ui.add(
                        Button::new(RichText::new(contact_label).strong().color(GREEN))
                            .frame(false),
                    );
                    let online = network.contacts.iter().filter(|p| p.online).count();
                    ui.add_sized(
                        [40., 22.],
                        egui::Label::new(
                            RichText::new(format!("{online}/{}", network.contacts.len()))
                                .color(MUTED),
                        )
                        .truncate(),
                    )
                    .on_hover_text(l.text("Online contacts"));
                    if !network.incoming.is_empty() {
                        ui.painter()
                            .circle_filled(contacts.rect.right_top(), 2.5, AMBER);
                    }
                    if let Some(change) = self.presence(ui, network) {
                        command = Some(change);
                    }
                    if let Some(draw) = devices.as_deref_mut() {
                        ui.separator();
                        draw(ui, false);
                    }
                    for peer in network.match_members.iter().filter(|p| p.online).take(4) {
                        if ui.available_width() < 196. {
                            break;
                        }
                        let (rect, response) =
                            ui.allocate_exact_size(egui::vec2(22., 22.), egui::Sense::hover());
                        network_portrait(ui, icons, rect, peer);
                        response.hud_hover_ui(|ui| network_tooltip(ui, icons, peer));
                    }
                    let games = ui
                        .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add(
                                Button::new(format!(
                                    "{}  {}",
                                    glyph("game-controller"),
                                    l.text("Live matches")
                                ))
                                .frame(false),
                            )
                        })
                        .inner;
                    let id = egui::Id::new("network_contacts_manager");
                    if contacts.clicked() || games.clicked() {
                        let live = games.clicked();
                        if egui::Popup::is_id_open(ctx, id) && self.show_games == live {
                            egui::Popup::close_id(ctx, id);
                        } else {
                            self.show_games = live;
                            self.popup_at_games = live;
                            self.list_rows = (network.contacts.len()
                                + network.incoming.len()
                                + network.outgoing.len())
                            .clamp(2, 6);
                            egui::Popup::open_id(ctx, id);
                        }
                    }
                    let (anchor, align) = if self.popup_at_games {
                        (&games, egui::emath::RectAlign::TOP_END)
                    } else {
                        (&contacts, egui::emath::RectAlign::TOP_START)
                    };
                    let width = (ctx.content_rect().width() - 30.)
                        .clamp(245., if hosted { 290. } else { 344. });
                    egui::Popup::from_response(anchor)
                        .id(id)
                        .open_memory(None)
                        .align(align)
                        .width(width)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.set_width(width);
                            if hosted {
                                ui.spacing_mut().button_padding = egui::vec2(6., 3.);
                                ui.spacing_mut().interact_size.y = 22.;
                            }
                            ui.spacing_mut().item_spacing = egui::vec2(5., 3.);
                            self.manager(ui, network, icons, &mut command, friends, hosted);
                            if let Some(draw) = devices.as_deref_mut() {
                                ui.separator();
                                draw(ui, true);
                            }
                        });
                });
            });
        command
    }

    fn manager(
        &mut self,
        ui: &mut Ui,
        network: &PartySnapshot,
        icons: &mut Icons,
        command: &mut Option<PartyCommand>,
        friends: &str,
        hosted: bool,
    ) {
        let l = lang(ui);
        let ru = l == crate::i18n::Language::Russian;
        let text = |key: &'static str, en: &'static str, rus: &'static str| {
            if !hosted {
                l.text(key)
            } else if ru {
                rus
            } else {
                en
            }
        };
        ui.horizontal(|ui| {
            for (live, key) in [(false, friends), (true, "Live matches")] {
                let selected = self.show_games == live;
                let tab =
                    ui.add(
                        Button::new(
                            RichText::new(if live { l.text(key) } else { key })
                                .color(if selected { GREEN } else { MUTED }),
                        )
                        .frame(false),
                    );
                if selected {
                    ui.painter().hline(
                        tab.rect.x_range(),
                        tab.rect.bottom(),
                        egui::Stroke::new(1_f32, GREEN),
                    );
                }
                if tab.clicked() {
                    self.show_games = live;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(change) = self.presence(ui, network) {
                    *command = Some(change);
                }
            });
        });
        ui.separator();
        let limit = (ui.ctx().content_rect().height() - 218.).clamp(78., 275.);
        if self.show_games {
            // The viewport keeps its height across presence updates. Further games scroll inside it.
            let height = (self.list_rows as f32 * 44.).clamp(110., 220.).min(limit);
            egui::ScrollArea::vertical()
                .id_salt("network_live_matches")
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| network_games(ui, network, icons));
        } else {
            ui.push_id("social-friend-invite", |ui| {
                ui.horizontal(|ui| {
                    let width = (ui.available_width() * 0.36).clamp(84., 114.);
                    let copied = self
                        .copied_at
                        .is_some_and(|at| at.elapsed() < Duration::from_secs(2));
                    let title = if copied {
                        l.text("Copied")
                    } else {
                        l.text("Invite friend")
                    };
                    ui.add_sized(
                        [width, buddy_widgets::settings::ROW],
                        egui::Label::new(RichText::new(title).small().color(if copied {
                            GREEN
                        } else {
                            MUTED
                        }))
                        .truncate(),
                    )
                    .on_hover_text(l.text("Invite friend"));
                    if let Some(action) = self.invite_control(ui, network) {
                        *command = Some(action);
                    }
                });
            });
            ui.horizontal(|ui| {
                let available = ui.available_width() - if self.adding_contact { 56. } else { 28. };
                let entry_id = ui.make_persistent_id("contact_endpoint");
                if self.adding_contact {
                    let field = ui.add_sized(
                        [available.min(116.), 22.],
                        egui::TextEdit::singleline(&mut self.endpoint_input)
                            .id(entry_id)
                            .hint_text(l.text("ABCD-EFGH"))
                            .font(egui::TextStyle::Monospace)
                            .char_limit(128),
                    );
                    let id = self.endpoint_input.trim();
                    let ready = !network.invite_pending
                        && crate::party_transport::invites::valid_input(id)
                        && !crate::party_transport::invites::normalize(id)
                            .ok()
                            .is_some_and(|code| network.invite_code.as_ref() == Some(&code))
                        && crate::party_transport::canonical_id(id).map_or(true, |canonical| {
                            canonical != network.endpoint_id
                                && !network
                                    .contacts
                                    .iter()
                                    .chain(&network.outgoing)
                                    .any(|p| p.endpoint_id == canonical)
                        });
                    if super::desktop::icon_action(
                        ui,
                        "check",
                        text("Add contact", "Add friend", "Добавить друга"),
                        ready,
                    )
                    .clicked()
                        || (ready
                            && field.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        *command = Some(PartyCommand::RequestContact(
                            crate::party_transport::invites::normalize(id)
                                .unwrap_or_else(|_| id.to_owned()),
                        ));
                        self.endpoint_input.clear();
                        self.adding_contact = false;
                    }
                    if super::desktop::icon_action(ui, "x", l.text("Cancel"), true).clicked() {
                        self.adding_contact = false;
                    }
                } else {
                    ui.add_sized(
                        [available, 22.],
                        egui::TextEdit::singleline(&mut self.contact_filter)
                            .id_salt("contacts_filter")
                            .hint_text(text("Search contacts", "Search friends", "Поиск друзей")),
                    );
                    if super::desktop::icon_action(
                        ui,
                        "user-plus",
                        text("Add contact", "Add friend", "Добавить друга"),
                        true,
                    )
                    .clicked()
                    {
                        self.adding_contact = true;
                        ui.memory_mut(|m| m.request_focus(entry_id));
                    }
                }
            });
            let height = (self.list_rows as f32 * 39.).min(limit);
            egui::ScrollArea::vertical()
                .id_salt("network_contacts")
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for peer in &network.incoming {
                        network_row(
                            ui,
                            icons,
                            peer,
                            Some(text(
                                "Contact requests",
                                "Friend requests",
                                "Заявки в друзья",
                            )),
                            |ui| {
                                if super::desktop::icon_action(ui, "x", l.text("Decline"), true)
                                    .clicked()
                                {
                                    *command = Some(PartyCommand::DeclineContact(
                                        peer.endpoint_id.clone(),
                                    ));
                                }
                                if super::desktop::icon_action(ui, "check", l.text("Accept"), true)
                                    .clicked()
                                {
                                    *command =
                                        Some(PartyCommand::AcceptContact(peer.endpoint_id.clone()));
                                }
                            },
                        );
                    }
                    for peer in &network.outgoing {
                        if !network
                            .contacts
                            .iter()
                            .any(|p| p.endpoint_id == peer.endpoint_id)
                        {
                            network_row(ui, icons, peer, Some(l.text("Request sent")), |_| {});
                        }
                    }
                    let filter = self.contact_filter.trim().to_lowercase();
                    let mut contacts: Vec<_> = network
                        .contacts
                        .iter()
                        .filter(|p| {
                            filter.is_empty()
                                || p.nickname.to_lowercase().contains(&filter)
                                || p.endpoint_id.contains(&filter)
                        })
                        .collect();
                    contacts
                        .sort_by_cached_key(|p| (p.nickname.to_lowercase(), p.endpoint_id.clone()));
                    if contacts.is_empty()
                        && network.incoming.is_empty()
                        && network.outgoing.is_empty()
                    {
                        ui.weak(if filter.is_empty() {
                            text(
                                "Add contacts once; matching games connect automatically.",
                                "Add a friend by profile ID to meet in live matches.",
                                "Добавь друга по ID профиля для совместных матчей.",
                            )
                        } else {
                            text(
                                "No matching contacts",
                                "No matching friends",
                                "Друзья не найдены",
                            )
                        });
                    }
                    for peer in contacts {
                        network_row(ui, icons, peer, None, |ui| {
                            if super::desktop::icon_action(ui, "trash", l.text("Delete"), true)
                                .on_hover_text(l.text("Remove from my contact list on this device"))
                                .clicked()
                            {
                                *command =
                                    Some(PartyCommand::ForgetContact(peer.endpoint_id.clone()));
                            }
                        });
                    }
                });
        }
        if let Some(error) = &network.invite_error {
            ui.add(
                egui::Label::new(RichText::new(diagnostic(l, error)).color(AMBER).small()).wrap(),
            );
        }
        if let Some(error) = &network.error {
            ui.colored_label(AMBER, diagnostic(l, error));
        }
    }
}

pub(super) fn overlay_roster(ui: &mut Ui, icons: &mut Icons, snapshot: &crate::model::UiSnapshot) {
    use egui::{Align2, FontId, Rect, Sense, pos2, vec2};
    let network = &snapshot.party;
    let l = lang(ui);
    let ru = l == crate::i18n::Language::Russian;
    if network.endpoint_id.is_empty() {
        ui.weak(l.text("Connecting…"));
        return;
    }
    // A real party takes precedence. Without one, show online contacts only.
    let party = network.party_id.is_some() || !network.members.is_empty();
    let roster = if party {
        &network.members
    } else {
        &network.contacts
    };
    let peers = roster
        .iter()
        .filter(|p| p.endpoint_id != network.endpoint_id && (party || p.online));
    let recent: Vec<_> = snapshot
        .matches
        .iter()
        .filter(|m| {
            Some(m.id) != snapshot.live_match_id && matches!(m.result.as_str(), "Win" | "Loss")
        })
        .take(5)
        .collect();
    let wins = recent.iter().filter(|m| m.result == "Win").count();
    let seconds = recent
        .iter()
        .filter_map(|m| m.last_game_clock.filter(|t| *t > 0.));
    let n = seconds.clone().count();
    let mean = (n > 0).then(|| crate::history_row::clock_label(seconds.sum::<f64>() / n as f64));
    let online = peers.clone().filter(|p| p.online).count();
    let title = if party {
        if ru { "Группа" } else { "Party" }
    } else if ru {
        "В сети"
    } else {
        "Online"
    };
    ui.spacing_mut().item_spacing = vec2(3., 2.);
    let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), 15.), Sense::hover());
    let p = ui.painter_at(header);
    p.text(
        header.left_center(),
        Align2::LEFT_CENTER,
        format!("{title}  {}", online + usize::from(!network.invisible)),
        FontId::proportional(10.),
        GREEN,
    );
    let ms = if ru { "мс" } else { "ms" };
    let suffix = if network.incoming.is_empty() {
        String::new()
    } else {
        format!("+{}   ", network.incoming.len())
    };
    p.text(
        header.right_center(),
        Align2::RIGHT_CENTER,
        format!("{suffix}RTT · {ms}"),
        FontId::proportional(9.),
        MUTED,
    );
    egui::ScrollArea::vertical()
        .id_salt("hud_online_contacts")
        .max_height(118.)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for peer in std::iter::once(None).chain(peers.map(Some)) {
                let (row, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 22.), Sense::hover());
                let portrait = Rect::from_center_size(
                    pos2(row.left() + 12., row.center().y),
                    egui::Vec2::splat(17.),
                );
                let right = row.right() - 3.;
                let y = row.center().y;
                let reserved = if row.width() >= 212. { 114. } else { 82. };
                let p = ui.painter_at(row);
                let name = match peer {
                    Some(member) => {
                        let peer = network
                            .contacts
                            .iter()
                            .find(|c| c.endpoint_id == member.endpoint_id)
                            .unwrap_or(member);
                        network_portrait(ui, icons, portrait, peer);
                        let rtt = network
                            .sync_ms
                            .get(&peer.endpoint_id)
                            .copied()
                            .or_else(|| peer.probe.as_ref()?.rtt_ms)
                            .filter(|_| peer.online);
                        let color = match rtt {
                            Some(0..=80) => GREEN,
                            Some(81..=160) => AMBER,
                            Some(_) => Color32::from_rgb(248, 142, 139),
                            None => MUTED,
                        };
                        let status = if !peer.online {
                            l.text("Offline").to_string()
                        } else if let Some(g) = &peer.game {
                            crate::history_row::clock_label(g.clock as f64)
                        } else {
                            l.text("Online").to_string()
                        };
                        let status_area = Rect::from_min_max(
                            pos2(right - reserved, y - 10.),
                            pos2(right - 40., y + 10.),
                        );
                        p.with_clip_rect(status_area).text(
                            status_area.right_center(),
                            Align2::RIGHT_CENTER,
                            status,
                            FontId::proportional(9.),
                            MUTED,
                        );
                        p.text(
                            pos2(right, y),
                            Align2::RIGHT_CENTER,
                            rtt.map_or_else(|| "—".into(), |v| v.min(9999).to_string()),
                            FontId::monospace(10.),
                            color,
                        );
                        response.hud_hover_ui(|ui| {
                            network_tooltip(ui, icons, peer);
                            if let Some(latency) = rtt {
                                let title = if ru {
                                    "Связь с игроком"
                                } else {
                                    "Peer round trip"
                                };
                                ui.weak(format!("{title} · {latency} {ms}"));
                            }
                        });
                        RichText::new(peer_name(peer)).color(if peer.online {
                            Color32::WHITE
                        } else {
                            MUTED
                        })
                    }
                    None => {
                        p.rect_filled(row, 3., GREEN.gamma_multiply(0.10));
                        avatar(
                            ui,
                            icons,
                            portrait,
                            network.avatar_hash.as_deref(),
                            &network.nickname,
                            !network.invisible,
                        );
                        if recent.is_empty() {
                            p.text(
                                pos2(right, y),
                                Align2::RIGHT_CENTER,
                                l.text(if network.invisible {
                                    "Invisible"
                                } else {
                                    "You"
                                }),
                                FontId::proportional(9.),
                                GREEN,
                            );
                        } else {
                            let rate = wins as f32 * 100. / recent.len() as f32;
                            p.text(
                                pos2(right, y),
                                Align2::RIGHT_CENTER,
                                format!("{rate:.0}%"),
                                FontId::monospace(10.),
                                GREEN,
                            );
                            for (i, m) in recent.iter().enumerate() {
                                let rect = Rect::from_center_size(
                                    pos2(right - 38. - i as f32 * 8., y),
                                    vec2(6., 10.),
                                );
                                p.rect_filled(
                                    rect,
                                    1.,
                                    if m.result == "Win" {
                                        GREEN
                                    } else {
                                        Color32::from_rgb(235, 126, 133)
                                    },
                                );
                            }
                            if reserved > 100.
                                && let Some(avg) = &mean
                            {
                                p.text(
                                    pos2(right - 77., y),
                                    Align2::RIGHT_CENTER,
                                    avg,
                                    FontId::proportional(9.),
                                    MUTED,
                                );
                            }
                        }
                        response.hud_hover_ui(|ui| {
                            ui.label(l.text(if network.invisible {
                                "Invisible"
                            } else {
                                "You"
                            }));
                            if !recent.is_empty() {
                                ui.label(if ru {
                                    "Последние завершённые матчи"
                                } else {
                                    "Recent completed matches"
                                });
                                if let Some(avg) = &mean {
                                    let title = if ru {
                                        "Средняя длительность"
                                    } else {
                                        "Average duration"
                                    };
                                    ui.weak(format!("{title} · {avg}"));
                                }
                                for m in &recent {
                                    let (outcome, color) = crate::history_row::outcome(m, false, l);
                                    let time = m
                                        .last_game_clock
                                        .map(crate::history_row::clock_label)
                                        .unwrap_or_default();
                                    ui.colored_label(
                                        color,
                                        format!(
                                            "{}  ·  {outcome}  {time}",
                                            m.hero.trim_start_matches("npc_dota_hero_")
                                        ),
                                    );
                                }
                            }
                        });
                        RichText::new(if network.nickname.is_empty() {
                            l.text("You")
                        } else {
                            &network.nickname
                        })
                        .strong()
                        .color(GREEN)
                    }
                };
                let name_rect = Rect::from_min_max(
                    pos2(portrait.right() + 4., row.top()),
                    pos2(right - reserved - 2., row.bottom()),
                );
                let mut label = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(name_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                label.set_clip_rect(ui.clip_rect().intersect(name_rect));
                label.add(
                    egui::Label::new(name.size(10.5))
                        .truncate()
                        .selectable(false),
                );
            }
        });
}

pub(super) fn network_portrait(ui: &mut Ui, icons: &mut Icons, rect: egui::Rect, peer: &PartyPeer) {
    if let Some(game) = peer.game.as_ref().filter(|_| peer.online) {
        let hero = game.hero.trim_start_matches("npc_dota_hero_");
        if let Some(texture) = icons.get(ui.ctx(), "heroes", hero) {
            egui::Image::new(&texture)
                .corner_radius(3)
                .paint_at(ui, rect);
            return;
        }
    }
    avatar(
        ui,
        icons,
        rect,
        peer.avatar_hash.as_deref(),
        &peer.nickname,
        peer.online,
    );
}
fn network_row(
    ui: &mut Ui,
    icons: &mut Icons,
    peer: &PartyPeer,
    subtitle: Option<&str>,
    actions: impl FnOnce(&mut Ui),
) {
    let l = lang(ui);
    ui.push_id(&peer.endpoint_id, |ui| {
        let width = ui.available_width();
        ui.allocate_ui_with_layout(
            egui::vec2(width, 38.),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                actions(ui);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let (rect, response) =
                        ui.allocate_exact_size(egui::vec2(30., 30.), egui::Sense::hover());
                    network_portrait(ui, icons, rect, peer);
                    response.hud_hover_ui(|ui| network_tooltip(ui, icons, peer));
                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 34.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 0.;
                            ui.add(
                                egui::Label::new(
                                    RichText::new(peer_name(peer)).color(if peer.online {
                                        Color32::WHITE
                                    } else {
                                        MUTED
                                    }),
                                )
                                .truncate(),
                            )
                            .hud_hover_ui(|ui| network_tooltip(ui, icons, peer));
                            let status = if let Some(subtitle) = subtitle {
                                subtitle.to_owned()
                            } else if !peer.online {
                                l.text("Offline").to_owned()
                            } else if let Some(game) = &peer.game {
                                format!(
                                    "{} · {}",
                                    l.text("In game"),
                                    crate::history_row::clock_label(game.clock as f64)
                                )
                            } else {
                                l.text("Online").to_owned()
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(status).size(10.).color(if peer.online {
                                        GREEN
                                    } else {
                                        MUTED
                                    }),
                                )
                                .truncate(),
                            );
                        },
                    );
                });
            },
        );
    });
}
pub(super) fn network_tooltip(ui: &mut Ui, icons: &mut Icons, peer: &PartyPeer) {
    let l = lang(ui);
    ui.set_max_width(260.);
    ui.strong(peer_name(peer));
    if !peer.online {
        ui.weak(l.text("Offline"));
        return;
    }
    let Some(game) = &peer.game else {
        ui.weak(l.text("Online"));
        return;
    };
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(42., 28.), egui::Sense::hover());
        network_portrait(ui, icons, rect, peer);
        ui.vertical(|ui| {
            ui.label(crate::entities::hero_title(
                game.hero.trim_start_matches("npc_dota_hero_"),
            ));
            ui.weak(format!(
                "{} · {}",
                if game.mode.is_empty() {
                    l.text("Dota 2")
                } else {
                    l.text(&game.mode)
                },
                crate::history_row::clock_label(game.clock as f64)
            ));
        });
    });
    let value = |v: Option<i64>| v.map(|n| n.to_string()).unwrap_or_else(|| "—".into());
    ui.horizontal(|ui| {
        ui.label(format!(
            "{} {}/{}/{}",
            glyph("sword"),
            value(game.kills),
            value(game.deaths),
            value(game.assists)
        ));
        ui.label(format!("{} {}", l.text("Level"), value(game.level)));
    });
    ui.horizontal(|ui| {
        ui.label(format!("GPM {}", value(game.gpm)));
        ui.label(format!("XPM {}", value(game.xpm)));
        ui.label(format!("LH {}", value(game.last_hits)));
    });
}
fn network_games(ui: &mut Ui, network: &PartySnapshot, icons: &mut Icons) {
    let l = lang(ui);
    let mut games =
        std::collections::BTreeMap::<&str, Vec<(&PartyPeer, &crate::model::NetworkGame)>>::new();
    for peer in network.contacts.iter().filter(|peer| peer.online) {
        if let Some(game) = &peer.game {
            games.entry(&game.match_id).or_default().push((peer, game));
        }
    }
    if games.is_empty() {
        ui.weak(l.text("No visible live matches"));
    }
    for (id, mut players) in games {
        players.sort_by_cached_key(|(p, _)| (p.nickname.to_lowercase(), p.endpoint_id.as_str()));
        let latest = players.iter().max_by_key(|(_, g)| g.clock).unwrap().1;
        super::desktop::surface().inner_margin(5).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.strong(format!("{} #{id}", l.text("Match")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.weak(format!("{} {}", players.len(), l.text("contacts in game")));
                });
            });
            let mode = if latest.mode.is_empty() {
                l.text("Dota 2")
            } else {
                l.text(&latest.mode)
            };
            ui.small(format!(
                "{} · {}",
                mode,
                crate::history_row::clock_label(latest.clock as f64)
            ));
            ui.separator();
            for (peer, game) in players {
                ui.push_id(&peer.endpoint_id, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, portrait) =
                            ui.allocate_exact_size(egui::vec2(32., 22.), egui::Sense::hover());
                        network_portrait(ui, icons, rect, peer);
                        portrait.hud_hover_ui(|ui| network_tooltip(ui, icons, peer));
                        let width = (ui.available_width() - 96.).max(45.);
                        ui.add_sized(
                            [width, 22.],
                            egui::Label::new(peer_name(peer))
                                .halign(egui::Align::Min)
                                .truncate(),
                        )
                        .hud_hover_ui(|ui| network_tooltip(ui, icons, peer));
                        let stat = |v: Option<i64>| {
                            v.map(|n| n.to_string()).unwrap_or_else(|| "–".to_string())
                        };
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.small(format!(
                                "{}  {}/{}/{}",
                                glyph("sword"),
                                stat(game.kills),
                                stat(game.deaths),
                                stat(game.assists)
                            ))
                            .hud_hover_ui(|ui| network_tooltip(ui, icons, peer));
                        });
                    });
                });
            }
        });
        ui.add_space(3.);
    }
}
