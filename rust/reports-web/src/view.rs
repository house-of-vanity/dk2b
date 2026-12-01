use crate::app::{Entry, Icons, Inbox, Lang, MINT, MUTED, Message, PANEL};
use crate::review::{Review, clock_text, entity_name};
use egui::{Color32, Frame, RichText, ScrollArea, Ui, vec2};
use serde_json::Value;

fn fallback(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => "—".into(),
    }
}

pub fn row(ui: &mut Ui, entry: &Entry, selected: bool, icons: &mut Icons, inbox: &Inbox) -> bool {
    let width = ui.available_width();
    let (bounds, response) = ui.allocate_exact_size(vec2(width, 49.), egui::Sense::click());
    let color = if selected {
        Color32::from_rgb(32, 65, 62)
    } else if response.hovered() {
        Color32::from_rgb(32, 45, 57)
    } else {
        PANEL
    };
    ui.painter().rect_filled(bounds, 4., color);
    let body = bounds.shrink2(vec2(7., 4.));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let key = entry.hero.trim_start_matches("npc_dota_hero_");
    let title = entity_name(key);
    icons.draw(&mut child, inbox, "heroes", key, vec2(40., 26.), &title);
    let nickname = entry
        .nickname
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&title);
    child.vertical(|ui| {
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "{}   {}",
                    nickname,
                    clock_text(entry.requested_clock)
                ))
                .strong(),
            )
            .truncate(),
        );
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "{title} · {}",
                    entry.comment.lines().next().unwrap_or("")
                ))
                .color(MUTED),
            )
            .truncate(),
        );
    });
    // Register after children so labels and image hover areas cannot swallow clicks.
    ui.interact(bounds, response.id.with("whole_card"), egui::Sense::click())
        .on_hover_text(&entry.comment)
        .clicked()
}

pub fn header(ui: &mut Ui, review: &mut Review, lang: Lang, icons: &mut Icons, inbox: &Inbox) {
    let summary = &review.report.summary;
    ui.horizontal_wrapped(|ui| {
        let key = summary.hero.trim_start_matches("npc_dota_hero_");
        let title = entity_name(key);
        icons.draw(ui, inbox, "heroes", key, vec2(53., 33.), &title);
        ui.vertical(|ui| {
            if !review.report.nickname.trim().is_empty() {
                ui.strong(&review.report.nickname);
            }
            ui.label(RichText::new(title).size(21.).strong());
            ui.weak(format!(
                "{}   ·   {}   ·   dk2b {}",
                summary.dota_match_id, summary.result, review.report.agent_version
            ));
        });
    });
    ui.add_space(4.);
    Frame::new()
        .fill(PANEL)
        .corner_radius(4.)
        .inner_margin(8.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ScrollArea::vertical()
                .id_salt(("comment", &review.report.id))
                .max_height(64.)
                .show(ui, |ui| {
                    text(ui, &review.report.comment, icons, inbox, lang);
                });
        });
    let clock_label = ui
        .horizontal_wrapped(|ui| {
            let clock_label = ui.label(
                RichText::new(clock_text(review.clock()))
                    .monospace()
                    .size(19.)
                    .color(MINT),
            );
            if ui
                .small_button("◀")
                .on_hover_text(lang.text("Previous packet"))
                .clicked()
            {
                review.step(-1);
            }
            if ui
                .small_button("▶")
                .on_hover_text(lang.text("Next packet"))
                .clicked()
            {
                review.step(1);
            }
            if ui
                .small_button(format!(
                    "{}   {}",
                    lang.text("Report moment"),
                    clock_text(
                        review
                            .report
                            .cursor
                            .requested_clock
                            .or_else(|| review.report.selected().and_then(|p| p.clock))
                    )
                ))
                .clicked()
            {
                review.set_cursor(review.report.cursor);
            }
            clock_label.id
        })
        .inner;
    if let Some((low, high)) = review.bounds() {
        let (seek, _) = crate::timeline::rail(
            ui,
            [low, high],
            review.clock().unwrap_or(low),
            &review.timeline,
            &review.heroes,
            clock_label,
        );
        if let Some(clock) = seek {
            review.seek(clock);
            ui.ctx().request_repaint();
        }
    }
    ui.small(
        RichText::new(format!(
            "{} #{}   ·   {} {}",
            lang.text("Packet"),
            review.packet().id,
            lang.text("captured at"),
            clock_text(review.packet().clock)
        ))
        .color(MUTED),
    );
}

fn metrics(ui: &mut Ui, raw: &Value, lang: Lang) {
    let hero = &raw["hero"];
    let player = &raw["player"];
    let metrics = [
        (lang.text("Level"), fallback(&hero["level"])),
        (
            "HP",
            format!(
                "{} / {}",
                fallback(&hero["health"]),
                fallback(&hero["max_health"])
            ),
        ),
        (
            "MP",
            format!(
                "{} / {}",
                fallback(&hero["mana"]),
                fallback(&hero["max_mana"])
            ),
        ),
        (
            "K / D / A",
            format!(
                "{} / {} / {}",
                fallback(&player["kills"]),
                fallback(&player["deaths"]),
                fallback(&player["assists"])
            ),
        ),
        (lang.text("Gold"), fallback(&player["gold"])),
        ("GPM", fallback(&player["gpm"])),
        ("XPM", fallback(&player["xpm"])),
    ];
    let width = ui.available_width().min(ui.clip_rect().width());
    let gap = ui.spacing().item_spacing.x;
    let columns = (((width + gap) / (96. + gap)) as usize).clamp(1, metrics.len());
    let cell_width = ((width - gap * (columns - 1) as f32) / columns as f32).clamp(1., 135.);
    for row in metrics.chunks(columns) {
        ui.horizontal(|ui| {
            for (label, value) in row {
                let (r, _) = ui.allocate_exact_size(vec2(cell_width, 43.), egui::Sense::hover());
                let painter = ui.painter_at(r);
                painter.rect_filled(r, 4., PANEL);
                painter.text(
                    r.left_top() + vec2(7., 5.),
                    egui::Align2::LEFT_TOP,
                    label,
                    egui::FontId::proportional(11.),
                    MUTED,
                );
                painter.text(
                    r.left_bottom() + vec2(7., -4.),
                    egui::Align2::LEFT_BOTTOM,
                    value,
                    egui::FontId::proportional(15.),
                    Color32::WHITE,
                );
            }
        });
    }
}

fn slots(ui: &mut Ui, raw: &Value, icons: &mut Icons, inbox: &Inbox, kind: &str, lang: Lang) {
    let is_spell = kind == "abilities";
    let prefix = if is_spell { "ability" } else { "slot" };
    let mut slots: Vec<_> = raw[kind]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| {
            let slot = k.strip_prefix(prefix)?.parse::<u32>().ok()?;
            let name = v["name"].as_str()?;
            (name != "empty" && !name.starts_with("special_bonus") && v["hidden"] != true)
                .then_some((slot, name, v))
        })
        .collect();
    slots.sort_unstable_by_key(|x| x.0);
    if slots.is_empty() {
        return;
    }
    ui.small(
        RichText::new(if is_spell {
            lang.text("Abilities")
        } else {
            lang.text("Inventory")
        })
        .color(MUTED),
    );
    ui.horizontal_wrapped(|ui| {
        for (_, name, slot) in slots {
            let key = name.trim_start_matches("item_");
            let title = entity_name(key);
            let help = if is_spell {
                format!(
                    "{}  ·  {} {}  ·  CD {}",
                    title,
                    lang.text("Level"),
                    fallback(&slot["level"]),
                    fallback(&slot["cooldown"])
                )
            } else {
                title
            };
            icons.draw(
                ui,
                inbox,
                kind,
                key,
                if is_spell {
                    vec2(34., 34.)
                } else {
                    vec2(43., 32.)
                },
                &help,
            );
        }
    });
}

fn shop(ui: &mut Ui, review: &Review, lang: Lang, icons: &mut Icons, inbox: &Inbox) {
    ui.label(RichText::new(lang.text("Recorded recommendations")).strong());
    let Some(plan) = review
        .report
        .plan_at(review.cursor.packet_id, review.clock())
    else {
        ui.weak(lang.text("No recommendation recorded at this moment"));
        return;
    };
    let active = plan["selected_intent"].as_str().unwrap_or("");
    let intent = plan["intents"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["id"].as_str() == Some(active));
    let localized = if lang == Lang::Russian {
        "label_ru"
    } else {
        "label"
    };
    if let Some(label) = intent.and_then(|i| {
        i[localized]
            .as_str()
            .filter(|s| !s.is_empty())
            .or(i["label"].as_str())
    }) {
        ui.colored_label(MINT, label);
    }
    for p in plan["purchases"]
        .as_array()
        .or_else(|| intent.and_then(|i| i["purchases"].as_array()))
        .into_iter()
        .flatten()
    {
        let name = p["item"].as_str().unwrap_or("").trim_start_matches("item_");
        let title = entity_name(name);
        ui.horizontal(|ui| {
            icons.draw(ui, inbox, "items", name, vec2(37., 28.), &title);
            ui.vertical(|ui| {
                ui.strong(title);
                let key = if lang == Lang::Russian {
                    "reason_ru"
                } else {
                    "reason"
                };
                if let Some(reason) = p["reasons"][lang.code()]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or(p[key].as_str())
                    .filter(|s| !s.is_empty())
                    .or(p["reason"].as_str())
                {
                    text(ui, reason, icons, inbox, lang);
                }
            });
        });
    }
    if let Some(e) = plan["error"].as_str() {
        ui.weak(dk2b_locales::diagnostic(lang, e));
    }
}

pub fn snapshot(ui: &mut Ui, review: &mut Review, lang: Lang, icons: &mut Icons, inbox: &Inbox) {
    ScrollArea::vertical()
        .id_salt(("snapshot", &review.report.id))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            shop(ui, review, lang, icons, inbox);
            ui.separator();
            let Some((raw, peers)) = &review.frame else {
                if !review.failed_frame {
                    skeleton(ui, lang.text("Loading snapshot…"), 3);
                }
                return;
            };
            metrics(ui, raw, lang);
            slots(ui, raw, icons, inbox, "abilities", lang);
            slots(ui, raw, icons, inbox, "items", lang);
            if !peers.is_empty() {
                ui.separator();
                ui.strong(lang.text("Party"));
                for p in peers {
                    ui.horizontal_wrapped(|ui| {
                        let key = p.state["hero"]["name"]
                            .as_str()
                            .unwrap_or("")
                            .trim_start_matches("npc_dota_hero_");
                        let hero = entity_name(key);
                        icons.draw(ui, inbox, "heroes", key, vec2(40., 25.), &hero);
                        ui.label(&p.nickname);
                        ui.weak(hero);
                        ui.small(clock_text(Some(p.observed_clock)));
                        if p.stale {
                            ui.weak(lang.text("Last seen"));
                        }
                    });
                    slots(ui, &p.state, icons, inbox, "abilities", lang);
                }
            }
            ui.separator();
            ui.collapsing(lang.text("Raw snapshot"), |ui| {
                let text = review
                    .formatted
                    .get_or_insert_with(|| serde_json::to_string_pretty(raw).unwrap_or_default());
                ui.add(egui::Label::new(RichText::new(text.as_str()).monospace().size(12.)).wrap());
            });
        });
}

pub fn player_chat(ui: &mut Ui, review: &Review, lang: Lang, icons: &mut Icons, inbox: &Inbox) {
    let turns = review.report.chat.as_deref().unwrap_or_default();
    if turns.is_empty() {
        ui.weak(lang.text("No messages in this match"));
    }
    ScrollArea::vertical()
        .id_salt(("player_chat", &review.report.id))
        .show(ui, |ui| {
            for t in turns {
                ui.weak(clock_text(t.clock));
                text(ui, &t.question, icons, inbox, lang);
                text(ui, &t.answer, icons, inbox, lang);
                ui.separator();
            }
        });
}

pub fn analyst_chat(
    ui: &mut Ui,
    chat: &[Message],
    draft: &mut String,
    sending: bool,
    loading: bool,
    lang: Lang,
    icons: &mut Icons,
    inbox: &Inbox,
) -> bool {
    let mut send = false;
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 80.).max(40.);
            let text = ui.add(
                egui::TextEdit::singleline(draft)
                    .desired_width(w)
                    .hint_text(lang.text("Ask about this moment…")),
            );
            let enabled = !sending && !draft.trim().is_empty();
            send = ui
                .add_enabled(enabled, egui::Button::new(lang.text("Send")))
                .clicked()
                || (enabled && text.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
        });
        ui.separator();
        ScrollArea::vertical()
            .id_salt("analyst_chat")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    if (loading || sending) && chat.is_empty() {
                        ui.spinner();
                    }
                    for m in chat {
                        ui.weak(clock_text(m.requested_clock));
                        text(ui, &m.question, icons, inbox, lang);
                        if !m.answer.is_empty() {
                            text(ui, &m.answer, icons, inbox, lang);
                        }
                        if let Some(e) = &m.error {
                            ui.colored_label(Color32::LIGHT_RED, dk2b_locales::diagnostic(lang, e));
                        }
                        if m.answer.is_empty() && m.error.is_none() && m.pending() {
                            ui.spinner();
                        }
                        ui.separator();
                    }
                });
            });
    });
    send
}

fn text(ui: &mut Ui, value: &str, icons: &mut Icons, inbox: &Inbox, lang: Lang) {
    let catalog = icons.catalog.clone();
    crate::rich_text::show(ui, value, &catalog, icons, inbox, lang);
}

pub fn skeleton(ui: &mut Ui, label: &str, rows: usize) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.weak(label);
    });
    let pulse = ui.input(|i| (i.time * 2.).sin() as f32 * 5. + 38.);
    let width = ui.available_width();
    for index in 0..rows {
        let (rect, _) = ui.allocate_exact_size(
            vec2(width, if index == 0 { 64. } else { 42. }),
            egui::Sense::hover(),
        );
        ui.painter()
            .rect_filled(rect, 5., Color32::from_gray(pulse as u8));
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(100));
}
