//! Frozen pre-composer HUD for visual regression tests only.
use super::*;

pub(crate) fn show(
    ui: &mut Ui,
    snapshot: Option<&UiSnapshot>,
    icons: &mut Icons,
    knowledge: &ChatText,
    interactive: bool,
    compact: bool,
    expanded: &mut bool,
) -> (Option<ClientCommand>, Option<egui::Pos2>) {
    ui.spacing_mut().item_spacing = egui::vec2(1., 1.);
    let Some(snapshot) = snapshot else {
        ui.allocate_ui(egui::vec2(ui.available_width(), 90.), |ui| {
            ui.label(tr(ui, "Connecting…"));
        });
        return (None, None);
    };
    let raw = snapshot
        .live
        .as_ref()
        .filter(|_| snapshot.live_match_id.is_some());
    if let Some(raw) = raw {
        group::show_live(ui, snapshot, raw, icons, knowledge, compact);
    }
    // Reserve the entire divider, including its heading, below the last player.
    let (divider, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 12.), Sense::hover());
    let y = divider.center().y;
    let toggle = Rect::from_center_size(egui::pos2(divider.left() + 9., y), egui::vec2(16., 8.));
    ui.painter().hline(
        (toggle.right() + 1.)..=ui.max_rect().right(),
        y,
        egui::Stroke::new(0.5_f32, Color32::from_white_alpha(28)),
    );
    let response = ui.interact(
        toggle,
        ui.id().with("shop_toggle"),
        if interactive {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let mut visibility_command = None;
    if response.clicked() {
        *expanded = !*expanded;
        visibility_command = Some(ClientCommand::SetRecommendationsVisible(*expanded));
    }
    let center = toggle.center();
    let points = if *expanded {
        vec![
            center + egui::vec2(-2.5, -1.),
            center + egui::vec2(0., 1.5),
            center + egui::vec2(2.5, -1.),
        ]
    } else {
        vec![
            center + egui::vec2(-1., -2.5),
            center + egui::vec2(1.5, 0.),
            center + egui::vec2(-1., 2.5),
        ]
    };
    ui.painter().add(egui::Shape::line(
        points,
        egui::Stroke::new(1.2_f32, if response.hovered() { MINT } else { MUTED }),
    ));
    if *expanded {
        let header = Rect::from_min_max(
            egui::pos2(toggle.right() + 3., toggle.top() - 1.),
            egui::pos2(ui.max_rect().right() - 2., toggle.bottom() + 1.),
        );
        ui.painter()
            .rect_filled(header, 0., Color32::from_rgb(12, 19, 28));
        layout::text(
            ui,
            header,
            ui.id().with("recommendations_heading"),
            tr(ui, "Recommendations"),
            8.,
            MINT,
        );
    }
    response.hud_hover(tr(
        ui,
        if *expanded {
            "Hide item suggestions"
        } else {
            "Show item suggestions"
        },
    ));
    let hero = raw
        .and_then(|r| r["hero"]["name"].as_str())
        .unwrap_or("")
        .trim_start_matches("npc_dota_hero_");
    let plan = snapshot
        .overlay_plan
        .as_ref()
        .filter(|p| p.hero.trim_start_matches("npc_dota_hero_") == hero);
    let picks: Vec<_> = plan
        .into_iter()
        .flat_map(|p| &p.purchases)
        .filter(|p| {
            raw.is_none_or(|raw| !crate::purchase_progress::owns_recommendation(raw, &p.item))
        })
        .take(4)
        .collect();
    let busy = plan.is_some_and(|p| p.generating);
    let fraction = ui
        .ctx()
        .animate_bool_with_time(ui.id().with("shop_open"), *expanded, 0.14);
    let (area, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), SHOP_HEIGHT * fraction),
        Sense::hover(),
    );
    let mut shop_ui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(
        area.min,
        egui::vec2(area.width(), SHOP_HEIGHT),
    )));
    shop_ui.set_clip_rect(ui.clip_rect().intersect(area));
    if !*expanded {
        shop_ui.disable();
    }
    if fraction > 0.001 {
        let direction_width = 36.;
        let cell_width = (area.width() - direction_width - 4.) / 2.;
        if picks.is_empty() && raw.is_some() {
            let message = tr(
                ui,
                if busy {
                    "Choosing items…"
                } else if plan.is_some_and(|p| p.recommendations_started) {
                    "No current item suggestions."
                } else {
                    "Keep buying items to get recommendations."
                },
            );
            let mut child =
                shop_ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(
                    area.min + egui::vec2(2., 2.),
                    egui::vec2(area.width() - direction_width - 4., SHOP_HEIGHT - 4.),
                )));
            child.add(egui::Label::new(RichText::new(message).size(9.).color(MUTED)).wrap());
        }
        for index in 0..4 {
            let rect = Rect::from_min_size(
                area.min
                    + egui::vec2(
                        (index % 2) as f32 * (cell_width + 2.),
                        (index / 2) as f32 * PICK_ROW,
                    ),
                egui::vec2(cell_width, PICK_ROW - 1.),
            );
            if let Some(pick) = picks.get(index) {
                item(&mut shop_ui, rect, pick, icons, knowledge, raw);
            } else if !picks.is_empty() {
                layout::text(
                    &mut shop_ui,
                    rect,
                    ui.id().with(("empty_pick", index)),
                    "—",
                    10.,
                    MUTED,
                );
            }
        }
    }
    let editable = interactive && ui.ctx().viewport_id() != crate::ui::archive_viewport_id();
    let mut direction_command = None;
    if *expanded && fraction > 0.99 {
        let direction_area =
            Rect::from_min_max(egui::pos2(area.right() - 34., area.top()), area.max);
        for (index, &purpose) in BuildPurpose::SHOP_FOCUSES.iter().enumerate() {
            let rect = Rect::from_min_size(
                direction_area.min + egui::vec2((index % 2) as f32 * 17., (index / 2) as f32 * 14.),
                egui::vec2(16., 13.),
            );
            let response = ui.interact(
                rect,
                ui.id().with(("direction", purpose.key())),
                if editable {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            let selected = snapshot
                .overlay_plan
                .as_ref()
                .is_some_and(|plan| plan.selected_intent == purpose.key());
            if selected {
                ui.painter()
                    .rect_filled(rect, 2., MINT.gamma_multiply(0.16));
            }
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                glyph(purpose.icon()),
                FontId::proportional(11.),
                if selected || response.hovered() {
                    MINT
                } else {
                    MUTED
                },
            );
            crate::overlay_tooltip::button_label(&response, purpose.label(lang(ui)));
            if response.clicked() {
                direction_command =
                    snapshot
                        .live_match_id
                        .map(|match_id| ClientCommand::SelectBuildIntent {
                            match_id,
                            intent_id: purpose.key().into(),
                        });
            }
        }
    }
    let (controls, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.), Sense::hover());
    let stack_stats = controls.width() < 80. + BuildPurpose::SHOP_FOCUSES.len() as f32 * 15. + 30.;
    let stats_width = if stack_stats { 41. } else { 80. };
    let mut command = if *expanded {
        refresh_icon(
            ui,
            Rect::from_min_max(controls.min, controls.max - egui::vec2(11., 0.)),
            snapshot,
            editable && *expanded,
            busy,
        )
    } else {
        None
    };
    if !*expanded {
        command = None;
    }
    command = direction_command.or(command);
    let draft_rect = Rect::from_min_size(
        controls.right_top() + egui::vec2(-47., 2.),
        egui::vec2(14., 16.),
    );
    let draft = ui.interact(
        draft_rect,
        ui.id().with("draft_editor"),
        if editable {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    ui.painter().text(
        draft_rect.center(),
        Align2::CENTER_CENTER,
        glyph("users"),
        FontId::proportional(11.),
        if draft.hovered() { MINT } else { MUTED },
    );
    if draft.hud_hover(tr(ui, "Draft")).clicked() {
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::new("draft_picker_request"), draft_rect));
    }
    let footer = controls;
    if fraction > 0.01 {
        ui.painter().hline(
            footer.x_range(),
            footer.top(),
            egui::Stroke::new(0.5_f32, Color32::from_white_alpha(30)),
        );
    }
    let gpm = raw.and(snapshot.metrics.gpm.or(snapshot.farm.gpm));
    let xpm = raw.and(snapshot.metrics.xpm);
    let stats_rect = Rect::from_min_size(footer.min, egui::vec2(stats_width, footer.height()));
    let ru = lang(ui) == Language::Russian;
    for (index, (unit, value, tint)) in [("GPM", gpm, GOLD), ("XPM", xpm, BLUE)]
        .into_iter()
        .enumerate()
    {
        let cell = if stack_stats {
            Rect::from_min_size(
                stats_rect.min + egui::vec2(0., index as f32 * 10.),
                egui::vec2(stats_width, 10.),
            )
        } else {
            Rect::from_min_size(
                stats_rect.min + egui::vec2(index as f32 * 40., 0.),
                egui::vec2(39., 20.),
            )
        };
        ui.painter_at(cell).text(
            cell.left_center(),
            Align2::LEFT_CENTER,
            format!("{unit} {}", layout::number(value)),
            FontId::proportional(8.),
            tint,
        );
    }
    ui.interact(stats_rect, ui.id().with("farm_summary"), Sense::hover())
        .hud_hover_ui(|ui| {
            ui.label(
                RichText::new(if ru {
                    "Темп за минуту"
                } else {
                    "Per minute"
                })
                .strong(),
            );
            let mut row = |name: &str, gold: String, xp: String, muted: bool| {
                let (r, _) =
                    ui.allocate_exact_size(egui::vec2(ui.available_width(), 13.), Sense::hover());
                let name_rect = Rect::from_min_max(r.min, egui::pos2(r.right() - 90., r.bottom()));
                ui.painter_at(name_rect).text(
                    name_rect.left_center(),
                    Align2::LEFT_CENTER,
                    name,
                    FontId::proportional(10.),
                    if muted { MUTED } else { Color32::WHITE },
                );
                for (offset, value, tint) in [(48., gold, GOLD), (1., xp, BLUE)] {
                    ui.painter().text(
                        egui::pos2(r.right() - offset, r.center().y),
                        Align2::RIGHT_CENTER,
                        value,
                        FontId::proportional(10.),
                        if muted { MUTED } else { tint },
                    );
                }
            };
            row(
                if ru { "Игрок" } else { "Player" },
                if ru { "Золото" } else { "Gold" }.into(),
                if ru { "Опыт" } else { "XP" }.into(),
                false,
            );
            row(
                if ru { "Вы" } else { "You" },
                layout::number(gpm),
                layout::number(xpm),
                false,
            );
            for peer in &snapshot.teammates {
                let state = &peer.frame.state;
                let metric = |key: &str| {
                    layout::number(
                        state["metrics"][key]
                            .as_f64()
                            .or_else(|| state["player"][key].as_f64()),
                    )
                };
                let name = if peer.stale {
                    format!("◌ {}", peer.nickname)
                } else {
                    peer.nickname.clone()
                };
                row(&name, metric("gpm"), metric("xpm"), peer.stale);
            }
            for opponent in &snapshot.party.opponent_stats {
                row(
                    &crate::entities::hero_title(
                        opponent.hero.trim_start_matches("npc_dota_hero_"),
                    ),
                    layout::number(opponent.gpm.map(|v| v as f64)),
                    layout::number(opponent.xpm.map(|v| v as f64)),
                    false,
                );
            }
            if snapshot.teammates.iter().any(|p| p.stale) {
                ui.weak(if ru {
                    "◌ Последние известные значения"
                } else {
                    "◌ Last known values"
                });
            }
            if let Some(cs) = snapshot.farm.cs_per_min {
                ui.label(format!(
                    "{}  {cs:.1}",
                    if ru {
                        "Ваши добивания/мин"
                    } else {
                        "Your last hits/min"
                    }
                ));
            }
            if let Some(change) = snapshot.farm.gpm_change {
                ui.label(format!(
                    "{}  {change:+.0}",
                    if ru {
                        "Изменение GPM"
                    } else {
                        "GPM change"
                    }
                ));
            }
        });
    let connected = raw.is_some()
        && snapshot
            .health
            .last_received
            .is_some_and(|last| crate::model::now_ms().saturating_sub(last) < 10_000);
    let status = if connected {
        tr(ui, "● Connected")
    } else {
        tr(ui, "Waiting")
    };
    let mut hint = status.to_owned();
    if busy {
        hint.push_str(&format!("\n{}", tr(ui, "Updating…")));
    }
    if let Some(error) = plan.and_then(|p| p.error.as_deref()) {
        hint.push_str(&format!("\n{}", diagnostic(lang(ui), error)));
    }
    let indicator = Rect::from_center_size(
        egui::pos2(footer.right() - 5.5, footer.center().y),
        egui::vec2(11., 18.),
    );
    let phase = ui.input(|i| i.time) * std::f64::consts::TAU / 4.;
    let brightness = 0.75 + 0.15 * phase.sin() as f32;
    let color = if connected { MINT } else { GOLD };
    ui.painter()
        .circle_filled(indicator.center(), 3., color.gamma_multiply(brightness));
    ui.interact(indicator, ui.id().with("connection"), Sense::hover())
        .hud_hover(hint);
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(50));
    let note_corner = draft_rect.left_top() - egui::vec2(2., 0.);
    (visibility_command.or(command), Some(note_corner))
}
