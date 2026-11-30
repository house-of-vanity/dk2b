use super::*;
use crate::model::BuildPurpose;
use crate::overlay_tooltip::Hover as _;

/// A bounded purchase area and footer shared by both external overlay sizes.
pub(crate) fn show(
    ui: &mut Ui,
    snapshot: Option<&UiSnapshot>,
    icons: &mut Icons,
    knowledge: &ChatText,
    interactive: bool,
    compact: bool,
    expanded: &mut bool,
) -> Option<ClientCommand> {
    ui.spacing_mut().item_spacing = egui::vec2(1., 1.);
    let Some(snapshot) = snapshot else {
        ui.allocate_ui(egui::vec2(ui.available_width(), 90.), |ui| {
            ui.label(tr(ui, "Connecting…"));
        });
        return None;
    };
    let raw = snapshot
        .live
        .as_ref()
        .filter(|_| snapshot.live_match_id.is_some());
    let origin = ui.next_widget_position();
    let toggle = Rect::from_min_size(origin, egui::vec2(11., 10.));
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
    response.hud_hover(tr(
        ui,
        if *expanded {
            "Hide item suggestions"
        } else {
            "Show item suggestions"
        },
    ));
    ui.allocate_space(egui::vec2(ui.available_width(), 10.));
    if let Some(raw) = raw {
        if compact {
            group::show_compact(ui, snapshot, raw, icons, knowledge);
        } else {
            group::show(ui, snapshot, raw, icons, knowledge, None);
        }
    }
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
        egui::vec2(ui.available_width(), 52. * fraction),
        Sense::hover(),
    );
    let mut shop_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_size(area.min, egui::vec2(area.width(), 52.))),
    );
    shop_ui.set_clip_rect(ui.clip_rect().intersect(area));
    if !*expanded {
        shop_ui.disable();
    }
    if fraction > 0.001 {
        let cell_width = (area.width() - 2.) / 2.;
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
                    egui::vec2(area.width() - 4., 48.),
                )));
            child.add(egui::Label::new(RichText::new(message).size(9.).color(MUTED)).wrap());
        }
        for index in 0..4 {
            let rect = Rect::from_min_size(
                area.min
                    + egui::vec2(
                        (index % 2) as f32 * (cell_width + 2.),
                        (index / 2) as f32 * 26.,
                    ),
                egui::vec2(cell_width, 25.),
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
    let (controls, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.), Sense::hover());
    let mut command = refresh_icon(
        ui,
        Rect::from_min_max(controls.min, controls.max - egui::vec2(18., 0.)),
        snapshot,
        interactive && *expanded,
        busy,
    );
    if let Some(plan) = plan {
        let rect = Rect::from_min_size(
            controls.min + egui::vec2(81., 0.),
            egui::vec2((controls.width() - 119.).max(24.), 18.),
        );
        if let Some(id) = focus_picker(ui, rect, plan, interactive, true) {
            command = snapshot
                .live_match_id
                .map(|match_id| ClientCommand::SelectBuildIntent {
                    match_id,
                    intent_id: id,
                });
        }
    }
    let footer = controls;
    ui.painter().hline(
        footer.x_range(),
        footer.top(),
        egui::Stroke::new(0.5_f32, Color32::from_white_alpha(30)),
    );
    let gpm = raw.and(snapshot.metrics.gpm.or(snapshot.farm.gpm));
    let xpm = raw.and(snapshot.metrics.xpm);
    let stats_rect = Rect::from_min_size(footer.min, egui::vec2(80., 18.));
    let ru = lang(ui) == Language::Russian;
    for (index, (unit, value, tint)) in [("GPM", gpm, GOLD), ("XPM", xpm, BLUE)]
        .into_iter()
        .enumerate()
    {
        let pos = stats_rect.min + egui::vec2(index as f32 * 40., 0.);
        let cell = Rect::from_min_size(pos, egui::vec2(39., 18.));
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
        egui::pos2(footer.right() - 9., footer.center().y),
        egui::vec2(18., 18.),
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
    visibility_command.or(command)
}

fn item(
    ui: &mut Ui,
    rect: Rect,
    pick: &PurchaseOption,
    icons: &mut Icons,
    knowledge: &ChatText,
    raw: Option<&Value>,
) {
    let art_box = Rect::from_min_size(rect.min + egui::vec2(0., 4.), egui::vec2(20., 16.));
    if let Some(texture) = icons.get(ui.ctx(), "items", &pick.item) {
        let size = texture.size_vec2();
        let fitted = size * (art_box.width() / size.x).min(art_box.height() / size.y);
        image(
            ui,
            Rect::from_center_size(art_box.center(), fitted),
            Some((texture, Color32::WHITE)),
            "package",
        );
    }
    let left = rect.left() + 22.;
    let title = display_name(knowledge, "items", &pick.item, &pick.item);
    layout::text(
        ui,
        Rect::from_min_max(
            egui::pos2(left, rect.top()),
            egui::pos2(rect.right(), rect.top() + 12.),
        ),
        ui.id().with(("pick_name", &pick.item)),
        &title,
        8.,
        Color32::WHITE,
    );
    let cost = format!("{} {}", glyph("coins"), pick.cost);
    let mid = (left
        + ui.painter()
            .layout_no_wrap(cost.clone(), FontId::proportional(8.), GOLD)
            .size()
            .x
        + 3.)
        .min(rect.right() - 24.);
    layout::text(
        ui,
        Rect::from_min_max(
            egui::pos2(left, rect.top() + 12.),
            egui::pos2(mid, rect.bottom()),
        ),
        ui.id().with(("cost", &pick.item)),
        &cost,
        8.,
        GOLD,
    );
    let missing = raw.and_then(|r| {
        r["player"]["gold"].as_u64().map(|gold| {
            let owned = knowledge
                .purchase_progress(r, &pick.item)
                .assembly
                .map_or(0, |a| a.owned);
            pick.cost.saturating_sub(owned).saturating_sub(gold)
        })
    });
    let deficit = missing
        .map(|n| {
            if n > 0 {
                format!("−{n}")
            } else {
                "✓".into()
            }
        })
        .unwrap_or_else(|| "—".into());
    layout::text(
        ui,
        Rect::from_min_max(egui::pos2(mid + 2., rect.top() + 12.), rect.max),
        ui.id().with(("missing", &pick.item)),
        &deficit,
        8.,
        if missing == Some(0) {
            MINT
        } else {
            Color32::from_rgb(245, 120, 120)
        },
    );
    ui.interact(
        art_box,
        ui.id().with(("pick_hint", &pick.item)),
        Sense::hover(),
    )
    .hud_hover(format!(
        "{title} · {}\n{}",
        pick.cost,
        pick.reason_for(lang(ui))
    ));
}
/// Draw a bare rotating arrow; reserve the same slot while idle and busy.
pub(super) fn refresh_icon(
    ui: &mut Ui,
    row: Rect,
    snapshot: &UiSnapshot,
    interactive: bool,
    busy: bool,
) -> Option<ClientCommand> {
    let id = ui.id().with(("purchase_refresh", snapshot.live_match_id));
    let now = ui.input(|i| i.time);
    let mut pending = ui.ctx().data_mut(|d| d.get_temp::<(f64, bool)>(id));
    if let Some((started, observed)) = pending {
        pending = if now - started > 30. || (observed && !busy) {
            None
        } else {
            Some((started, observed || busy))
        };
    }
    let spinning = busy || pending.is_some();
    let enabled =
        interactive && snapshot.overlay_ai_enabled && snapshot.live_match_id.is_some() && !spinning;
    let rect = Rect::from_min_size(
        egui::pos2(row.right() - 18., row.top() + 2.),
        egui::vec2(18., 18.),
    );
    let response = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let clicked = enabled && response.clicked();
    if clicked {
        pending = Some((now, false));
    }
    ui.ctx().data_mut(|d| {
        if let Some(state) = pending {
            d.insert_temp(id, state);
        } else {
            d.remove::<(f64, bool)>(id);
        }
    });
    let angle = if spinning || clicked {
        (now * 3.) as f32
    } else {
        -0.7
    };
    let center = rect.center();
    let color = if response.hovered() && enabled {
        MINT
    } else {
        MUTED.gamma_multiply(0.75)
    };
    let points: Vec<_> = (0..22)
        .map(|i| center + egui::Vec2::angled(angle + i as f32 / 21. * 4.8) * 5.)
        .collect();
    let end = *points.last().unwrap();
    ui.painter()
        .add(egui::Shape::line(points, egui::Stroke::new(1.2_f32, color)));
    let tangent = egui::Vec2::angled(angle + 4.8 + std::f32::consts::FRAC_PI_2);
    ui.painter().line_segment(
        [end, end - tangent.rot90() * 2.5 - tangent * 2.5],
        egui::Stroke::new(1.2_f32, color),
    );
    ui.painter().line_segment(
        [end, end + tangent.rot90() * 2.5 - tangent * 2.5],
        egui::Stroke::new(1.2_f32, color),
    );
    if spinning || clicked {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    }
    response.hud_hover(tr(
        ui,
        if spinning || clicked {
            "Updating…"
        } else {
            "Refresh recommendations"
        },
    ));
    if clicked {
        snapshot
            .live_match_id
            .map(|match_id| ClientCommand::RefreshOverlayPlan { match_id })
    } else {
        None
    }
}

/// Anchored popup keeps all focuses reachable without reflowing the tiny HUD.
pub(super) fn focus_picker(
    ui: &mut Ui,
    rect: Rect,
    plan: &crate::model::OverlayPlan,
    interactive: bool,
    compact: bool,
) -> Option<String> {
    let mut selected = None;
    let language = lang(ui);
    let title = plan
        .intents
        .iter()
        .find(|i| i.id == plan.selected_intent)
        .and_then(|i| i.purpose)
        .map_or("Self", |p| p.label(language));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    child.add_enabled_ui(interactive, |ui| {
        egui::ComboBox::from_id_salt("purchase_focus")
            .width(rect.width())
            .truncate()
            .selected_text(RichText::new(title).size(if compact { 8. } else { 11. }))
            .show_ui(ui, |ui| {
                for &purpose in BuildPurpose::SHOP_FOCUSES {
                    if ui
                        .selectable_label(
                            plan.selected_intent == purpose.key(),
                            purpose.label(language),
                        )
                        .on_hover_text(format!(
                            "{} {}",
                            glyph(purpose.icon()),
                            purpose.description(language)
                        ))
                        .clicked()
                    {
                        selected = Some(purpose.key().into());
                    }
                }
            });
    });
    selected
}

#[cfg(test)]
mod collapse_tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn collapse_keeps_hero_and_toggle_fixed_and_removes_only_purchase_height() {
        for width in [184., 320.] {
            let ctx = egui::Context::default();
            crate::ui::install_font(&ctx);
            let dir = tempfile::tempdir().unwrap();
            let knowledge = ChatText::new(dir.path().into());
            let mut icons = Icons::new(crate::config::Config {
                port: 0,
                ..Default::default()
            });
            let mut snapshot = UiSnapshot {
                live_match_id: Some(1),
                live: Some(
                    json!({"hero":{"name":"npc_dota_hero_enigma","alive":true,"health":600,"max_health":1000}}),
                ),
                ..Default::default()
            };
            snapshot.party.nickname = "Player".into();
            let mut expanded = true;
            let mut time = 0.;
            let mut frame = |events: Vec<egui::Event>| {
                time += 0.2;
                let mut toggle = Rect::NOTHING;
                let mut height = 0.;
                let mut action = None;
                let output = ctx.run(
                    egui::RawInput {
                        time: Some(time),
                        screen_rect: Some(Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width, 260.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let top = ui.next_widget_position().y;
                            action = show(
                                ui,
                                Some(&snapshot),
                                &mut icons,
                                &knowledge,
                                true,
                                true,
                                &mut expanded,
                            );
                            toggle = ctx.read_response(ui.id().with("shop_toggle")).unwrap().rect;
                            height = ui.next_widget_position().y - top;
                        });
                    },
                );
                let hero = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.job.text == "Player" => Some(t.pos),
                        _ => None,
                    })
                    .unwrap();
                (toggle, height, hero, action)
            };
            let open = frame(vec![]);
            let press = |at, pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            frame(vec![
                egui::Event::PointerMoved(open.0.center()),
                press(open.0.center(), true),
            ]);
            let clicked = frame(vec![press(open.0.center(), false)]);
            assert!(matches!(
                clicked.3,
                Some(ClientCommand::SetRecommendationsVisible(false))
            ));
            let closed = frame(vec![]);
            assert_eq!(open.0, closed.0);
            assert_eq!(open.2, closed.2);
            assert!(
                (open.1 - closed.1 - 52.).abs() < 1.,
                "Unexpected height change at {width}: {} -> {}",
                open.1,
                closed.1
            );
            frame(vec![press(closed.0.center(), true)]);
            let reopened = frame(vec![press(closed.0.center(), false)]);
            assert!(matches!(
                reopened.3,
                Some(ClientCommand::SetRecommendationsVisible(true))
            ));
            let restored = frame(vec![]);
            assert_eq!(restored.1, open.1);
            assert_eq!(restored.2, open.2);
        }
    }
}
