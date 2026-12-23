//! The daemon sends a bounded summary on pause. Archive-only queries stay off the UI thread.
use super::*;
use crate::overlay_metrics::round::{Event, Summary};
use egui::{Align2, FontId, Rect, Sense, pos2, vec2};
use rusqlite::{Connection, OpenFlags};
use std::sync::{Arc, mpsc};

const CORAL: Color32 = Color32::from_rgb(255, 139, 145);
const SKY: Color32 = Color32::from_rgb(145, 201, 255);
const GOLD: Color32 = Color32::from_rgb(243, 195, 119);

#[derive(Default)]
pub(super) struct PauseReview {
    match_id: Option<i64>,
    paused: bool,
    dismissed: bool,
    pending: Option<mpsc::Receiver<Report>>,
    report: Option<Report>,
}

struct Report {
    hero: String,
    clock: f64,
    kda: [String; 3],
    stats: Summary,
    income: Option<[f64; 3]>,
    cells: Vec<Cell>,
}
struct Cell {
    en: &'static str,
    ru: &'static str,
    value: String,
    color: Color32,
}

fn number(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.0}"))
}

impl Report {
    fn collect(snapshot: &UiSnapshot, db: Option<&Connection>) -> Self {
        let raw = snapshot.live.as_ref().unwrap();
        let clock = raw["map"]["clock_time"].as_f64().unwrap_or_default();
        let player = &raw["player"];
        let hero = &raw["hero"];
        let mut stats = snapshot.pause_stats.clone().unwrap_or_default();
        let mut history = [None; 2];
        if let (Some(db), Some(id)) = (db, snapshot.live_match_id) {
            history = baseline(db, id, clock);
            if let Ok(spans) = crate::tavern::intervals(db, id) {
                let mut end = 0_f64;
                let mut total = 0.;
                for span in spans {
                    let start = end.max(span.start);
                    end = end.max(span.end.min(clock));
                    total += (end - start).max(0.);
                }
                stats.dead = Some(total);
            }
        }
        let count = |k: &str| player[k].as_f64().filter(|v| *v >= 0.);
        let kda = ["kills", "deaths", "assists"].map(|k| number(count(k)));
        let income = (|| {
            let sources = [
                count("gold_from_hero_kills")?,
                count("gold_from_creep_kills")? + count("gold_from_summon_kills")?,
                count("gold_from_income")? + count("gold_from_shared")?,
            ];
            (clock >= 0. && sources.iter().sum::<f64>() > 0.).then_some(sources)
        })();
        let mut cells = Vec::with_capacity(12);
        let mut cell = |en, ru, value, color| {
            cells.push(Cell {
                en,
                ru,
                value,
                color,
            })
        };
        if clock < 0. {
            cell("Level", "Уровень", number(hero["level"].as_f64()), GREEN);
            cell("Health", "Здоровье", number(hero["health"].as_f64()), CORAL);
            cell("Mana", "Мана", number(hero["mana"].as_f64()), SKY);
            cell("Gold", "Золото", number(count("gold")), GOLD);
            cell("Last hits", "Добито", number(count("last_hits")), GOLD);
            cell("Denies", "Денаи", number(count("denies")), MUTED);
        } else {
            let team = match player["team_name"].as_str() {
                Some("radiant") => raw["map"]["radiant_score"].as_f64(),
                Some("dire") => raw["map"]["dire_score"].as_f64(),
                _ => None,
            };
            let kp = count("kills")
                .zip(count("assists"))
                .zip(team)
                .filter(|((k, a), n)| *n > 0. && k + a <= *n)
                .map(|((k, a), n)| 100. * (k + a) / n);
            let per_min = |k| count(k).filter(|_| clock >= 30.).map(|v| 60. * v / clock);
            let duration = |v: Option<f64>| v.map_or_else(|| "—".into(), |v| format!("≈{v:.1}"));
            let rate = |value: Option<f64>, i: usize| match value.zip(history[i]) {
                Some((v, b)) => format!("{v:.0} {:+.0}", v - b),
                None => number(value),
            };
            cell(
                "Kill share",
                "Участие",
                kp.map_or_else(|| "—".into(), |v| format!("{v:.0}%")),
                GREEN,
            );
            cell(
                "Best streak",
                "Макс. серия",
                stats
                    .best_streak
                    .map_or_else(|| "—".into(), |v| v.to_string()),
                GREEN,
            );
            cell("Dead · s", "Таверна · с", duration(stats.dead), CORAL);
            cell("Stun · s", "Стан · с", duration(stats.stunned), CORAL);
            cell(
                "Silence · s",
                "Безмолв. · с",
                duration(stats.silenced),
                CORAL,
            );
            cell(
                "HP <25% · s",
                "HP <25% · с",
                duration(stats.critical),
                CORAL,
            );
            cell(
                "GPM",
                "GPM",
                rate(
                    snapshot
                        .metrics
                        .gpm
                        .or(snapshot.farm.gpm)
                        .or_else(|| count("gpm")),
                    0,
                ),
                GOLD,
            );
            cell(
                "XPM",
                "XPM",
                rate(snapshot.metrics.xpm.or_else(|| count("xpm")), 1),
                SKY,
            );
            cell("Gold", "Золото", number(count("gold")), GOLD);
            cell(
                "LH / denies",
                "Крипы / ден.",
                format!(
                    "{} / {}",
                    number(count("last_hits")),
                    number(count("denies"))
                ),
                GOLD,
            );
            cell(
                "LH / min",
                "Крипов/мин",
                per_min("last_hits").map_or_else(|| "—".into(), |v| format!("{v:.1}")),
                GREEN,
            );
            cell(
                "Cmd / min",
                "Команд/мин",
                number(per_min("commands_issued")),
                SKY,
            );
        }
        Self {
            hero: hero["name"]
                .as_str()
                .unwrap_or("")
                .trim_start_matches("npc_dota_hero_")
                .into(),
            clock,
            kda,
            stats,
            income,
            cells,
        }
    }
}

impl PauseReview {
    pub(super) fn sample() -> Self {
        let stats = Summary {
            dead: Some(40.),
            stunned: Some(8.5),
            silenced: Some(6.),
            critical: Some(17.),
            best_streak: Some(3),
            observed: 1000.,
            events: [
                (140., 1, 0, 0),
                (237., 0, 0, 1),
                (350., 0, 1, 0),
                (515., 2, 0, 0),
                (710., 0, 1, 0),
                (940., 1, 0, 1),
            ]
            .into_iter()
            .map(|(clock, kills, deaths, assists)| Event {
                clock,
                kills,
                deaths,
                assists,
            })
            .collect(),
        };
        let snapshot = UiSnapshot {
            pause_stats: Some(stats),
            live: Some(serde_json::json!({
                "hero":{"name":"enigma"},"map":{"clock_time":1000,"radiant_score":12},
                "player":{"kills":4,"deaths":2,"assists":2,"team_name":"radiant","gold":548,"gpm":390,
                          "xpm":466,"last_hits":87,"denies":12,"commands_issued":1762,
                          "gold_from_hero_kills":900,"gold_from_creep_kills":2000,"gold_from_summon_kills":100,
                          "gold_from_income":1400,"gold_from_shared":100}
            })),
            ..Default::default()
        };
        Self {
            report: Some(Report::collect(&snapshot, None)),
            paused: true,
            ..Default::default()
        }
    }

    pub(super) fn observe(
        &mut self,
        snapshot: &Arc<UiSnapshot>,
        ctx: &egui::Context,
        _knowledge: &crate::chat_text::ChatText,
    ) {
        if self.match_id != snapshot.live_match_id || snapshot.live.is_none() {
            *self = Self {
                match_id: snapshot.live_match_id,
                ..Default::default()
            };
        }
        let Some(paused) = snapshot
            .live
            .as_ref()
            .and_then(|v| v["map"]["paused"].as_bool())
        else {
            return;
        };
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        self.pending = None;
        self.dismissed = false;
        if !paused {
            return;
        }
        if snapshot.pause_stats.is_some() {
            self.report = Some(Report::collect(snapshot, None));
            return;
        }
        self.report = None;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let snapshot = Arc::clone(snapshot);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let db = Connection::open_with_flags(
                &snapshot.health.db_path,
                OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .ok();
            let _ = tx.send(Report::collect(&snapshot, db.as_ref()));
            ctx.request_repaint();
        });
    }

    pub(super) fn transition(&mut self, ui: &egui::Ui) -> f32 {
        if let Some(report) = self.pending.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.report = Some(report);
            self.pending = None;
        }
        if self.dismissed || self.report.is_none() || !self.paused {
            return 0.;
        }
        ui.ctx().animate_bool_with_time(
            ui.id().with(("pause_review_fade", self.match_id)),
            true,
            0.12,
        )
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut egui::Ui,
        interactive: bool,
        icons: &mut crate::icons::Icons,
    ) {
        let Some(report) = &self.report else { return };
        let ru = lang(ui) == Language::Russian;
        let w = ui.available_width();
        let cols = if w < 205. {
            2
        } else if w >= 260. && report.clock >= 0. {
            4
        } else {
            3
        };
        let rail = if report.clock >= 0. { 19. } else { 1. };
        let grid_bottom = 18. + rail + 26. * report.cells.len().div_ceil(cols) as f32;
        let height = grid_bottom + if report.income.is_some() { 16. } else { 0. };
        let (bounds, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
        let p = ui.painter_at(bounds);
        let at = |x, y| bounds.min + vec2(x, y);
        let close = Rect::from_min_size(at(w - 17., 0.), vec2(17., 17.));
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
        p.text(
            close.center(),
            Align2::CENTER_CENTER,
            "×",
            FontId::proportional(14.),
            MUTED,
        );
        let mut x = 1.;
        if w >= 215. {
            draw_art(
                ui,
                icons,
                "heroes",
                &report.hero,
                Rect::from_min_size(at(0., 1.), vec2(25., 16.)),
            );
            x = 28.;
        }
        let title = if ru { "ПАУЗА" } else { "PAUSE" };
        let header = Rect::from_min_max(at(x, 0.), at(w - 88., 18.));
        p.with_clip_rect(header).text(
            header.left_center(),
            Align2::LEFT_CENTER,
            format!("{title}  {}", clock_label(report.clock)),
            FontId::proportional(10.),
            GREEN,
        );
        for (i, color) in [GREEN, CORAL, SKY].into_iter().enumerate() {
            let middle = w - 75. + i as f32 * 22.;
            p.text(
                at(middle, 9.),
                Align2::CENTER_CENTER,
                &report.kda[i],
                FontId::monospace(10.),
                color,
            );
            if i < 2 {
                p.text(
                    at(middle + 11., 9.),
                    Align2::CENTER_CENTER,
                    "/",
                    FontId::proportional(9.),
                    MUTED,
                );
            }
        }
        if report.clock >= 0. {
            report.timeline(
                ui,
                &p,
                Rect::from_min_size(at(2., 18.), vec2(w - 4., rail - 1.)),
                ru,
            );
        }
        let stride = w / cols as f32;
        for (i, cell) in report.cells.iter().enumerate() {
            let rect = Rect::from_min_size(
                at(
                    (i % cols) as f32 * stride,
                    18. + rail + (i / cols) as f32 * 26.,
                ),
                vec2(stride - 1., 25.),
            );
            p.rect_filled(rect, 2., Color32::from_rgba_unmultiplied(12, 21, 32, 175));
            let ink = p.with_clip_rect(rect);
            ink.text(
                rect.min + vec2(4., 1.),
                Align2::LEFT_TOP,
                if ru { cell.ru } else { cell.en },
                FontId::proportional(8.5),
                MUTED,
            );
            ink.text(
                rect.left_bottom() + vec2(4., -1.),
                Align2::LEFT_BOTTOM,
                &cell.value,
                FontId::proportional(11.5),
                cell.color,
            );
            if cell.value.starts_with('≈') && ui.rect_contains_pointer(rect) {
                let observed = clock_label(report.stats.observed);
                ui.interact(rect, ui.id().with(("observed", i)), Sense::hover())
                    .hud_hover(if ru {
                        format!(
                            "Оценка по игровому времени. Наблюдали {observed}, без пропусков связи."
                        )
                    } else {
                        format!("Estimated over {observed} of game time. Gaps excluded.")
                    });
            }
        }
        if let Some(income) = report.income {
            let sum = income.iter().sum::<f64>();
            let names = if ru {
                ["Герои", "Крипы", "Прочее"]
            } else {
                ["Heroes", "Creeps", "Other"]
            };
            let mut offset = 0.;
            for (i, color) in [CORAL, GOLD, SKY].into_iter().enumerate() {
                let part = (income[i] / sum) as f32;
                let rect =
                    Rect::from_min_size(at(i as f32 * w / 3., grid_bottom), vec2(w / 3., 13.));
                p.with_clip_rect(rect).text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    format!("{} {:.0}%", names[i], part * 100.),
                    FontId::proportional(8.5),
                    color,
                );
                p.rect_filled(
                    Rect::from_min_size(at(offset, grid_bottom + 13.), vec2(w * part, 2.)),
                    0.,
                    color,
                );
                offset += w * part;
                if ui.rect_contains_pointer(rect) {
                    let label = if ru { "Золото" } else { "Gold" };
                    ui.interact(rect, ui.id().with(("income", i)), Sense::hover())
                        .hud_hover(format!("{label} · {}  {:.0}", names[i], income[i]));
                }
            }
        }
    }
}

impl Report {
    fn timeline(&self, ui: &egui::Ui, p: &egui::Painter, rect: Rect, ru: bool) {
        let y = rect.center().y;
        let x = |t: f64| rect.left() + rect.width() * (t / self.clock.max(1.)).clamp(0., 1.) as f32;
        p.hline(
            rect.x_range(),
            y,
            egui::Stroke::new(1_f32, MUTED.gamma_multiply(0.7)),
        );
        let step = (self.clock / 60. / 8.).ceil().max(1.) * 60.;
        for i in 0..=8 {
            let t = i as f64 * step;
            if t > self.clock {
                break;
            }
            p.vline(x(t), y - 2. ..=y + 2., egui::Stroke::new(1_f32, MUTED));
        }
        for e in &self.stats.events {
            let at = x(e.clock).clamp(rect.left() + 1., rect.right() - 1.);
            if e.kills > 0 {
                p.vline(at, y - 7. ..=y - 1., egui::Stroke::new(2_f32, GREEN));
            }
            if e.deaths > 0 {
                p.vline(at, y + 1. ..=y + 7., egui::Stroke::new(2_f32, CORAL));
            }
            if e.assists > 0 {
                p.circle_filled(pos2(at, y), 1.7, SKY);
            }
        }
        let response = ui.interact(rect, ui.id().with("combat_clock"), Sense::hover());
        if let Some(pointer) = response.hover_pos() {
            let nearest = self.stats.events.iter().min_by(|a, b| {
                (x(a.clock) - pointer.x)
                    .abs()
                    .total_cmp(&(x(b.clock) - pointer.x).abs())
            });
            let label = if let Some(e) = nearest.filter(|e| (x(e.clock) - pointer.x).abs() <= 6.) {
                format!(
                    "{}   K / D / A    +{} / +{} / +{}",
                    clock_label(e.clock),
                    e.kills,
                    e.deaths,
                    e.assists
                )
            } else if ru {
                "Сверху — убийства, снизу — смерти, точки — помощь".into()
            } else {
                "Kills above, deaths below, assists marked by dots".into()
            };
            response.hud_hover(label);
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

fn baseline(db: &Connection, id: i64, clock: f64) -> [Option<f64>; 2] {
    if clock < 180. {
        return [None; 2];
    }
    // Use one actual packet within a heartbeat of the comparison instant.
    db.query_row("SELECT json_extract(raw_json,'$.player.gpm'),json_extract(raw_json,'$.player.xpm') FROM gsi_packets WHERE match_id=?1 AND game_clock BETWEEN ?2-12 AND ?2 ORDER BY game_clock DESC,id DESC LIMIT 1",rusqlite::params![id,clock-180.],|row|Ok([row.get(0)?,row.get(1)?])).unwrap_or([None;2])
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
