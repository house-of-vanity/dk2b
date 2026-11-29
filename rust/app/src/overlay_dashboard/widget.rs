use super::*;

/// A bounded purchase area and footer shared by both external overlay sizes.
pub(crate) fn show(
    ui: &mut Ui,
    snapshot: Option<&UiSnapshot>,
    icons: &mut Icons,
    knowledge: &ChatText,
    interactive: bool,
    compact: bool,
) -> Option<ClientCommand> {
    ui.spacing_mut().item_spacing = egui::vec2(3., 3.);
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
            raw.is_none_or(|raw| {
                !crate::purchase_progress::owned_items(raw).any(|id| id == p.item)
                    && knowledge
                        .purchase_progress(raw, &p.item)
                        .assembly
                        .is_none_or(|a| !a.past_half())
            })
        })
        .take(3)
        .collect();
    let busy = plan.is_some_and(|p| p.generating);
    let (area, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), if compact { 57. } else { 100. }),
        Sense::hover(),
    );
    let mut command = None;
    let top = Rect::from_min_size(area.min, egui::vec2(area.width() - 51., 20.));
    layout::text(
        ui,
        top,
        ui.id().with("shop_heading"),
        tr(ui, "Next purchase"),
        11.,
        MUTED,
    );
    let style_rect = Rect::from_min_size(
        egui::pos2(area.right() - 48., area.top()),
        egui::vec2(22., 20.),
    );
    let style = ui.put(
        style_rect,
        egui::Button::new(glyph("scales")).sense(if interactive {
            Sense::click()
        } else {
            Sense::hover()
        }),
    );
    egui::Popup::menu(&style).show(|ui| {
        if let Some(plan) = plan {
            for (i, goal) in plan.intents.iter().take(4).enumerate() {
                let (icon, label, _) = goal_text(goal, i, lang(ui), knowledge);
                if ui
                    .selectable_label(
                        plan.selected_intent == goal.id,
                        format!("{} {label}", glyph(icon)),
                    )
                    .clicked()
                {
                    command =
                        snapshot
                            .live_match_id
                            .map(|match_id| ClientCommand::SelectBuildIntent {
                                match_id,
                                intent_id: goal.id.clone(),
                            });
                }
            }
        }
    });
    let refresh = Rect::from_min_size(
        egui::pos2(area.right() - 22., area.top()),
        egui::vec2(22., 20.),
    );
    if ui
        .put(
            refresh,
            egui::Button::new(glyph("arrow-clockwise")).sense(
                if interactive && !busy && snapshot.overlay_ai_enabled {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            ),
        )
        .on_hover_text(tr(ui, "Refresh recommendations"))
        .clicked()
    {
        command = snapshot
            .live_match_id
            .map(|match_id| ClientCommand::RefreshOverlayPlan { match_id });
    }
    let row_height = if compact { 28. } else { 32. };
    let main = Rect::from_min_size(
        area.min + egui::vec2(0., 22.),
        egui::vec2(area.width(), row_height),
    );
    if let Some(pick) = picks.first() {
        item(ui, main, pick, icons, knowledge, true, compact);
    } else {
        layout::text(
            ui,
            main,
            ui.id().with("shop_empty"),
            if raw.is_none() {
                tr(ui, "Waiting for a match")
            } else if busy {
                tr(ui, "Choosing items…")
            } else if !snapshot.overlay_ai_enabled {
                tr(ui, "AI off")
            } else {
                tr(ui, "Waiting for recommendations")
            },
            11.,
            MUTED,
        );
    }
    if compact {
        // Alternatives stay in two permanent icon slots beside the primary item.
        for (i, pick) in picks.iter().skip(1).enumerate() {
            let rect = Rect::from_min_size(
                egui::pos2(area.right() - 52. + i as f32 * 27., main.top()),
                egui::vec2(24., 23.),
            );
            image(
                ui,
                rect,
                icons
                    .get(ui.ctx(), "items", &pick.item)
                    .map(|t| (t, Color32::WHITE)),
                "package",
            );
            ui.interact(rect, ui.id().with(("alternative", i)), Sense::hover())
                .on_hover_text(format!(
                    "{} · {}\n{}",
                    display_name(knowledge, "items", &pick.item, &pick.item),
                    pick.cost,
                    pick.reason_for(lang(ui))
                ));
        }
    } else {
        for (i, pick) in picks.iter().skip(1).enumerate() {
            let rect = Rect::from_min_size(
                area.min + egui::vec2(i as f32 * (area.width() + 6.) / 2., 75.),
                egui::vec2((area.width() - 6.) / 2., 23.),
            );
            item(ui, rect, pick, icons, knowledge, false, false);
        }
    }
    let (footer, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 18.), Sense::hover());
    ui.painter().hline(
        footer.x_range(),
        footer.top(),
        egui::Stroke::new(0.5_f32, Color32::from_white_alpha(30)),
    );
    let gpm = raw.and(snapshot.metrics.gpm.or(snapshot.farm.gpm));
    let xpm = raw.and(snapshot.metrics.xpm);
    layout::text(
        ui,
        Rect::from_min_size(footer.min, egui::vec2(64., 18.)),
        ui.id().with("gpm"),
        &format!("{} {}", glyph("coins"), layout::number(gpm)),
        10.,
        GOLD,
    );
    layout::text(
        ui,
        Rect::from_min_size(footer.min + egui::vec2(67., 0.), egui::vec2(64., 18.)),
        ui.id().with("xpm"),
        &format!("{} {}", glyph("sparkle"), layout::number(xpm)),
        10.,
        MINT,
    );
    let status = if busy {
        tr(ui, "Updating…")
    } else if plan.is_some_and(|p| p.error.is_some()) {
        tr(ui, "Retry ↻")
    } else if raw.is_some() {
        tr(ui, "● Connected")
    } else {
        tr(ui, "Waiting")
    };
    layout::text(
        ui,
        Rect::from_min_max(egui::pos2(footer.left() + 134., footer.top()), footer.max),
        ui.id().with("connection"),
        status,
        10.,
        MUTED,
    );
    if let Some(error) = plan.and_then(|p| p.error.as_deref()) {
        ui.interact(footer, ui.id().with("error"), Sense::hover())
            .on_hover_text(diagnostic(lang(ui), error));
    }
    command
}

fn item(
    ui: &mut Ui,
    rect: Rect,
    pick: &PurchaseOption,
    icons: &mut Icons,
    knowledge: &ChatText,
    primary: bool,
    compact: bool,
) {
    let art = Rect::from_min_size(rect.min, egui::vec2(if primary { 28. } else { 22. }, 22.));
    image(
        ui,
        art,
        icons
            .get(ui.ctx(), "items", &pick.item)
            .map(|t| (t, Color32::WHITE)),
        "package",
    );
    let right = if compact {
        rect.right() - 57.
    } else {
        rect.right()
    };
    let cost_width = if primary && !compact { 48. } else { 0. };
    let name = Rect::from_min_max(
        egui::pos2(art.right() + 5., rect.top()),
        egui::pos2(right - cost_width, rect.top() + 19.),
    );
    layout::text(
        ui,
        name,
        ui.id().with(("item", primary, &pick.item)),
        &display_name(knowledge, "items", &pick.item, &pick.item),
        if primary { 12. } else { 10.5 },
        Color32::WHITE,
    );
    if cost_width > 0. {
        layout::numeric(
            ui,
            Rect::from_min_max(
                egui::pos2(right - cost_width, rect.top()),
                egui::pos2(right, rect.top() + 19.),
            ),
            &layout::number(Some(pick.cost as f64)),
            11.,
            GOLD,
        );
    }
    let reason = pick.reason_for(lang(ui));
    if primary && !compact {
        layout::text(
            ui,
            Rect::from_min_max(
                egui::pos2(art.right() + 5., rect.top() + 20.),
                egui::pos2(right, rect.bottom()),
            ),
            ui.id().with("item_reason"),
            reason,
            10.,
            MUTED,
        );
    }
    ui.interact(art, ui.id().with(("item_hint", &pick.item)), Sense::hover())
        .on_hover_text(format!(
            "{} · {}\n{reason}",
            display_name(knowledge, "items", &pick.item, &pick.item),
            pick.cost
        ));
}
