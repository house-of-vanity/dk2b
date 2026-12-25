use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Page {
    General,
    Game(usize),
}

const GOLD: Color32 = Color32::from_rgb(235, 193, 118);
pub(super) fn gear(ui: &mut Ui, settings: &mut Option<Page>) {
    let (rect, r) = ui.allocate_exact_size(vec2(34., 32.), Sense::click());
    let tip = if dk2b::plugin::russian(ui.ctx()) {
        "Настройки"
    } else {
        "Settings"
    };
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tip));
    let p = ui.painter();
    if r.hovered() || settings.is_some() {
        p.rect_filled(rect, 7., GOLD.gamma_multiply(0.15));
    }
    let c = rect.center();
    for i in 0..8 {
        let v = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
        p.line_segment([c + v * 7., c + v * 10.], Stroke::new(2.5_f32, GOLD));
    }
    for radius in [3., 7.] {
        p.circle_stroke(c, radius, Stroke::new(1.7_f32, GOLD));
    }
    #[cfg(test)]
    ui.ctx()
        .data_mut(|d| d.insert_temp(Id::new("gear-rect"), rect));
    if r.on_hover_text(tip).clicked() {
        *settings = Some(Page::General);
    }
}

fn editor_button(ui: &mut Ui, ru: bool) -> bool {
    let label = if ru {
        "Конструктор виджетов"
    } else {
        "Widget editor"
    };
    ui.add_sized(
        [ui.available_width(), 29.],
        Button::new(
            RichText::new(format!("{}   {label}", dk2b::plugin::glyph("gear"))).color(GOLD),
        )
        .corner_radius(6.),
    )
    .clicked()
}

impl Host {
    pub(super) fn footer(&mut self, ctx: &Context, ru: bool) {
        let mut open = false;
        let mut friend_open = false;
        let mut start = false;
        let mut controls = |ui: &mut Ui, expanded: bool| {
            if let Some(devices) = &mut self.devices
                && devices.badge(ui, expanded, ru).clicked()
            {
                open = true;
            }
        };
        match self.services.map(|index| &mut self.entries[index].state) {
            Some(State::Ready(game)) if game.can_leave() => {
                if let Some(shared) = game.shared_ui() {
                    shared.agents(ctx, &mut controls);
                }
            }
            mut state => {
                TopBottomPanel::bottom("party_footer")
                    .exact_height(30.)
                    .show(ctx, |ui| {
                        ui.horizontal_centered(|ui| {
                            if let Some(State::Failed(reason)) = &mut state {
                                if ui
                                    .button(if ru { "Повторить" } else { "Retry" })
                                    .on_hover_text(reason.as_str())
                                    .clicked()
                                {
                                    start = true;
                                }
                            } else if matches!(state, Some(State::Idle)) {
                                if ui.button(if ru { "Друзья" } else { "Friends" }).clicked()
                                {
                                    start = true;
                                    friend_open = true;
                                }
                            } else if state.is_some() {
                                ui.spinner();
                                ui.weak(if ru { "Друзья" } else { "Friends" });
                            }
                            controls(ui, false);
                        });
                    });
            }
        }
        if start && let Some(index) = self.services {
            if matches!(self.entries[index].state, State::Failed(_)) {
                self.entries[index].state = State::Idle;
            }
            self.entries[index].poll(ctx);
        }
        if open || friend_open {
            Popup::close_all(ctx);
            self.settings = Some(Page::General);
        }
    }

    pub(super) fn settings_window(&mut self, ctx: &Context, ru: bool) -> bool {
        let Some(mut page) = self.settings else {
            return false;
        };
        if matches!(page,Page::Game(i) if i!=self.current) {
            page = Page::Game(self.current);
        }
        let mut close = false;
        let mut edit = false;
        let mut all = false;
        let mut start = false;
        let tr = |en, rus| if ru { rus } else { en };
        let viewport = ctx.content_rect().size();
        let width = (viewport.x - 42.).clamp(320., 1050.);
        let height =
            (viewport.y - 100.).clamp(168., if page == Page::General { 475. } else { 540. });
        let response = Modal::new(Id::new("buddy-settings"))
            .frame(
                Frame::popup(ctx.style().as_ref())
                    .inner_margin(12)
                    .corner_radius(13)
                    .stroke(Stroke::new(1_f32, Color32::from_rgb(74, 76, 81))),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.set_height(height + 46.);
                ui.spacing_mut().item_spacing = vec2(6., 4.);
                ui.spacing_mut().button_padding = vec2(6., 3.);
                ui.spacing_mut().interact_size.y = 22.;
                let current = self.current;
                let narrow = width < 528.;
                ui.horizontal(|ui| {
                    if !narrow {
                        ui.label(
                            RichText::new(tr("Settings", "Настройки"))
                                .size(18.)
                                .strong()
                                .color(GOLD),
                        );
                        ui.add_space(6.);
                    }
                    let tabs = std::iter::once((Page::General, tr("General", "Общие"), "gear"))
                        .chain(std::iter::once((
                            Page::Game(current),
                            self.entries[current].plugin.name,
                            "game-controller",
                        )));
                    let space = ((ui.available_width() - 54.) / 2.).clamp(63., 145.);
                    for (tab, label, icon) in tabs {
                        let chosen = page == tab;
                        let label = if space > 119. {
                            format!("{}  {label}", dk2b::plugin::glyph(icon))
                        } else {
                            label.to_owned()
                        };
                        let text = RichText::new(label).size(13.).color(if chosen {
                            GOLD
                        } else {
                            Color32::from_gray(210)
                        });
                        let tab_response = ui.add_sized(
                            [space, 32.],
                            Button::new(text)
                                .frame(chosen)
                                .fill(if chosen {
                                    Color32::from_rgb(66, 52, 40)
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .corner_radius(7.),
                        );
                        if chosen {
                            ui.painter().hline(
                                tab_response.rect.shrink(8.).x_range(),
                                tab_response.rect.bottom(),
                                Stroke::new(2_f32, GOLD),
                            );
                        }
                        #[cfg(test)]
                        ctx.data_mut(|d| {
                            d.insert_temp(Id::new(("settings-page", tab)), tab_response.rect)
                        });
                        if tab_response.clicked() {
                            page = tab;
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let button = ui
                            .add_sized(
                                [29., 29.],
                                Button::new(RichText::new(dk2b::plugin::glyph("x")).size(18.))
                                    .corner_radius(8.),
                            )
                            .on_hover_text(tr("Close", "Закрыть"));
                        #[cfg(test)]
                        ctx.data_mut(|d| d.insert_temp(Id::new("settings-close"), button.rect));
                        close = button.clicked();
                    });
                });
                ui.separator();
                // Opening a plugin's settings is an explicit request to prepare it.
                // Merely opening General never starts a different game.
                if let Page::Game(index) = page {
                    self.entries[index].poll(ctx);
                }
                let mut paint = |ui: &mut Ui, column: usize| match (page, column) {
                    (Page::General, 0) => {
                        buddy_widgets::settings::card(ui, |ui| {
                            buddy_widgets::settings::heading(
                                ui,
                                dk2b::plugin::glyph("eye"),
                                tr("Overlay", "Оверлей"),
                            );
                            self.overlay_settings(ui, ru);
                            ui.separator();
                            self.keys.panel(ui, ru);
                        });
                        self.general.language_ui(ui);
                        buddy_widgets::settings::card(ui, |ui| {
                            self.general.developer_ui(ui);
                            if let Some(index) = self.services
                                && let State::Ready(game) = &mut self.entries[index].state
                                && let Some(shared) = game.shared_ui()
                                && shared.dev_confirmation(ui) == Some(false)
                            {
                                self.general.set_developer_mode(true);
                            }
                        });
                    }
                    (Page::General, 1) => {
                        buddy_widgets::settings::card(ui, |ui| {
                            buddy_widgets::settings::heading(
                                ui,
                                dk2b::plugin::glyph("users"),
                                tr("Network profile", "Сетевой профиль"),
                            );
                            if let Some(index) = self.services {
                                if let State::Ready(game) = &mut self.entries[index].state
                                    && let Some(shared) = game.shared_ui()
                                {
                                    shared.profile(ui);
                                } else if matches!(
                                    self.entries[index].state,
                                    State::Idle | State::Failed(_)
                                ) {
                                    start |=
                                        ui.button(tr("Open friends", "Открыть друзей")).clicked();
                                } else {
                                    ui.spinner();
                                }
                            }
                            if let Some(devices) = &mut self.devices {
                                ui.separator();
                                devices.open();
                                if devices.panel(ui, ru) {
                                    self.open_library = true;
                                }
                            }
                        });
                    }
                    (Page::General, _) => {
                        self.general.assistant_ui(ui);
                        self.general.report_ui(ui);
                    }
                    (Page::Game(index), 0) => match &mut self.entries[index].state {
                        State::Ready(game) => game.game_settings(ui),
                        State::Failed(error) => {
                            ui.label(error.as_str());
                        }
                        _ => {
                            ui.spinner();
                        }
                    },
                    (Page::Game(index), _) => {
                        if let State::Ready(game) = &mut self.entries[index].state {
                            edit |= game.library_settings(ui);
                        }
                        if self.entries[index].plugin.library.is_some() {
                            ui.separator();
                            ui.strong(tr("Shared history", "Общая история"));
                            ui.small(tr("Private devices only", "Только свои устройства"));
                            all |= ui
                                .add_sized(
                                    [ui.available_width(), 27.],
                                    Button::new(tr("All recordings   >", "Все записи   >")),
                                )
                                .clicked();
                            edit |= editor_button(ui, ru);
                        }
                    }
                };
                let panel_frame = || {
                    Frame::new()
                        .fill(Color32::from_rgb(30, 35, 43))
                        .stroke(Stroke::new(1_f32, Color32::from_rgb(52, 60, 71)))
                        .corner_radius(9.)
                        .inner_margin(9)
                };
                if page == Page::General {
                    // Three independent cards, fitted into one interaction-aware
                    // scene. No outer or per-column scrolling on General.
                    let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                    let logical_width = width.max(1030.);
                    let key = ui.id().with("general-fixed-fit");
                    let previous = ui
                        .data(|d| d.get_temp::<(f32, Vec2)>(key))
                        .filter(|(w, _)| (*w - logical_width).abs() < 0.5)
                        .map(|(_, size)| size)
                        .unwrap_or(vec2(logical_width, 440.));
                    let fit = |size: Vec2| {
                        (area.width() / size.x.max(logical_width))
                            .min(area.height() / size.y.max(1.))
                            .min(1.)
                            .max(f32::EPSILON)
                    };
                    let scale = fit(previous);
                    let layer = LayerId::new(ui.layer_id().order, key);
                    ctx.set_sublayer(ui.layer_id(), layer);
                    let transform = emath::TSTransform::from_translation(area.min.to_vec2())
                        * emath::TSTransform::from_scaling(scale);
                    ctx.set_transform_layer(layer, transform);
                    let mut content = ui.new_child(
                        UiBuilder::new()
                            .id_salt("general-cards")
                            .layer_id(layer)
                            .max_rect(Rect::from_min_size(Pos2::ZERO, vec2(logical_width, 2048.))),
                    );
                    content.set_clip_rect(transform.inverse() * area);
                    content.spacing_mut().item_spacing = vec2(5., 4.);
                    content.columns(3, |columns| {
                        for (index, column) in columns.iter_mut().enumerate() {
                            let panel = column.scope(|ui| {
                                ui.set_width(ui.available_width());
                                ui.spacing_mut().item_spacing = vec2(5., 4.);
                                ui.style_mut().visuals.override_text_color = None;
                                paint(ui, index);
                            });
                            #[cfg(test)]
                            ctx.data_mut(|d| {
                                let rect = transform * panel.response.rect;
                                d.insert_temp(
                                    Id::new(("settings-extent", index)),
                                    (rect.size(), rect),
                                );
                            });
                            #[cfg(not(test))]
                            let _ = panel;
                        }
                    });
                    let measured = content.min_rect().size().max(vec2(logical_width, 1.));
                    ui.data_mut(|d| d.insert_temp(key, (logical_width, measured)));
                    if (fit(measured) - scale).abs() > 0.001 {
                        ctx.request_repaint();
                        if !ui.input(|i| i.pointer.any_pressed() || i.pointer.any_released()) {
                            ctx.request_discard("fit general settings");
                        }
                    }
                    #[cfg(test)]
                    ctx.data_mut(|d| {
                        d.insert_temp(
                            Id::new("general-fit-bounds"),
                            (area, transform * content.min_rect()),
                        );
                    });
                } else {
                    let mut column = |ui: &mut Ui, index: usize| {
                        panel_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let scroll = ScrollArea::vertical()
                                .id_salt(("settings-content", page, current, index))
                                .max_height(height)
                                .auto_shrink([false, false])
                                .scroll_source(scroll_area::ScrollSource {
                                    drag: false,
                                    ..Default::default()
                                })
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing = vec2(5., 5.);
                                    ui.style_mut().visuals.override_text_color = None;
                                    paint(ui, index);
                                    if narrow {
                                        ui.separator();
                                        paint(ui, 1);
                                    }
                                });
                            #[cfg(test)]
                            ctx.data_mut(|d| {
                                d.insert_temp(
                                    Id::new(("settings-extent", index)),
                                    (scroll.content_size, scroll.inner_rect),
                                )
                            });
                            #[cfg(not(test))]
                            let _ = scroll;
                        });
                    };
                    if narrow {
                        column(ui, 0);
                    } else {
                        ui.columns_const(|[left, right]| {
                            column(left, 0);
                            column(right, 1);
                        });
                    }
                }
            });
        if start && let Some(index) = self.services {
            if matches!(self.entries[index].state, State::Failed(_)) {
                self.entries[index].state = State::Idle;
            }
            self.entries[index].poll(ctx);
        }
        close |= edit || all || response.should_close();
        if close || page != Page::General {
            self.keys.cancel();
        }
        self.settings = (!close).then_some(page);
        if all && let Some(index) = self.entries.iter().position(|g| g.plugin.library.is_some()) {
            self.open_library = true;
            if self.current != index {
                self.activate(ctx, index);
            }
        }
        edit
    }
}
