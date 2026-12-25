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
    let title = if crate::plugins::supports(&entry.game_id){entity_name(key)}else{entry.game_id.clone()};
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
        let catalog = icons.review_catalog(review.report.reference.as_ref());
        let local = review.report.summary.hero.clone();
        let analytics =
            review
                .index
                .as_ref()
                .map(|index| dota_review::timeline_analytics::Analytics {
                    items: &index.activity.items,
                    deaths: &index.deaths.deaths,
                    icons,
                    chat: &catalog,
                    local_hero: Some(&local),
                });
        let (seek, _) = dota_review::timeline::rail(
            ui,
            [low, high],
            review.clock().unwrap_or(low),
            &review.timeline,
            &review.heroes,
            clock_label,
            analytics,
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

fn shop(
    ui: &mut Ui,
    report: &dk2b_report_types::Report,
    packet_id: i64,
    clock: Option<f64>,
    lang: Lang,
    icons: &mut Icons,
    inbox: &Inbox,
) {
    ui.label(RichText::new(lang.text("Recorded recommendations")).strong());
    let Some(plan) = report.plan_at(packet_id, clock) else {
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
    let cursor = review.clock();
    let mut seek = None;
    let catalog = icons.review_catalog(review.report.reference.as_ref());
    let Some((raw, peers)) = &review.frame else {
        if !review.failed_frame {
            skeleton(ui, lang.text("Loading snapshot…"), 3);
        }
        return;
    };
    let background = icons.terrain(ui.ctx(), raw);
    let combat = dota_review::scoreboard::Combat {
        heroes: review.heroes.clone(),
        party_names: Default::default(),
        kills: serde_json::from_value(review.report.timeline["kills"].clone()).unwrap_or_else(
            |_| {
                let local =
                    dota_review::player_slot(&raw["player"], raw["player"]["team_name"].as_str())
                        .map(|n| n as u8);
                review
                    .timeline
                    .events
                    .iter()
                    .filter_map(|e| {
                        let actor = local?;
                        let other = e
                            .other_slot
                            .and_then(|n| u8::try_from(n).ok())
                            .filter(|n| *n < 10);
                        Some(dota_review::scoreboard::HeroKill {
                            clock: e.clock,
                            killer: if e.kind == dk2b_report_types::LocalCombatKind::Kill {
                                Some(actor)
                            } else {
                                other
                            },
                            victim: if e.kind == dk2b_report_types::LocalCombatKind::Death {
                                Some(actor)
                            } else {
                                other
                            },
                        })
                    })
                    .collect()
            },
        ),
    };
    let score_peers: Vec<_> = peers
        .iter()
        .filter_map(|p| {
            Some(dota_review::scoreboard::Peer {
                state: &p.state,
                team: p.state["player"]["team_name"].as_str()?,
                nickname: &p.nickname,
                clock: p.observed_clock,
                stale: p.stale,
            })
        })
        .collect();
    let stats = |ui: &mut Ui, icons: &mut Icons| {
        dota_review::theme::surface().show(ui, |ui| {
            ui.set_width(ui.available_width());
            dota_review::hud::review_packet(ui, raw, icons, &catalog, true);
        });
        dota_review::scoreboard::scoreboard(
            icons,
            &catalog,
            ui,
            raw,
            &score_peers,
            Some(&combat),
            cursor,
        );
    };
    let index = review.index.as_ref();
    egui::ScrollArea::vertical()
        .id_salt(("snapshot", &review.report.id))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if ui.available_width() >= 780. && index.is_some() {
                ui.set_max_height(ui.ctx().content_rect().height().max(540.));
                dota_review::theme::overview_columns(ui, false, |ui, column| {
                    use dota_review::theme::OverviewColumn::*;
                    let index = index.unwrap();
                    match column {
                        Stats => {
                            stats(ui, icons);
                            seek =
                                dota_review::graphs::show(ui, &index.graphs, cursor, true).or(seek);
                        }
                        Recommendations => {
                            seek = dota_review::recommendation_log::show(
                                ui,
                                &index.recommendations,
                                cursor,
                                icons,
                                &catalog,
                            )
                            .or(seek)
                        }
                        Map | MapWithLog => {
                            if column == MapWithLog {
                                seek = dota_review::recommendation_log::compact(
                                    ui,
                                    &index.recommendations,
                                    cursor,
                                    icons,
                                    &catalog,
                                )
                                .or(seek);
                            }
                            seek = dota_review::review_activity::show(
                                ui,
                                &index.activity,
                                cursor,
                                true,
                                background.as_ref(),
                                icons,
                                &catalog,
                            )
                            .or(seek);
                        }
                    }
                });
            } else {
                stats(ui, icons);
                if let Some(index) = index {
                    seek = dota_review::graphs::show(ui, &index.graphs, cursor, true).or(seek);
                    seek = dota_review::recommendation_log::compact(
                        ui,
                        &index.recommendations,
                        cursor,
                        icons,
                        &catalog,
                    )
                    .or(seek);
                    seek = dota_review::review_activity::show(
                        ui,
                        &index.activity,
                        cursor,
                        true,
                        background.as_ref(),
                        icons,
                        &catalog,
                    )
                    .or(seek);
                } else if let Some(error) = &review.index_error {
                    ui.weak(error);
                } else {
                    ui.spinner();
                    ui.weak(lang.text("Loading snapshot…"));
                }
            }
            ui.separator();
            shop(
                ui,
                &review.report,
                review.cursor.packet_id,
                cursor,
                lang,
                icons,
                inbox,
            );
            if !peers.is_empty() {
                ui.separator();
                ui.strong(lang.text("Party"));
                for p in peers {
                    ui.label(&p.nickname);
                    slots(ui, &p.state, icons, inbox, "abilities", lang);
                }
            }
            ui.collapsing(lang.text("Raw snapshot"), |ui| {
                let text = review
                    .formatted
                    .get_or_insert_with(|| serde_json::to_string_pretty(raw).unwrap_or_default());
                ui.add(egui::Label::new(RichText::new(text.as_str()).monospace().size(12.)).wrap());
            });
        });
    if let Some(clock) = seek {
        review.seek(clock);
        ui.ctx().request_repaint();
    }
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
