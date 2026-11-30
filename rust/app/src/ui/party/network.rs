impl PartyUi {
    pub(super) fn footer(
        &mut self,
        ctx: &egui::Context,
        network: &PartySnapshot,
        icons: &mut Icons,
    ) -> Option<PartyCommand> {
        let mut command = None;
        egui::TopBottomPanel::bottom("party_footer")
            .exact_height(30.)
            .frame(
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(8, 2))
                    .fill(Color32::from_rgb(14, 21, 30)),
            )
            .show(ctx, |ui| {
                let l = lang(ui);
                ui.spacing_mut().item_spacing = egui::vec2(5., 2.);
                ui.horizontal_centered(|ui| {
                    let contact_label = format!("{}  {}", glyph("users"), l.text("Contacts"));
                    let contacts = ui.add(Button::new(contact_label).frame(false));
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
                    for peer in network.match_members.iter().filter(|p| p.online).take(4) {
                        if ui.available_width() < 160. {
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
                    let width = (ctx.content_rect().width() - 30.).clamp(245., 344.);
                    egui::Popup::from_response(anchor)
                        .id(id)
                        .open_memory(None)
                        .align(align)
                        .width(width)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                            ui.set_width(width);
                            ui.spacing_mut().item_spacing = egui::vec2(5., 3.);
                            self.manager(ui, network, icons, &mut command);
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
    ) {
        let l = lang(ui);
        ui.horizontal(|ui| {
            for (live, key) in [(false, "Contacts"), (true, "Live matches")] {
                let selected = self.show_games == live;
                let tab = ui.add(
                    Button::new(RichText::new(l.text(key)).color(if selected {
                        GREEN
                    } else {
                        MUTED
                    }))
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
                let copied = self
                    .copied_at
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(2));
                if super::desktop::icon_action(
                    ui,
                    if copied { "check" } else { "copy" },
                    l.text(if copied { "Copied" } else { "Copy my ID" }),
                    !network.endpoint_id.is_empty(),
                )
                .clicked()
                {
                    ui.ctx().copy_text(network.endpoint_id.clone());
                    self.copied_at = Some(Instant::now());
                }
                if let Some(change) = self.presence(ui, network) {
                    *command = Some(change);
                }
            });
        });
        ui.separator();
        let limit = (ui.ctx().content_rect().height() - 150.).clamp(85., 275.);
        if self.show_games {
            // The viewport keeps its height across presence updates. Further games scroll inside it.
            let height = (self.list_rows as f32 * 44.).clamp(110., 220.).min(limit);
            egui::ScrollArea::vertical()
                .id_salt("network_live_matches")
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| network_games(ui, network, icons));
        } else {
            ui.horizontal(|ui| {
                let available = ui.available_width() - if self.adding_contact { 56. } else { 28. };
                let entry_id = ui.make_persistent_id("contact_endpoint");
                if self.adding_contact {
                    let field = ui.add_sized(
                        [available, 22.],
                        egui::TextEdit::singleline(&mut self.endpoint_input)
                            .id(entry_id)
                            .hint_text(l.text("Contact ID")),
                    );
                    let id = self.endpoint_input.trim();
                    let ready = crate::party_transport::canonical_id(id).is_ok()
                        && id != network.endpoint_id
                        && !network
                            .contacts
                            .iter()
                            .chain(&network.outgoing)
                            .any(|p| p.endpoint_id == id);
                    if super::desktop::icon_action(ui, "check", l.text("Add contact"), ready)
                        .clicked()
                        || (ready
                            && field.lost_focus()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    {
                        *command = Some(PartyCommand::RequestContact(id.to_owned()));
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
                            .hint_text(l.text("Search contacts")),
                    );
                    if super::desktop::icon_action(ui, "user-plus", l.text("Add contact"), true)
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
                        network_row(ui, icons, peer, Some(l.text("Contact requests")), |ui| {
                            if super::desktop::icon_action(ui, "x", l.text("Decline"), true)
                                .clicked()
                            {
                                *command =
                                    Some(PartyCommand::DeclineContact(peer.endpoint_id.clone()));
                            }
                            if super::desktop::icon_action(ui, "check", l.text("Accept"), true)
                                .clicked()
                            {
                                *command =
                                    Some(PartyCommand::AcceptContact(peer.endpoint_id.clone()));
                            }
                        });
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
                        ui.weak(l.text(if filter.is_empty() {
                            "Add contacts once; matching games connect automatically."
                        } else {
                            "No matching contacts"
                        }));
                    }
                    for peer in contacts {
                        network_row(ui, icons, peer, None, |ui| {
                            if super::desktop::text_action(ui, "minus", l.text("Delete"), true)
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
        if let Some(error) = &network.error {
            ui.colored_label(AMBER, diagnostic(l, error));
        }
    }
}

pub(super) fn overlay_roster(ui: &mut Ui, icons: &mut Icons, network: &PartySnapshot) {
    let l = lang(ui);
    if network.endpoint_id.is_empty() {
        ui.weak(l.text("Connecting…"));
        return;
    }
    let online = || network.contacts.iter().filter(|p| p.online && p.endpoint_id != network.endpoint_id);
    ui.spacing_mut().item_spacing = egui::vec2(5., 2.);
    ui.label(RichText::new(format!("{} · {}", l.text("Online contacts"), online().count())).small().color(GREEN));
    egui::ScrollArea::vertical().id_salt("hud_online_contacts").max_height(94.).show(ui, |ui| {
        for peer in std::iter::once(None).chain(online().map(Some)) {
            let (row, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.), egui::Sense::hover());
            let portrait = egui::Rect::from_center_size(
                egui::pos2(row.left() + 14., row.center().y), egui::Vec2::splat(17.));
            let name = match peer {
                Some(peer) => {
                    network_portrait(ui, icons, portrait, peer);
                    response.hud_hover_ui(|ui| network_tooltip(ui, icons, peer));
                    RichText::new(peer_name(peer))
                }
                None => {
                    ui.painter().rect_filled(row, 3., GREEN.gamma_multiply(0.09));
                    ui.painter().vline(row.left() + 1., row.top() + 4. ..=row.bottom() - 4.,
                        egui::Stroke::new(2.0_f32, GREEN));
                    avatar(ui, icons, portrait, network.avatar_hash.as_deref(), &network.nickname, !network.invisible);
                    response.hud_hover(l.text(if network.invisible { "Invisible" } else { "Online" }));
                    let name = if network.nickname.is_empty() { l.text("You").to_owned() }
                        else { format!("{} · {}", network.nickname, l.text("You")) };
                    RichText::new(name).strong().color(GREEN)
                }
            };
            let name_rect = egui::Rect::from_min_max(egui::pos2(portrait.right() + 5., row.top()), row.max);
            let mut label = ui.new_child(egui::UiBuilder::new()
                .max_rect(name_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
            label.add(egui::Label::new(name).truncate().selectable(false));
        }
    });
    if !network.incoming.is_empty() {
        ui.small(format!("{} · {}", l.text("Contact requests"), network.incoming.len()));
    }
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
