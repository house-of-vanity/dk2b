use crate::app::{Entry, Icons, Inbox, Lang, MINT, MUTED, Message, PANEL};
use crate::review::{Review, clock_text, entity_name};
use egui::{Color32, RichText, ScrollArea, Ui, vec2};
use serde_json::Value;

fn fallback(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => "—".into(),
    }
}

// The locally painted badge is deliberately independent of hero art, so
// unknown/processing reports and non-Dota games have no incorrect icon fetch.
fn game_badge(painter:&egui::Painter,rect:egui::Rect,game:&str) {
    let (mark,[r,g,b])=crate::report_filter::game_badge(game);
    painter.rect_filled(rect,3.,Color32::from_rgb(r,g,b));
    painter.rect_stroke(rect,3.,egui::Stroke::new(0.7_f32,Color32::from_gray(170)),egui::StrokeKind::Inside);
    painter.text(rect.center(),egui::Align2::CENTER_CENTER,mark,egui::FontId::proportional((rect.height()*0.72).clamp(8.,16.)),Color32::WHITE);
}
fn report_title(entry:&Entry)->String {
    let name=entity_name(&entry.hero);
    if name.is_empty() || name=="Base" {crate::app::game_label(&entry.game_id).to_owned()} else {name}
}

pub fn row(
    ui: &mut Ui,
    entry: &Entry,
    selected: bool,
    icons: &mut Icons,
    inbox: &Inbox,
    lang: Lang,
) -> bool {
    let width = ui.available_width();
    let (bounds, response) = ui.allocate_exact_size(vec2(width, 49.), egui::Sense::click());
    let color = if selected {
        dota_review::theme::CRIMSON
    } else if response.hovered() {
        Color32::from_rgb(61, 43, 36)
    } else {
        PANEL
    };
    ui.painter().rect_filled(bounds, 4., color);
    if selected {
        ui.painter().rect_filled(
            egui::Rect::from_min_size(bounds.min, vec2(3., bounds.height())),
            2.,
            dota_review::theme::GOLD,
        );
    }
    let body = bounds.shrink2(vec2(7., 4.));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(body)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let key = entry.hero.trim_start_matches("npc_dota_hero_");
    let title=report_title(entry);
    if entry.game_id == "dota2" && !key.is_empty() && key!="base" {
        icons.draw(&mut child,inbox,"heroes",key,vec2(40.,26.),&title);
        // Keep the portrait and its game identity in the same small thumbnail.
        let badge=egui::Rect::from_min_size(egui::pos2(body.left()+20.,body.center().y+2.),vec2(20.,13.));
        game_badge(child.painter(),badge,&entry.game_id);
    } else {
        let (r,_)=child.allocate_exact_size(vec2(40.,26.),egui::Sense::hover());
        game_badge(child.painter(),r,&entry.game_id);
    }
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
        let subtitle = if entry.ready() {
            format!(
                "{title} \u{00b7} {}",
                entry.comment.lines().next().unwrap_or("")
            )
        } else {
            format!("{title} \u{00b7} {}", status_label(entry, lang))
        };
        let status_color = if entry.ready() {
            MUTED
        } else if entry.processing() {
            MINT
        } else {
            Color32::LIGHT_RED
        };
        ui.add(egui::Label::new(RichText::new(subtitle).color(status_color)).truncate());
    });
    // Register after children so labels and image hover areas cannot swallow clicks.
    ui.interact(bounds, response.id.with("whole_card"), egui::Sense::click())
        .on_hover_text(format!("{}\n{}",crate::app::game_label(&entry.game_id),entry.comment))
        .clicked()
}

pub(crate) fn status_label(entry: &Entry, lang: Lang) -> &'static str {
    // All keys are static; the report's status cannot inject UI copy.
    match entry.status.as_str() {
        "queued" => lang.text("Queued for processing"),
        "processing" => lang.text("Processing report"),
        "failed" => lang.text("Report processing failed"),
        _ => lang.text("Report processing failed"),
    }
}

/// The upload receipt is durable while the review is not yet materialized.
/// Keep the submitted metadata available instead of showing an empty match.
pub fn pending_report(ui: &mut Ui, entry: &Entry, lang: Lang, icons: &mut Icons, inbox: &Inbox) {
    let title = report_title(entry);
    ui.horizontal_wrapped(|ui| {
        if entry.game_id=="dota2" && !entry.hero.is_empty() && entry.hero!="base" {
            icons.draw(ui,inbox,"heroes",entry.hero.trim_start_matches("npc_dota_hero_"),vec2(48.,32.),&title);
        } else {
            let (r,_)=ui.allocate_exact_size(vec2(48.,32.),egui::Sense::hover());
            game_badge(ui.painter(),r,&entry.game_id);
        }
        ui.heading(&title);
        if let Some(name) = &entry.nickname {
            ui.strong(name);
        }
        ui.weak(crate::app::game_label(&entry.game_id));
        if !entry.match_id.is_empty() {
            ui.weak(format!("#{}", entry.match_id));
        }
    });
    ui.horizontal_wrapped(|ui| {
        if entry.requested_clock.is_some() {
            ui.weak(format!(
                "{} {}",
                lang.text("Report moment"),
                clock_text(entry.requested_clock)
            ));
        }
        let ms = if entry.received_ms > 0 {
            entry.received_ms
        } else {
            entry.created_ms
        };
        if ms > 0 && ms < 8_640_000_000_000_000 {
            let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ms as f64));
            ui.weak(format!(
                "{}: {}",
                lang.text("Received at"),
                date.to_locale_string(lang.code(), &wasm_bindgen::JsValue::UNDEFINED)
                    .as_string()
                    .unwrap_or_default()
            ));
        }
    });
    if !entry.comment.trim().is_empty() {
        egui::ScrollArea::vertical()
            .id_salt("pending_comment")
            .max_height(90.)
            .show(ui, |ui| {
                ui.label(egui::RichText::new(&entry.comment).color(MUTED));
            });
    }
    ui.separator();
    let (area, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
    let size = vec2(area.width().min(330.), area.height().min(154.));
    let bounds = egui::Rect::from_center_size(area.center(), size);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(bounds)
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    dota_review::theme::surface()
        .inner_margin(12.)
        .corner_radius(8.)
        .show(&mut child, |ui| {
            ui.set_width((size.x - 26.).max(40.));
            ui.vertical_centered(|ui| {
                if entry.processing() {
                    ui.add(egui::Spinner::new().size(27.).color(MINT));
                    ui.label(
                        egui::RichText::new(status_label(entry, lang))
                            .strong()
                            .color(MINT),
                    );
                    ui.label(lang.text("Archive received; analysis is running in the background."));
                } else {
                    ui.label(
                        egui::RichText::new(status_label(entry, lang))
                            .strong()
                            .color(Color32::LIGHT_RED),
                    );
                    ui.label(lang.text("Original archive retained."));
                    if let Some(error) = &entry.error {
                        ui.weak(dk2b_locales::diagnostic(lang, error));
                    }
                }
            });
        });
}

pub fn header(ui: &mut Ui, review: &mut Review, lang: Lang, icons: &mut Icons, inbox: &Inbox) {
    let summary = &review.report.summary;
    // One concise title row; the original report comment remains accessible on hover.
    ui.horizontal_wrapped(|ui| {
        let key = summary.hero.trim_start_matches("npc_dota_hero_");
        let title = entity_name(key);
        icons.draw(ui, inbox, "heroes", key, vec2(39., 26.), &title);
        ui.label(RichText::new(title).size(18.).strong());
        if !review.report.nickname.trim().is_empty() {
            ui.strong(&review.report.nickname);
        }
        ui.weak(format!(
            "{} · {} · dk2b {}",
            summary.dota_match_id, summary.result, review.report.agent_version
        ));
        if !review.report.comment.trim().is_empty() {
            ui.add(
                egui::Label::new(
                    RichText::new(review.report.comment.lines().next().unwrap_or("")).color(MUTED),
                )
                .truncate(),
            )
            .on_hover_text(&review.report.comment);
        }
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
            let visible = review.displayed_cursor();
            ui.small(format!(
                "{} #{} · {}",
                lang.text("Packet"),
                visible.packet_id,
                clock_text(review.displayed_clock())
            ));
            if review.frame_cursor != Some(review.cursor) && !review.failed_frame {
                ui.spinner();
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
    let combat = review.combat();
    let catalog = icons.review_catalog(review.report.reference.as_ref());
    let members = std::array::from_fn(|i| {
        combat.party_names[i]
            .as_ref()
            .map(|name| dota_review::combat_strip::DraftMember {
                name: name.clone(),
                avatar: None,
            })
    });
    let final_stats = serde_json::from_value::<[dota_review::scoreboard::FinalPlayerStats; 10]>(
        review.report.timeline["final_stats"].clone(),
    )
    .ok();
    if let Some(clock) = dota_review::combat_strip::show(
        ui,
        egui::Id::new(&review.report.id),
        &combat,
        review.clock(),
        &members,
        final_stats.as_ref(),
        icons,
        &catalog,
    ) {
        review.seek(clock);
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
    if review.offline_stats.is_some() || review.offline_chat.is_some() {
        let tab = dota_review::offline_stats::tabs_with_chat(
            ui,
            &review.report.id,
            review.offline_chat.is_some(),
        );
        if tab == dota_review::offline_stats::Tab::Chat {
            if let Some(chat) = &review.offline_chat {
                if let Some(clock) = dota_review::offline_stats::show_chat(ui, chat, icons) {
                    review.seek(clock);
                    ui.ctx().request_repaint();
                }
            }
            return;
        }
        if tab != dota_review::offline_stats::Tab::Overview {
            if let Some(stats) = &review.offline_stats {
                let seek = if tab == dota_review::offline_stats::Tab::Vision { let bg = review.frame.as_ref().and_then(|(raw,_)|icons.terrain(ui.ctx(),raw)); dota_review::vision_actions::show_with_map(ui, &stats.vision_actions, icons, bg.as_ref()) } else if tab == dota_review::offline_stats::Tab::Teamfights { let bg=review.frame.as_ref().and_then(|(raw,_)|icons.terrain(ui.ctx(),raw)); dota_review::offline_stats::show_teamfights_with_map(ui,stats,icons,bg.as_ref()) } else { dota_review::offline_stats::show(ui, tab, stats, icons) }; if let Some(clock) = seek {
                    review.seek(clock);
                    ui.ctx().request_repaint();
                }
            }
            return;
        }
    }
    let cursor = review.displayed_clock();
    let displayed_packet = review.displayed_cursor().packet_id;
    let mut seek = None;
    let catalog = icons.review_catalog(review.report.reference.as_ref());
    let Some((raw, peers)) = &review.frame else {
        if !review.failed_frame {
            loading_card(ui, None);
        }
        return;
    };
    let background = icons.terrain(ui.ctx(), raw);
    let combat = review.combat();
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
    let index = review.index.as_ref();
    let data = dota_review::dashboard::Overview {
        raw,
        result: &review.report.summary.result,
        mode: &review.report.summary.mode,
        end_clock: review.bounds().map(|(_, last)| last),
        clock: cursor,
        peers: &score_peers,
        combat: Some(&combat),
        analytics: index.map(|i| dota_review::dashboard::Analytics {
            graphs: &i.graphs,
            recommendations: &i.recommendations,
            activity: &i.activity,
            background: background.as_ref(), vision: review.offline_stats.as_ref().map(|s| &s.vision_actions),
        }),
    };
    if ui.available_width() >= 700. {
        let pane = ui.available_rect_before_wrap();
        let footer_height = 30.;
        let area = egui::Rect::from_min_max(
            pane.min,
            egui::pos2(
                pane.right(),
                (pane.bottom() - footer_height).max(pane.top()),
            ),
        );
        if area.is_positive() {
            let fit_id = ui.id().with(("report-overview-fit", &review.report.id));
            dota_review::dashboard::fit(
                ui,
                area,
                fit_id,
                ("report-overview-content", &review.report.id),
                |ui| {
                    seek = dota_review::dashboard::show(ui, &data, false, icons, &catalog);
                },
            );
            ui.advance_cursor_after_rect(area);
        }
        ui.horizontal(|ui| {
            let details = ui.small_button(lang.text("Recorded recommendations"));
            egui::Popup::from_toggle_button_response(&details)
                .width(420.)
                .show(|ui| {
                    ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                        shop(
                            ui,
                            &review.report,
                            displayed_packet,
                            cursor,
                            lang,
                            icons,
                            inbox,
                        )
                    });
                });
            let raw_button = ui.small_button(lang.text("Raw snapshot"));
            egui::Popup::from_toggle_button_response(&raw_button)
                .width(500.)
                .show(|ui| {
                    ScrollArea::vertical().max_height(320.).show(ui, |ui| {
                        let text = review.formatted.get_or_insert_with(|| {
                            serde_json::to_string_pretty(raw).unwrap_or_default()
                        });
                        ui.add(
                            egui::Label::new(RichText::new(text.as_str()).monospace().size(12.))
                                .wrap(),
                        );
                    });
                });
            if !peers.is_empty() {
                let team = ui.small_button(lang.text("Party"));
                egui::Popup::from_toggle_button_response(&team)
                    .width(340.)
                    .show(|ui| {
                        ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                            for p in peers {
                                ui.label(&p.nickname);
                                slots(ui, &p.state, icons, inbox, "abilities", lang);
                            }
                        });
                    });
            }
            if let Some(error) = &review.index_error {
                ui.weak(error);
            }
        });
    } else {
        ScrollArea::vertical()
            .id_salt(("snapshot", &review.report.id))
            .show(ui, |ui| {
                seek = dota_review::dashboard::show(ui, &data, true, icons, &catalog);
                ui.collapsing(lang.text("Recorded recommendations"), |ui| {
                    shop(
                        ui,
                        &review.report,
                        displayed_packet,
                        cursor,
                        lang,
                        icons,
                        inbox,
                    )
                });
                ui.collapsing(lang.text("Raw snapshot"), |ui| {
                    let text = review.formatted.get_or_insert_with(|| {
                        serde_json::to_string_pretty(raw).unwrap_or_default()
                    });
                    ui.add(
                        egui::Label::new(RichText::new(text.as_str()).monospace().size(12.)).wrap(),
                    );
                });
                if let Some(error) = &review.index_error {
                    ui.weak(error);
                }
            });
    }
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

pub fn loading_card(ui: &mut Ui, title: Option<&str>) {
    let (area, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
    let size = vec2(area.width().min(300.), area.height().min(116.));
    let bounds = egui::Rect::from_center_size(area.center(), size);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(bounds)
            .layout(egui::Layout::top_down(egui::Align::Center)),
    );
    dota_review::theme::surface()
        .inner_margin(12.)
        .corner_radius(8.)
        .show(&mut child, |ui| {
            ui.set_width((size.x - 26.).max(40.));
            ui.vertical_centered(|ui| {
                ui.add(
                    egui::Spinner::new()
                        .size(27.)
                        .color(dota_review::theme::GOLD),
                );
                ui.add_space(5.);
                if let Some(title) = title {
                    ui.label(
                        RichText::new(title)
                            .color(dota_review::theme::PAPER)
                            .strong(),
                    );
                }
            });
        });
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
