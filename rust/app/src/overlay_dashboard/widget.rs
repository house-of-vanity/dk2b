use super::*;
use crate::overlay_tooltip::Hover as _;

/// A bounded purchase area and footer shared by both external overlay sizes.
pub(crate) fn show(
    ui: &mut Ui,
    snapshot: Option<&UiSnapshot>,
    icons: &mut Icons,
    knowledge: &ChatText,
    interactive: bool,
    compact: bool,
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
    if let Some(raw) = raw {
        if compact {
            ui.scope(|ui| {
                ui.set_width(ui.available_width());
                group::show_compact(ui, snapshot, raw, icons, knowledge);
            });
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
            raw.is_none_or(|raw| !crate::purchase_progress::owned_items(raw).any(|id| id == p.item))
        })
        .take(4)
        .collect();
    let busy = plan.is_some_and(|p| p.generating);
    let (area, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.), Sense::hover());
    let cell_width = (area.width() - 2.) / 2.;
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
            item(ui, rect, pick, icons, knowledge, raw);
        } else {
            layout::text(
                ui,
                rect,
                ui.id().with(("empty_pick", index)),
                "—",
                10.,
                MUTED,
            );
        }
    }
    let (controls, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.), Sense::hover());
    let mut command = refresh_icon(
        ui,
        Rect::from_min_max(controls.min, controls.max - egui::vec2(18., 0.)),
        snapshot,
        interactive,
        busy,
    );
    if let Some(plan) = plan {
        for (i, intent) in plan.intents.iter().take(4).enumerate() {
            let (icon, label, detail) = goal_text(intent, i, lang(ui), knowledge);
            let rect = Rect::from_min_size(
                controls.min + egui::vec2(81. + i as f32 * 17., 0.),
                egui::vec2(17., 18.),
            );
            let response = ui.interact(
                rect,
                ui.id().with(("vector", &intent.id)),
                if interactive {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                glyph(icon),
                FontId::proportional(11.),
                if plan.selected_intent == intent.id {
                    MINT
                } else {
                    MUTED
                },
            );
            if response.clicked() {
                command = snapshot
                    .live_match_id
                    .map(|match_id| ClientCommand::SelectBuildIntent {
                        match_id,
                        intent_id: intent.id.clone(),
                    });
            }
            response.hud_hover(format!("{label}\n{detail}"));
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
    command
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
    let mid = left + (rect.right() - left) * 0.52;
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
