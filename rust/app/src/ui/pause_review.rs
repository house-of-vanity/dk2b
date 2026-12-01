//! A pause owns one background result. Dropping its receiver discards late replies.
use super::*;
use egui::{Align2, FontId, Sense};
use rusqlite::{Connection, OpenFlags};
use std::sync::{Arc, mpsc};

#[derive(Default)]
pub(super) struct PauseReview {
    match_id: Option<i64>,
    paused: bool,
    appeared: Option<Instant>,
    dismissed: bool,
    resumed: Option<Instant>,
    pending: Option<mpsc::Receiver<Report>>,
    report: Option<Report>,
}

struct Report {
    hero: String,
    clock: f64,
    deaths: Option<Vec<(f64, f64)>>,
    died: bool,
    baseline: [Option<f64>; 2],
    rates: [Option<f64>; 2],
    buy: Option<Purchase>,
}

impl PauseReview {
    /// Editor fixture only: never opens a database or starts a worker.
    pub(super) fn sample() -> Self {
        Self {
            report: Some(Report {
                hero: "enigma".into(),
                clock: 1000.,
                deaths: Some(vec![(350., 370.), (710., 730.)]),
                died: false,
                baseline: [Some(190.), Some(320.)],
                rates: [Some(228.), Some(377.)],
                buy: Some(Purchase {
                    id: "magic_wand".into(),
                    name: "Magic Wand".into(),
                    cost: 460,
                    missing: Some(120),
                }),
            }),
            appeared: Some(Instant::now() - Duration::from_secs(1)),
            ..Default::default()
        }
    }
    pub(super) fn observe(
        &mut self,
        snapshot: &Arc<UiSnapshot>,
        ctx: &egui::Context,
        knowledge: &crate::chat_text::ChatText,
    ) {
        if self.match_id != snapshot.live_match_id {
            *self = Self {
                match_id: snapshot.live_match_id,
                ..Self::default()
            };
        }
        let Some(id) = self.match_id else { return };
        let Some(paused) = snapshot
            .live
            .as_ref()
            .and_then(|v| v["map"]["paused"].as_bool())
        else {
            return;
        };
        if paused == self.paused {
            return;
        }
        self.paused = paused;
        if !paused {
            self.pending = None;
            self.resumed = Some(Instant::now());
            return;
        }
        self.appeared = None;
        self.dismissed = false;
        self.resumed = None;
        self.report = None;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let snapshot = Arc::clone(snapshot);
        let ctx = ctx.clone();
        let catalog = knowledge.shared_catalog();
        std::thread::spawn(move || {
            let _ = tx.send(Report::collect(&snapshot, id, &catalog));
            ctx.request_repaint();
        });
    }

    pub(super) fn transition(&mut self, ui: &egui::Ui) -> f32 {
        if let Some(report) = self.pending.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.report = Some(report);
            self.pending = None;
        }
        let visible = self.report.is_some()
            && !self.dismissed
            && (self.paused
                || self
                    .resumed
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(2)));
        let id = ui.id().with("pause_review_fade");
        let fade = ui.ctx().animate_bool_with_time(id, visible, 0.24);
        if self.dismissed || self.report.is_none() {
            0.
        } else {
            fade
        }
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut egui::Ui,
        interactive: bool,
        icons: &mut crate::icons::Icons,
    ) {
        let Some(report) = &self.report else { return };
        let ru = lang(ui) == Language::Russian;
        let (header, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 17.), Sense::hover());
        ui.painter().text(
            header.left_center(),
            Align2::LEFT_CENTER,
            format!(
                "Ⅱ  {}   {}",
                if ru { "ПАУЗА" } else { "PAUSE" },
                clock_label(report.clock)
            ),
            FontId::proportional(12.),
            GREEN,
        );
        let close =
            egui::Rect::from_min_max(egui::pos2(header.right() - 20., header.top()), header.max);
        ui.painter().text(
            close.center(),
            Align2::CENTER_CENTER,
            "×",
            FontId::proportional(15.),
            MUTED,
        );
        if ui
            .interact(
                close,
                ui.id().with("dismiss_pause"),
                if interactive {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            )
            .clicked()
        {
            self.dismissed = true;
            ui.ctx().request_discard("Dismiss pause review");
        }
        let coral = Color32::from_rgb(255, 140, 144);
        let gold = Color32::from_rgb(243, 194, 118);
        let blue = Color32::from_rgb(141, 197, 255);
        let track = Color32::from_rgb(54, 68, 81);
        let (canvas, _) = ui.allocate_exact_size(
            egui::vec2(
                ui.available_width(),
                if report.died && report.buy.is_some() {
                    106.
                } else {
                    96.
                },
            ),
            Sense::hover(),
        );
        let p = ui.painter_at(canvas);
        let width = canvas.width();
        let split = (width * 0.60).floor();
        let at = |x, y| canvas.min + egui::vec2(x, y);
        let text = |x, y, align, label: String, size, color| {
            p.text(at(x, y), align, label, FontId::proportional(size), color)
        };
        let left = Align2::LEFT_TOP;
        let right = Align2::RIGHT_TOP;
        let bar = |x, y, w, h, color| {
            p.rect_filled(
                egui::Rect::from_min_size(at(x, y), egui::vec2(w, h)),
                1.,
                color,
            );
        };
        let dead = report
            .deaths
            .as_ref()
            .map(|v| v.iter().fold(0.0, |sum, (a, b)| sum + (b - a)));
        let death_focus = report.died || dead.is_some_and(|d| d > 0.) || report.buy.is_none();
        let dead_label = if ru { "В ТАВЕРНЕ" } else { "TIME DEAD" };
        let seconds = dead.map_or_else(
            || "—".into(),
            |d| format!("{d:.0} {}", if ru { "с" } else { "s" }),
        );
        let fill = (self
            .appeared
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f32()
            / 0.35)
            .min(1.);
        if fill < 1. {
            ui.ctx().request_repaint();
        }
        let purchase_bar = |x, y, w, buy: &Purchase| {
            bar(x, y, w, 3., track);
            if let Some(n) = buy.missing {
                let fraction = 1. - n as f32 / buy.cost as f32;
                bar(x, y, w * fraction * fill, 3., GREEN);
            }
        };
        if death_focus {
            draw_art(
                ui,
                icons,
                "heroes",
                &report.hero,
                egui::Rect::from_min_max(at(split - 39., 2.), at(split - 4., 32.)),
            );
            text(1., 0., left, dead_label.into(), 8., coral);
            text(0., 8., left, seconds.clone(), 24., coral);
            if let Some(d) = dead.filter(|_| report.clock > 0.) {
                text(
                    1.,
                    35.,
                    left,
                    format!(
                        "{:.0}% {}",
                        100. * d / report.clock,
                        if ru { "матча" } else { "of match" }
                    ),
                    9.,
                    MUTED,
                );
            }
            let w = split - 7.;
            for &(a, b) in report
                .deaths
                .iter()
                .flatten()
                .filter(|(a, b)| b > a && report.clock > 0.)
            {
                let scale = w / report.clock.max(1.) as f32;
                bar(
                    1. + a as f32 * scale,
                    50.,
                    ((b - a) as f32 * scale).max(1.),
                    3.,
                    coral,
                );
            }
        } else if let Some(buy) = &report.buy {
            let art = egui::Rect::from_min_max(at(1., 12.), at(47., 47.));
            draw_art(ui, icons, "items", &buy.id, art);
            let name = egui::Rect::from_min_max(at(1., 0.), at(split - 4., 12.));
            p.with_clip_rect(name).text(
                name.min,
                left,
                &buy.name,
                FontId::proportional(11.),
                Color32::WHITE,
            );
            let value = egui::Rect::from_min_max(at(50., 14.), at(split - 2., 38.));
            let caption = if buy.missing == Some(0) {
                "✓".into()
            } else {
                buy.amount(ru)
            };
            p.with_clip_rect(value).text(
                value.left_center(),
                Align2::LEFT_CENTER,
                caption,
                FontId::proportional(19.),
                GREEN,
            );
            let caption = if buy.missing == Some(0) {
                buy.amount(ru)
            } else if ru {
                "до покупки".into()
            } else {
                "gold to buy".into()
            };
            text(50., 38., left, caption, 8., MUTED);
            purchase_bar(1., 51., split - 7., buy);
        }
        for (i, (unit, color)) in [
            (
                if ru {
                    "ЗОЛОТО / МИН"
                } else {
                    "GOLD / MIN"
                },
                gold,
            ),
            (if ru { "ОПЫТ / МИН" } else { "XP / MIN" }, blue),
        ]
        .into_iter()
        .enumerate()
        {
            let y = i as f32 * 27.;
            text(split + 5., y, left, unit.into(), 8., color);
            let value = report.rates[i];
            text(
                split + 5.,
                y + 8.,
                left,
                value.map_or_else(|| "—".into(), |n| format!("{n:.0}")),
                15.,
                color,
            );
            if let Some((v, b)) = value.zip(report.baseline[i]) {
                text(
                    width - 1.,
                    y + 12.,
                    right,
                    format!("{:+.0}", v - b),
                    9.,
                    color,
                );
            }
        }
        if report.baseline.iter().any(Option::is_some) {
            text(
                width - 1.,
                54.,
                right,
                if ru {
                    "Δ за 3 мин"
                } else {
                    "Δ over 3 min"
                }
                .into(),
                8.,
                MUTED,
            );
        }
        if let Some(buy) = report.buy.as_ref().filter(|_| death_focus) {
            let caption = match buy.missing {
                Some(n) if n > 0 => format!("{n} {}", if ru { "золота" } else { "gold" }),
                _ => buy.amount(ru),
            };
            draw_art(
                ui,
                icons,
                "items",
                &buy.id,
                egui::Rect::from_min_max(at(1., 69.), at(31., 91.)),
            );
            let amount = text(width - 1., 72., right, caption, 12., GREEN);
            let bounds = egui::Rect::from_min_max(
                at(34., 73.),
                egui::pos2(amount.left() - 3., canvas.bottom()),
            );
            p.with_clip_rect(bounds).text(
                bounds.min,
                left,
                &buy.name,
                FontId::proportional(10.),
                Color32::WHITE,
            );
            purchase_bar(1., 93., width - 2., buy);
        } else if !death_focus {
            text(1., 70., left, dead_label.into(), 9., MUTED);
            text(width - 1., 69., right, seconds, 12., coral);
        }
    }
}

fn draw_art(
    ui: &egui::Ui,
    icons: &mut crate::icons::Icons,
    kind: &str,
    id: &str,
    bounds: egui::Rect,
) {
    if let Some(texture) = icons.get(ui.ctx(), kind, id) {
        let dimensions = texture.size_vec2();
        let size = dimensions * (bounds.width() / dimensions.x).min(bounds.height() / dimensions.y);
        ui.painter().image(
            texture.id(),
            egui::Rect::from_center_size(bounds.center(), size),
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            Color32::WHITE,
        );
    } else {
        ui.painter().text(
            bounds.center(),
            Align2::CENTER_CENTER,
            crate::phosphor::glyph(if kind == "items" { "package" } else { "user" }),
            FontId::proportional(22.),
            MUTED,
        );
    }
}

struct Purchase {
    id: String,
    name: String,
    cost: u64,
    missing: Option<u64>,
}
impl Purchase {
    fn amount(&self, ru: bool) -> String {
        match self.missing {
            Some(0) => if ru {
                "Можно купить"
            } else {
                "Ready to buy"
            }
            .into(),
            Some(n) => n.to_string(),
            None => "—".into(),
        }
    }
}

fn baseline(db: &Connection, id: i64, clock: f64) -> [Option<f64>; 2] {
    if clock < 180. {
        return [None; 2];
    }
    // Use one actual packet within a heartbeat of the comparison instant.
    db.query_row("SELECT json_extract(raw_json,'$.player.gpm'),json_extract(raw_json,'$.player.xpm') FROM gsi_packets WHERE match_id=?1 AND game_clock BETWEEN ?2-12 AND ?2 ORDER BY game_clock DESC,id DESC LIMIT 1",rusqlite::params![id,clock-180.],|row|Ok([row.get(0)?,row.get(1)?])).unwrap_or([None;2])
}

impl Report {
    fn collect(
        snapshot: &UiSnapshot,
        id: i64,
        catalog: &std::sync::RwLock<crate::entities::Catalog>,
    ) -> Self {
        let raw = snapshot.live.as_ref().unwrap();
        let clock = raw["map"]["clock_time"].as_f64().unwrap_or_default();
        let db =
            Connection::open_with_flags(&snapshot.health.db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                .ok();
        let history = db.as_ref().map_or([None; 2], |db| baseline(db, id, clock));
        let hero = raw["hero"]["name"]
            .as_str()
            .unwrap_or("")
            .trim_start_matches("npc_dota_hero_");
        let buy = snapshot
            .overlay_plan
            .as_ref()
            .filter(|p| p.hero.trim_start_matches("npc_dota_hero_") == hero)
            .and_then(|p| {
                p.purchases.iter().find(|p| {
                    p.cost > 0 && !crate::purchase_progress::owned_items(raw).any(|s| s == p.item)
                })
            })
            .map(|pick| {
                let catalog = catalog.read().ok();
                let def = catalog.as_ref().and_then(|c| c.item(&pick.item));
                let name = def
                    .and_then(|v| v["dname"].as_str())
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        pick.item
                            .split('_')
                            .map(|word| {
                                let mut c = word.chars();
                                c.next()
                                    .map(|first| first.to_uppercase().to_string() + c.as_str())
                                    .unwrap_or_default()
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                    });
                let owned = catalog
                    .as_ref()
                    .and_then(|c| crate::purchase_progress::calculate(raw, &pick.item, c).assembly)
                    .map_or(0, |a| a.owned);
                Purchase {
                    id: pick.item.clone(),
                    name,
                    cost: pick.cost,
                    missing: raw["player"]["gold"]
                        .as_u64()
                        .map(|gold| pick.cost.saturating_sub(owned).saturating_sub(gold)),
                }
            });
        let deaths = db
            .as_ref()
            .and_then(|db| crate::tavern::intervals(db, id).ok())
            .map(|spans| {
                let mut previous = 0_f64;
                spans
                    .into_iter()
                    .filter_map(|span| {
                        let a = previous.max(span.start);
                        let b = clock.min(span.end);
                        previous = previous.max(b);
                        (b > a).then_some((a, b))
                    })
                    .collect()
            });
        Self {
            hero: hero.to_owned(),
            clock,
            deaths,
            rates: [
                snapshot
                    .metrics
                    .gpm
                    .or(snapshot.farm.gpm)
                    .or_else(|| raw["player"]["gpm"].as_f64()),
                snapshot
                    .metrics
                    .xpm
                    .or_else(|| raw["player"]["xpm"].as_f64()),
            ],
            died: raw["player"]["deaths"].as_u64().is_some_and(|n| n > 0),
            baseline: history,
            buy,
        }
    }
}

#[cfg(test)]
impl PauseReview {
    pub(super) fn test_wait_for_review(&mut self) -> bool {
        self.pending
            .take()
            .and_then(|rx| rx.recv_timeout(Duration::from_secs(2)).ok())
            .is_some()
    }
    pub(super) fn test_dismiss(&mut self) {
        self.dismissed = true;
    }
}

#[test]
fn comparison_requires_history_near_three_minutes_ago() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE gsi_packets(id INTEGER PRIMARY KEY,match_id INTEGER,game_clock REAL,raw_json TEXT);
    INSERT INTO gsi_packets VALUES(1,7,120,'{\"player\":{\"gpm\":0,\"xpm\":280}}');").unwrap();
    assert_eq!(baseline(&db, 7, 300.), [Some(0.), Some(280.)]);
    assert_eq!(baseline(&db, 8, 300.), [None; 2]);
    assert_eq!(baseline(&db, 7, 340.), [None; 2]);
}
