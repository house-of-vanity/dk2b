use super::{display_name, goal_text};
use crate::{
    chat_text::ChatText,
    i18n::{diagnostic, lang, tr},
    icons::Icons,
    model::{ClientCommand, OverlayPlan, UiSnapshot},
    phosphor::glyph,
};
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Ui};

const BUTTON: f32 = 21.0;
const GAP: f32 = 2.0;

fn icon_button(
    ui: &mut Ui,
    rect: Rect,
    id: egui::Id,
    icon: &str,
    enabled: bool,
    selected: bool,
) -> egui::Response {
    let response = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let visuals = ui.style().interact_selectable(&response, selected);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, visuals.bg_fill);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        glyph(icon),
        FontId::proportional(15.0),
        if enabled || selected {
            visuals.text_color()
        } else {
            ui.visuals().weak_text_color()
        },
    );
    response
}

/// Three purchases and up to four playstyles share one fixed-height toolbar.
pub(crate) fn compact_purchases(
    ui: &mut Ui,
    snapshot: &UiSnapshot,
    plan: Option<&OverlayPlan>,
    icons: &mut Icons,
    knowledge: &ChatText,
    interactive: bool,
) -> Option<ClientCommand> {
    let match_id = snapshot.live_match_id?;
    let language = lang(ui);
    let (row, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), BUTTON), Sense::hover());
    let button_rect = |right: f32| {
        Rect::from_min_size(
            egui::pos2(right - BUTTON, row.top()),
            egui::Vec2::splat(BUTTON),
        )
    };
    let refresh = button_rect(row.right());
    let goals = plan.map_or(&[][..], |p| p.intents.as_slice());
    let goal_count = goals.len().min(4);
    let goal_start = refresh.left() - goal_count as f32 * (BUTTON + GAP);
    let item_width = ((goal_start - row.left() - 3.0 * GAP) / 3.0).min(30.0);
    let picks = plan.map_or(&[][..], |p| p.purchases.as_slice());
    let busy = plan.is_some_and(|p| p.generating);
    let error = plan.and_then(|p| p.error.as_deref());
    for (index, item) in picks.iter().take(3).enumerate() {
        let art = Rect::from_min_size(
            row.min + egui::vec2(index as f32 * (item_width + GAP), 0.0),
            egui::vec2(item_width, BUTTON),
        );
        let name = display_name(knowledge, "items", &item.item, &item.item);
        if let Some(texture) = icons.get(ui.ctx(), "items", &item.item) {
            ui.painter_at(art).image(
                texture.id(),
                art,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            let initials: String = name
                .split([' ', '_'])
                .filter_map(|word| word.chars().next())
                .take(2)
                .collect::<String>()
                .to_uppercase();
            ui.painter_at(art)
                .rect_filled(art, 3.0, ui.visuals().faint_bg_color);
            ui.painter_at(art).text(
                art.center(),
                Align2::CENTER_CENTER,
                initials,
                FontId::proportional(11.0),
                ui.visuals().text_color(),
            );
        }
        let response = ui.interact(
            art,
            ui.id().with(("compact_pick", &item.item)),
            Sense::hover(),
        );
        response.on_hover_ui(|ui| {
            ui.set_max_width(190.0);
            ui.strong(format!("{name}  {} {}", glyph("coins"), item.cost));
            if let Some(raw) = snapshot.live.as_ref() {
                let progress = knowledge.purchase_progress(raw, &item.item);
                if let Some(a) = progress.assembly {
                    ui.small(format!("{}% · {} / {}", a.percent(), a.owned, a.total));
                }
                if progress.queued {
                    ui.small(tr(ui, "Quickbuy", "В закупке"));
                }
            }
            ui.small(tr(ui, &item.reason, &item.reason_ru));
        });
    }
    if picks.is_empty() {
        let state = if busy {
            language.pick("Picking items…", "Подбор…")
        } else if !snapshot.overlay_ai_enabled {
            language.pick("AI off", "ИИ выключен")
        } else if error.is_some() {
            language.pick("Retry picks", "Повторить")
        } else {
            language.pick("No picks yet", "Пока без покупок")
        };
        let area = Rect::from_min_max(row.min, egui::pos2(goal_start - GAP, row.bottom()));
        ui.painter_at(area).text(
            area.left_center(),
            Align2::LEFT_CENTER,
            state,
            FontId::proportional(11.0),
            ui.visuals().weak_text_color(),
        );
    }
    let mut command = None;
    for (i, goal) in goals.iter().take(goal_count).enumerate() {
        let rect = button_rect(goal_start + i as f32 * (BUTTON + GAP) + BUTTON);
        let (icon, label, _) = goal_text(goal, i, language, knowledge);
        let selected = plan.is_some_and(|p| p.selected_intent == goal.id);
        if icon_button(
            ui,
            rect,
            ui.id().with(("compact_style", &goal.id)),
            icon,
            interactive && snapshot.protocol_version >= 5,
            selected,
        )
        .on_hover_text(label)
        .clicked()
            && !selected
        {
            command = Some(ClientCommand::SelectBuildIntent {
                match_id,
                intent_id: goal.id.clone(),
            });
        }
    }
    if busy {
        ui.place(refresh, egui::Spinner::new().size(13.0))
            .on_hover_text(tr(ui, "Choosing items…", "Подбор предметов…"));
    } else {
        let enabled = interactive && snapshot.overlay_ai_enabled && snapshot.protocol_version >= 4;
        let help = match error {
            Some(error) => format!(
                "{} · {}",
                tr(ui, "Retry", "Повторить"),
                diagnostic(language, error)
            ),
            None if !snapshot.overlay_ai_enabled => {
                tr(ui, "Enable AI in Settings", "Включите ИИ в настройках").to_owned()
            }
            None => tr(
                ui,
                "Other items for this playstyle",
                "Другие предметы для этого стиля",
            )
            .to_owned(),
        };
        if icon_button(
            ui,
            refresh,
            ui.id().with("compact_reroll"),
            "arrow-clockwise",
            enabled,
            false,
        )
        .on_hover_text(help)
        .clicked()
        {
            command = Some(ClientCommand::RefreshOverlayPlan { match_id });
        }
    }
    command
}
