use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Page {
    General,
    Network,
    Game,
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
            self.settings = Some(Page::Network);
        }
    }

    pub(super) fn settings_window(&mut self, ctx: &Context, ru: bool) -> bool {
        let Some(mut page) = self.settings else {
            return false;
        };
        let mut close = false;
        let mut edit = false;
        let mut all = false;
        let mut start = false;
        let tr = |en, rus| if ru { rus } else { en };
        let viewport = ctx.content_rect().size();
        let width = (viewport.x - 50.).clamp(320., 755.);
        let height = (viewport.y - 100.).clamp(168., 370.);
        let response = Modal::new(Id::new("buddy-settings"))
            .frame(
                Frame::popup(ctx.style().as_ref())
                    .inner_margin(12)
                    .corner_radius(13)
                    .stroke(Stroke::new(1_f32, Color32::from_rgb(74, 76, 81))),
            )
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.set_height(height + 63.);
                ui.spacing_mut().item_spacing = vec2(6., 5.);
                ui.spacing_mut().button_padding = vec2(6., 3.);
                ui.spacing_mut().interact_size.y = 22.;
                let current = self.current;
                let name = self.entries[current].plugin.name;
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
                    let space = ((ui.available_width() - 54.) / 3.).clamp(78., 145.);
                    for (tab, label, icon) in [
                        (Page::General, tr("General", "Общие"), "gear"),
                        (Page::Network, tr("Connections", "Подключения"), "users"),
                        (Page::Game, name, "game-controller"),
                    ] {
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
                let library = self.entries[current].plugin.library.is_some();
                let mut paint = |ui: &mut Ui, right: bool| match (page, right) {
                    (Page::General, side) => {
                        if !side {
                            self.keys.panel(ui, ru);
                        }
                        if let Some(index) = self.services {
                            if let State::Ready(game) = &mut self.entries[index].state
                                && let Some(shared) = game.shared_ui()
                            {
                                shared.general(ui, side);
                            } else if matches!(
                                self.entries[index].state,
                                State::Idle | State::Failed(_)
                            ) {
                                start |= ui
                                    .button(tr("Open Dota settings", "Настройки Dota"))
                                    .clicked();
                            } else {
                                ui.spinner();
                            }
                        }
                    }
                    (Page::Network, false) => {
                        if let Some(devices) = &mut self.devices {
                            devices.open();
                            if devices.panel(ui, ru) {
                                self.open_library = true;
                            }
                        }
                    }
                    (Page::Network, true) => {
                        if let Some(index) = self.services {
                            if let State::Ready(game) = &mut self.entries[index].state
                                && let Some(shared) = game.shared_ui()
                            {
                                shared.profile(ui);
                                ui.small(tr(
                                    "Use this profile ID for friends.",
                                    "ID профиля для добавления в друзья.",
                                ));
                            } else if matches!(
                                self.entries[index].state,
                                State::Idle | State::Failed(_)
                            ) {
                                start |= ui.button(tr("Open friends", "Открыть друзей")).clicked();
                            } else {
                                ui.spinner();
                            }
                        }
                        ui.add_space(4.);
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.add(
                                Image::new((
                                    self.logos
                                        .iter()
                                        .zip(&self.entries)
                                        .find(|(_, e)| e.plugin.library.is_some())
                                        .map(|(logo, _)| logo.texture.id())
                                        .unwrap_or(self.logos[current].texture.id()),
                                    vec2(28., 28.),
                                ))
                                .corner_radius(5.),
                            );
                            ui.vertical(|ui| {
                                ui.strong(tr("Shared history", "Общая история"));
                                ui.small(tr("Private devices only", "Только свои устройства"));
                            });
                        });
                        all = ui
                            .add_sized(
                                [ui.available_width(), 27.],
                                Button::new(tr("All recordings   ›", "Все записи   ›"))
                                    .corner_radius(6.),
                            )
                            .clicked();
                    }
                    (Page::Game, false) => {
                        if let State::Ready(game) = &mut self.entries[current].state {
                            game.game_settings(ui);
                        }
                        if library {
                            edit = editor_button(ui, ru);
                        }
                    }
                    (Page::Game, true) => {
                        if library {
                            if let State::Ready(game) = &mut self.entries[current].state {
                                game.library_settings(ui);
                            }
                        } else {
                            self.keys.panel(ui, ru);
                            edit = editor_button(ui, ru);
                        }
                    }
                };
                let mut column = |ui: &mut Ui, index: usize| {
                    let frame = Frame::new()
                        .fill(Color32::from_rgb(30, 35, 43))
                        .stroke(Stroke::new(1_f32, Color32::from_rgb(52, 60, 71)))
                        .corner_radius(9.)
                        .inner_margin(9);
                    frame.show(ui, |ui| {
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
                                paint(ui, index == 1);
                                if narrow {
                                    ui.separator();
                                    paint(ui, true);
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
