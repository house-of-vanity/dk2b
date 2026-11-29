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
    child.vertical(|ui| {
        ui.add(
            egui::Label::new(
                RichText::new(format!("{}   {}", title, clock_text(entry.requested_clock)))
                    .strong(),
            )
            .truncate(),
        );
        let from = entry
            .nickname
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|n| format!("{n} · "))
            .unwrap_or_default();
        ui.add(
            egui::Label::new(
                RichText::new(format!(
                    "{from}{}",
                    entry.comment.lines().next().unwrap_or("")
                ))
                .color(MUTED),
            )
            .truncate(),
        );
    });
    response.on_hover_text(&entry.comment).clicked()
}

pub fn header(ui: &mut Ui, review: &mut Review, lang: Lang, icons: &mut Icons, inbox: &Inbox) {
    let summary = &review.report.summary;
    ui.horizontal_wrapped(|ui| {
        let key = summary.hero.trim_start_matches("npc_dota_hero_");
        let title = entity_name(key);
        icons.draw(ui, inbox, "heroes", key, vec2(53., 33.), &title);
        ui.vertical(|ui| {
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
                    ui.label(&review.report.comment);
                });
        });
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(clock_text(review.clock()))
                .monospace()
                .size(19.)
                .color(MINT),
        );
        if ui
            .small_button("◀")
            .on_hover_text(lang.t("Previous packet", "Предыдущий снимок"))
            .clicked()
        {
            review.step(-1);
        }
        if ui
            .small_button("▶")
            .on_hover_text(lang.t("Next packet", "Следующий снимок"))
            .clicked()
        {
            review.step(1);
        }
        if ui
            .small_button(format!(
                "{}   {}",
                lang.t("Report moment", "Момент отчёта"),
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
    });
    if let Some((low, high)) = review.bounds() {
        let slider = review.slider(ui, low, high);
        if high > low {
            let r = slider.rect;
            let x =
                |t: f64| egui::lerp(r.x_range(), ((t - low) / (high - low)).clamp(0., 1.) as f32);
            for span in review.report.timeline["tavern"]
                .as_array()
                .into_iter()
                .flatten()
            {
                if let (Some(start), Some(end)) = (span["start"].as_f64(), span["end"].as_f64()) {
                    ui.painter().line_segment(
                        [
                            egui::pos2(x(start), r.bottom()),
                            egui::pos2(x(end), r.bottom()),
                        ],
                        egui::Stroke::new(2.0_f32, Color32::from_rgb(178, 91, 96)),
                    );
                }
            }
            for e in review.report.timeline["events"]
                .as_array()
                .into_iter()
                .flatten()
            {
                if let Some(c) = e["clock"].as_f64() {
                    ui.painter().circle_filled(
                        egui::pos2(x(c), r.bottom()),
                        2.,
                        if e["kind"] == "kill" {
                            MINT
                        } else {
                            Color32::LIGHT_RED
                        },
                    );
                }
            }
        }
    }
    ui.small(
        RichText::new(format!(
            "{} #{}   ·   {} {}",
            lang.t("Packet", "Снимок"),
            review.packet().id,
            lang.t("captured at", "записан в"),
            clock_text(review.packet().clock)
        ))
        .color(MUTED),
    );
}

fn metrics(ui: &mut Ui, raw: &Value, lang: Lang) {
    let hero = &raw["hero"];
    let player = &raw["player"];
    let metrics = [
        (lang.t("Level", "Уровень"), fallback(&hero["level"])),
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
        (lang.t("Gold", "Золото"), fallback(&player["gold"])),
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
            lang.t("Abilities", "Способности")
        } else {
            lang.t("Inventory", "Инвентарь")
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
                    lang.t("Level", "Уровень"),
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
    ui.label(RichText::new(lang.t("Recorded recommendations", "Записанные рекомендации")).strong());
    let Some(plan) = review
        .report
        .plan_at(review.cursor.packet_id, review.clock())
    else {
        ui.weak(lang.t(
            "No recommendation recorded at this moment",
            "В этот момент рекомендаций не записано",
        ));
        return;
    };
    let active = plan["selected_intent"].as_str().unwrap_or("");
    let intent = plan["intents"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["id"].as_str() == Some(active));
    let localized = if lang == Lang::Ru {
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
                let key = if lang == Lang::Ru {
                    "reason_ru"
                } else {
                    "reason"
                };
                if let Some(reason) = p[key]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or(p["reason"].as_str())
                {
                    ui.label(reason);
                }
            });
        });
    }
    if let Some(e) = plan["error"].as_str() {
        ui.weak(e);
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
                    ui.spinner();
                }
                return;
            };
            metrics(ui, raw, lang);
            slots(ui, raw, icons, inbox, "abilities", lang);
            slots(ui, raw, icons, inbox, "items", lang);
            if !peers.is_empty() {
                ui.separator();
                ui.strong(lang.t("Party", "Группа"));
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
                            ui.weak(lang.t("Last seen", "Устаревшие данные"));
                        }
                    });
                    slots(ui, &p.state, icons, inbox, "abilities", lang);
                }
            }
            ui.separator();
            ui.collapsing(
                lang.t("Raw snapshot", "Исходный снимок"),
                |ui| {
                    let text = review.formatted.get_or_insert_with(|| {
                        serde_json::to_string_pretty(raw).unwrap_or_default()
                    });
                    ui.add(
                        egui::Label::new(RichText::new(text.as_str()).monospace().size(12.)).wrap(),
                    );
                },
            );
        });
}

pub fn player_chat(ui: &mut Ui, review: &Review, lang: Lang) {
    let turns = review.report.chat.as_deref().unwrap_or_default();
    if turns.is_empty() {
        ui.weak(lang.t("No messages in this match", "В этом матче переписка пуста"));
    }
    ScrollArea::vertical()
        .id_salt(("player_chat", &review.report.id))
        .show(ui, |ui| {
            for t in turns {
                ui.weak(clock_text(t.clock));
                ui.colored_label(MINT, &t.question);
                ui.label(&t.answer);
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
) -> bool {
    let mut send = false;
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 80.).max(40.);
            let text = ui.add(
                egui::TextEdit::singleline(draft)
                    .desired_width(w)
                    .hint_text(lang.t("Ask about this moment…", "Спросить об этом моменте…")),
            );
            let enabled = !sending && !draft.trim().is_empty();
            send = ui
                .add_enabled(enabled, egui::Button::new(lang.t("Send", "Отправить")))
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
                        ui.colored_label(MINT, &m.question);
                        if !m.answer.is_empty() {
                            ui.label(&m.answer);
                        }
                        if let Some(e) = &m.error {
                            ui.colored_label(Color32::LIGHT_RED, e);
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
