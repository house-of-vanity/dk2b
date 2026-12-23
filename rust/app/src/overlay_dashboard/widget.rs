use super::*;
use crate::model::BuildPurpose;
use crate::overlay_tooltip::Hover as _;

const PICK_ROW: f32 = 22.;
#[cfg(test)]
const SHOP_HEIGHT: f32 = PICK_ROW * 2.;

/// A bounded purchase area and footer shared by both external overlay sizes.
#[cfg(test)]
#[path = "widget_legacy_tests.rs"]
mod legacy;
#[cfg(test)]
pub(crate) use legacy::show;

pub(crate) fn collapse_header(
    ui: &mut Ui,
    title: &str,
    interactive: bool,
    expanded: &mut bool,
) -> bool {
    // Reserve the entire divider, including its heading, below the last player.
    let (divider, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 12.), Sense::hover());
    let y = divider.center().y;
    let toggle = Rect::from_center_size(egui::pos2(divider.left() + 9., y), egui::vec2(16., 8.));
    let heading_width = ui
        .painter()
        .layout_no_wrap(title.to_owned(), FontId::proportional(8.), MINT)
        .size()
        .x;
    let line_start = toggle.right() + heading_width + 7.;
    ui.painter().hline(
        line_start.min(ui.max_rect().right())..=ui.max_rect().right(),
        y,
        egui::Stroke::new(0.5_f32, Color32::from_white_alpha(28)),
    );
    let response = ui.interact(
        Rect::from_min_max(
            divider.min,
            egui::pos2(line_start.min(divider.right()), divider.bottom()),
        ),
        ui.id().with("shop_toggle"),
        if interactive {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if response.clicked() {
        *expanded = !*expanded;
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
    {
        let header = Rect::from_min_max(
            egui::pos2(toggle.right() + 3., toggle.top() - 1.),
            egui::pos2(ui.max_rect().right() - 2., toggle.bottom() + 1.),
        );
        layout::text(
            ui,
            header,
            ui.id().with("recommendations_heading"),
            title,
            8.,
            MINT,
        );
    }
    let clicked = response.clicked();
    response.hud_hover(tr(
        ui,
        if *expanded {
            "Hide item suggestions"
        } else {
            "Show item suggestions"
        },
    ));
    clicked
}

pub(crate) fn recommendations(
    ui: &mut Ui,
    snapshot: &UiSnapshot,
    icons: &mut Icons,
    knowledge: &ChatText,
    interactive: bool,
    dense: bool,
    data: &crate::ui::overlay_contract::Recommendation,
) -> Option<ClientCommand> {
    let raw = snapshot
        .live
        .as_ref()
        .filter(|_| snapshot.live_match_id.is_some());
    let hero = raw
        .and_then(|r| r["hero"]["name"].as_str())
        .unwrap_or("")
        .trim_start_matches("npc_dota_hero_");
    let plan = snapshot
        .overlay_plan
        .as_ref()
        .filter(|p| p.hero.trim_start_matches("npc_dota_hero_") == hero);
    let picks = &data.items;
    let rows = data.limit.div_ceil(if data.limit == 1 { 1 } else { 2 });
    let fixed_goal = data.goal != "current";
    let pitch = if dense { 14. } else { 17. };
    let (across, down) = if rows == 1 { (3, 11.) } else { (2, 14.) };
    let strip = pitch * across as f32;
    let direction_width = if fixed_goal { 0. } else { strip + 2. };
    let height = PICK_ROW * rows as f32;
    let busy = plan.is_some_and(|p| p.generating);
    let (area, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
    {
        let mut shop_ui = ui.new_child(egui::UiBuilder::new().max_rect(area));
        shop_ui.set_clip_rect(ui.clip_rect().intersect(area));
        let columns = if data.limit == 1 { 1 } else { 2 };
        let cell_width = (area.width() - direction_width - 4.) / columns as f32;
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
                    egui::vec2(area.width() - direction_width - 4., height - 4.),
                )));
            child.add(egui::Label::new(RichText::new(message).size(9.).color(MUTED)).wrap());
        }
        for index in 0..data.limit {
            let rect = Rect::from_min_size(
                area.min
                    + egui::vec2(
                        (index % columns) as f32 * (cell_width + 2.),
                        (index / columns) as f32 * PICK_ROW,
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
    if !fixed_goal {
        let origin = egui::pos2(area.right() - strip, area.top());
        for (index, &purpose) in BuildPurpose::SHOP_FOCUSES.iter().enumerate() {
            let rect = Rect::from_min_size(
                origin
                    + egui::vec2(
                        (index % across) as f32 * pitch,
                        (index / across) as f32 * down,
                    ),
                egui::vec2(pitch - 1., down - 1.),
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
    direction_command
}

pub(crate) fn farm_summary(ui: &mut Ui, snapshot: &UiSnapshot) {
    let raw = snapshot
        .live
        .as_ref()
        .filter(|_| snapshot.live_match_id.is_some());
    let (controls, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.), Sense::hover());
    let stats_width = controls.width().min(136.);
    let stack_stats = stats_width < 79.;
    let gpm = raw.and(snapshot.metrics.gpm.or(snapshot.farm.gpm));
    let xpm = raw.and(snapshot.metrics.xpm);
    let stats_rect = controls;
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
                stats_rect.min + egui::vec2(index as f32 * stats_width * 0.5, 0.),
                egui::vec2(stats_width * 0.5 - 1., 20.),
            )
        };
        let size = if stack_stats {
            8.
        } else {
            (stats_width / 10.).min(12.)
        };
        let painter = ui.painter_at(cell);
        let label = format!("{unit} {}", layout::number(value));
        let mut galley = painter.layout_no_wrap(label, FontId::proportional(size), tint);
        if galley.size().x > cell.width() {
            let fit = size * (cell.width() - 1.).max(1.) / galley.size().x;
            galley =
                painter.layout_no_wrap(galley.job.text.clone(), FontId::proportional(fit), tint);
        }
        painter.galley(
            cell.left_center() - egui::vec2(0., galley.size().y / 2.),
            galley,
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
}

pub(crate) fn draft_button(ui: &mut Ui, interactive: bool) -> egui::Pos2 {
    let editable = interactive && ui.ctx().viewport_id() != crate::ui::archive_viewport_id();
    let (controls, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.), Sense::hover());
    let draft_rect = Rect::from_min_size(
        controls.left_top() + egui::vec2(0., 2.),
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
    draft_rect.left_top() - egui::vec2(2., 0.)
}

pub(crate) fn refresh(
    ui: &mut Ui,
    snapshot: &UiSnapshot,
    interactive: bool,
    expanded: bool,
) -> Option<ClientCommand> {
    let busy = snapshot.overlay_plan.as_ref().is_some_and(|p| p.generating);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.), Sense::hover());
    if expanded {
        refresh_icon(
            ui,
            rect,
            snapshot,
            interactive && ui.ctx().viewport_id() != crate::ui::archive_viewport_id(),
            busy,
        )
    } else {
        None
    }
}

pub(crate) fn connection(ui: &mut Ui, snapshot: &UiSnapshot) {
    let raw = snapshot
        .live
        .as_ref()
        .filter(|_| snapshot.live_match_id.is_some());
    let hero = raw
        .and_then(|r| r["hero"]["name"].as_str())
        .unwrap_or("")
        .trim_start_matches("npc_dota_hero_");
    let plan = snapshot
        .overlay_plan
        .as_ref()
        .filter(|p| p.hero.trim_start_matches("npc_dota_hero_") == hero);
    let busy = plan.is_some_and(|p| p.generating);
    let (controls, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.), Sense::hover());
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
        egui::pos2(controls.right() - 5.5, controls.center().y),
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
}

fn item(
    ui: &mut Ui,
    rect: Rect,
    pick: &PurchaseOption,
    icons: &mut Icons,
    knowledge: &ChatText,
    raw: Option<&Value>,
) {
    let art_box = Rect::from_min_size(
        egui::pos2(rect.left(), rect.center().y - 8.),
        egui::vec2(20., 16.),
    );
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
            egui::pos2(rect.right(), rect.center().y),
        ),
        ui.id().with(("pick_name", &pick.item)),
        &title,
        8.,
        Color32::WHITE,
    );
    let cost = format!("{} {}", glyph("coins"), pick.cost);
    let price_end = (left
        + ui.painter()
            .layout_no_wrap(cost.clone(), FontId::proportional(8.), GOLD)
            .size()
            .x
        + 1.5)
        .min(rect.right());
    layout::text(
        ui,
        Rect::from_min_max(
            egui::pos2(left, rect.center().y),
            egui::pos2(price_end, rect.bottom()),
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
        Rect::from_min_max(
            egui::pos2((price_end + 2.).min(rect.right()), rect.center().y),
            rect.max,
        ),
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

/// Every focus is one click away, including in the collapsed external HUD.
pub(super) fn focus_icons(
    ui: &mut Ui,
    rect: Rect,
    current: &str,
    interactive: bool,
) -> Option<BuildPurpose> {
    let purposes = BuildPurpose::SHOP_FOCUSES;
    let slot_width = rect.width() / purposes.len() as f32;
    let font = FontId::proportional((rect.height() * 0.66).min(slot_width));
    let language = lang(ui);
    let mut selected = None;
    for (i, &purpose) in purposes.iter().enumerate() {
        let slot = Rect::from_min_size(
            rect.min + egui::vec2(i as f32 * slot_width, 0.),
            egui::vec2(slot_width, rect.height()),
        );
        let response = ui.interact(
            slot,
            ui.id().with(("focus", purpose.key())),
            if interactive {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let active = current == purpose.key() || response.is_pointer_button_down_on();
        let color = if active {
            MINT
        } else if response.hovered() {
            Color32::WHITE
        } else {
            MUTED
        };
        ui.painter().text(
            slot.center(),
            Align2::CENTER_CENTER,
            glyph(purpose.icon()),
            font.clone(),
            color,
        );
        if active {
            let x = slot.center().x;
            ui.painter().hline(
                (x - 3.)..=(x + 3.),
                slot.bottom() - 0.5,
                egui::Stroke::new(1.0_f32, color),
            );
        }
        if response
            .hud_hover(format!("{}", purpose.label(language)))
            .clicked()
        {
            selected = Some(purpose);
        }
    }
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
                            (action, _) = show(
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
                        egui::Shape::Text(t) if t.galley.job.text == "600" => Some(t.pos),
                        _ => None,
                    })
                    .unwrap();
                (toggle, height, hero, action)
            };
            let open = frame(vec![]);
            assert!(
                (open.0.center().y - open.2.y - 33.).abs() < 3.,
                "The toggle should sit immediately below the hero"
            );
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
                (open.1 - closed.1 - SHOP_HEIGHT).abs() < 1.,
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
