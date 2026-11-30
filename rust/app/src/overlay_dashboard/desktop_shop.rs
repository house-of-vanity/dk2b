use super::*;

const GAP: f32 = 4.;
const TOOLBAR: f32 = 25.;

pub(crate) struct Grid {
    columns: usize,
    card_height: f32,
    title_height: f32,
    detail_offset: f32,
}

impl Grid {
    pub(crate) fn new(ui: &Ui) -> Self {
        let wide = ui.available_width() >= 940.;
        let (title_height, small_height) = ui.fonts_mut(|fonts| {
            (
                fonts.row_height(&FontId::proportional(13.)).ceil(),
                fonts.row_height(&FontId::proportional(11.)).ceil(),
            )
        });
        let detail_offset = (title_height + 1. + small_height).max(26.) + 2.;
        let lines = if wide { 2. } else { 1. };
        Self {
            columns: if wide { 4 } else { 2 },
            card_height: (10. + detail_offset + lines * small_height).max(if wide {
                82.
            } else {
                54.
            }),
            title_height,
            detail_offset,
        }
    }

    pub(crate) fn height(&self) -> f32 {
        (4 / self.columns) as f32 * (self.card_height + GAP) + TOOLBAR
    }
}

/// The four slots and action row keep the same bounds while a plan is generated.
pub(crate) fn show(
    ui: &mut Ui,
    grid: &Grid,
    snapshot: &UiSnapshot,
    raw: &Value,
    icons: &mut Icons,
    knowledge: &ChatText,
    interactive: bool,
) -> Option<ClientCommand> {
    let width = ui.available_width();
    let columns = grid.columns;
    let card_height = grid.card_height;
    let (area, _) = ui.allocate_exact_size(egui::vec2(width, grid.height()), Sense::hover());
    let hero = raw["hero"]["name"]
        .as_str()
        .unwrap_or("")
        .trim_start_matches("npc_dota_hero_");
    let plan = snapshot
        .overlay_plan
        .as_ref()
        .filter(|p| p.hero.trim_start_matches("npc_dota_hero_") == hero);
    let picks = plan.map_or(&[][..], |p| p.purchases.as_slice());
    let cell_width = (width - (columns - 1) as f32 * GAP) / columns as f32;
    let busy = plan.is_some_and(|p| p.generating);
    let ready = snapshot.protocol_version >= 4 && !hero.is_empty();
    if picks.is_empty() {
        let message = if !ready {
            "Waiting for match context…"
        } else if !snapshot.overlay_ai_enabled {
            "Enable AI in Settings for item suggestions."
        } else if busy {
            "Choosing items…"
        } else {
            "Waiting for match context…"
        };
        let status = plan
            .and_then(|p| p.error.as_deref())
            .map(|e| diagnostic(lang(ui), e))
            .unwrap_or_else(|| tr(ui, message).to_owned());
        ui.put(
            egui::Rect::from_min_size(area.min, egui::vec2(width, 24.)),
            egui::Label::new(RichText::new(&status).color(MUTED)).truncate(),
        )
        .on_hover_text(status);
    }
    for (index, pick) in picks.iter().take(4).enumerate() {
        let origin = area.min
            + egui::vec2(
                (index % columns) as f32 * (cell_width + GAP),
                (index / columns) as f32 * (card_height + GAP),
            );
        let rect = Rect::from_min_size(origin, egui::vec2(cell_width, card_height));
        ui.push_id(("purchase_slot", index), |ui| {
            card(ui, grid, rect, index == 0, pick, raw, icons, knowledge)
        });
    }
    let bar = Rect::from_min_max(egui::pos2(area.left(), area.bottom() - TOOLBAR), area.max);
    let mut command = widget::refresh_icon(ui, bar, snapshot, interactive && ready, busy);
    if let Some(plan) = plan {
        let count = plan.intents.len().min(4);
        let cell = ((bar.width() - 30.) / count.max(1) as f32).min(180.);
        for (i, intent) in plan.intents.iter().take(count).enumerate() {
            let (icon, label, hint) = goal_text(intent, i, lang(ui), knowledge);
            let slot = Rect::from_min_size(
                bar.min + egui::vec2(i as f32 * cell, 0.),
                egui::vec2(cell - GAP, 22.),
            );
            let selected = plan.selected_intent == intent.id;
            let button = egui::Button::new(format!("{} {label}", glyph(icon)))
                .selected(selected)
                .truncate()
                .sense(if interactive && !busy && snapshot.protocol_version >= 5 {
                    Sense::click()
                } else {
                    Sense::hover()
                });
            if ui
                .put(slot, button)
                .on_hover_text(format!("{label}\n{hint}"))
                .clicked()
                && !selected
            {
                command = snapshot
                    .live_match_id
                    .map(|match_id| ClientCommand::SelectBuildIntent {
                        match_id,
                        intent_id: intent.id.clone(),
                    });
            }
        }
    }
    command
}

fn card(
    ui: &mut Ui,
    grid: &Grid,
    rect: Rect,
    primary: bool,
    pick: &PurchaseOption,
    raw: &Value,
    icons: &mut Icons,
    knowledge: &ChatText,
) {
    let p = ui.painter_at(rect);
    p.rect_filled(
        rect,
        4,
        if primary {
            Color32::from_rgb(35, 46, 47)
        } else {
            Color32::from_rgb(32, 36, 44)
        },
    );
    let inner = rect.shrink(5.);
    let art = Rect::from_min_size(inner.min, egui::vec2(34., 26.));
    image(
        ui,
        art,
        icons
            .get(ui.ctx(), "items", &pick.item)
            .map(|t| (t, Color32::WHITE)),
        "coins",
    );
    let name = display_name(knowledge, "items", &pick.item, &pick.item);
    let name_box = Rect::from_min_max(
        egui::pos2(art.right() + 5., inner.top()),
        egui::pos2(inner.right(), inner.top() + grid.title_height),
    );
    fit_label(ui, name_box, &name, Color32::WHITE);
    let hover = ui.interact(art.union(name_box), ui.id().with("item"), Sense::hover());
    knowledge.attach_tooltip(&hover, hover.rect, "items", &pick.item, None);

    let progress = knowledge.purchase_progress(raw, &pick.item);
    let (cost, owned) = progress
        .assembly
        .as_ref()
        .map_or((pick.cost, 0), |a| (a.total, a.owned));
    let deficit = raw["player"]["gold"]
        .as_u64()
        .map(|gold| cost.saturating_sub(owned).saturating_sub(gold));
    let stats = egui::pos2(name_box.left(), name_box.bottom() + 1.);
    let price = p.text(
        stats,
        Align2::LEFT_TOP,
        format!("{} {cost}", glyph("coins")),
        FontId::proportional(11.),
        GOLD,
    );
    ui.interact(price, ui.id().with("cost"), Sense::hover())
        .on_hover_ui(|ui| {
            ui.label(format!("{} {cost}", glyph("coins")));
            if progress.queued {
                ui.small(tr(ui, "Listed in quickbuy"));
            }
            if let Some(assembly) = &progress.assembly
                && !assembly.parts.is_empty()
            {
                ui.strong(tr(ui, "Owned components"));
                for (part, cost) in &assembly.parts {
                    ui.label(format!("{part}   {cost}"));
                }
            }
        });
    if let Some(missing) = deficit {
        let (label, color) = if missing == 0 {
            (glyph("check").to_owned(), MINT)
        } else {
            (format!("−{missing}"), MUTED)
        };
        let value = p.text(
            price.right_top() + egui::vec2(10., 0.),
            Align2::LEFT_TOP,
            label,
            FontId::proportional(11.),
            color,
        );
        ui.interact(value, ui.id().with("missing"), Sense::hover())
            .on_hover_text(tr(ui, "Gold needed"));
    }
    let reason = pick.reason_for(lang(ui)).trim();
    let detail = Rect::from_min_max(
        egui::pos2(inner.left(), inner.top() + grid.detail_offset),
        inner.max,
    );
    let mut job = egui::text::LayoutJob::simple(
        reason.to_owned(),
        FontId::proportional(11.),
        MUTED,
        detail.width(),
    );
    job.wrap.max_rows = if grid.columns == 4 { 2 } else { 1 };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    p.with_clip_rect(detail).galley(detail.min, galley, MUTED);
    ui.interact(detail, ui.id().with("reason"), Sense::hover())
        .on_hover_text(reason);
}
