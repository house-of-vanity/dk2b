use crate::{net, review::Review, view};
use dk2b_report_types::{Cursor, PeerObservation, Report};
use egui::{Color32, Context, RichText, TextureHandle, Ui};
use serde::Deserialize;
use serde_json::json;
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};
use wasm_bindgen::{JsCast, closure::Closure};

pub const MINT: Color32 = Color32::from_rgb(116, 223, 190);
pub const MUTED: Color32 = Color32::from_rgb(156, 177, 191);
pub const PANEL: Color32 = Color32::from_rgb(25, 36, 48);

#[derive(Clone, Copy, PartialEq)]
pub enum Lang {
    En,
    Ru,
}
impl Lang {
    pub fn t(self, en: &'static str, ru: &'static str) -> &'static str {
        if self == Self::Ru { ru } else { en }
    }
}

#[derive(Deserialize)]
pub struct Entry {
    pub id: String,
    pub hero: String,
    pub comment: String,
    #[serde(default)]
    pub nickname: Option<String>,
    pub requested_clock: Option<f64>,
}
#[derive(Deserialize)]
pub struct Message {
    pub question: String,
    pub answer: String,
    pub status: String,
    pub error: Option<String>,
    pub requested_clock: Option<f64>,
}
#[derive(Deserialize)]
pub struct Frame {
    pub id: i64,
    pub raw: serde_json::Value,
    pub teammates: Vec<PeerObservation>,
}
impl Message {
    pub fn pending(&self) -> bool {
        matches!(
            self.status.as_str(),
            "queued" | "running" | "streaming" | "tools" | "pending"
        )
    }
}
pub enum Event {
    List(Result<Vec<Entry>, String>),
    Detail(String, Result<Box<Report>, String>),
    Frame(String, Cursor, Result<Frame, String>),
    Chat(String, Result<Vec<Message>, String>),
    Sent(String, Result<(), String>),
    Icon(String, Option<egui::ColorImage>),
}
pub type Inbox = Rc<RefCell<Vec<Event>>>;

#[derive(Default)]
pub struct Icons {
    entries: HashMap<String, Option<TextureHandle>>,
}
impl Icons {
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        inbox: &Inbox,
        kind: &str,
        key: &str,
        size: egui::Vec2,
        label: &str,
    ) {
        let valid = !key.is_empty()
            && key.len() <= 120
            && key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        let path = format!("{kind}/{key}");
        if valid && !self.entries.contains_key(&path) {
            self.entries.insert(path.clone(), None);
            net::icon(ui.ctx(), inbox, kind, key);
        }
        let (r, response) = ui.allocate_exact_size(size, egui::Sense::hover());
        if let Some(Some(tex)) = self.entries.get(&path) {
            ui.painter().image(
                tex.id(),
                r,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            ui.painter()
                .rect_filled(r, 3., Color32::from_rgb(44, 60, 73));
            let initials: String = label
                .split_whitespace()
                .filter_map(|s| s.chars().next())
                .take(2)
                .collect();
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                initials,
                egui::FontId::monospace(12.),
                MUTED,
            );
        }
        response.on_hover_text(label);
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    Match,
    Analyst,
    Player,
}

pub struct Reports {
    surface: web_sys::HtmlCanvasElement,
    _hash_listener: Closure<dyn FnMut()>,
    inbox: Inbox,
    icons: Icons,
    entries: Vec<Entry>,
    list_loading: bool,
    selected: String,
    last_hash: String,
    detail: Option<Review>,
    detail_loading: bool,
    draft: String,
    chat: Vec<Message>,
    chat_loading: bool,
    chat_reload: bool,
    sending: bool,
    next_poll: f64,
    list_error: Option<String>,
    detail_error: Option<String>,
    chat_error: Option<String>,
    tab: Tab,
    lang: Lang,
}

fn hash() -> String {
    web_sys::window()
        .and_then(|w| w.location().hash().ok())
        .unwrap_or_default()
        .trim_start_matches('#')
        .to_owned()
}

fn valid_id(id: &str) -> bool {
    id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

impl Reports {
    pub fn new(cc: &eframe::CreationContext<'_>, surface: web_sys::HtmlCanvasElement) -> Self {
        let ctx = &cc.egui_ctx;
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(17, 25, 33);
        visuals.extreme_bg_color = Color32::from_rgb(12, 19, 26);
        visuals.selection.bg_fill = Color32::from_rgb(39, 91, 85);
        visuals.weak_text_color = Some(MUTED);
        visuals.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(215, 225, 232);
        ctx.set_visuals(visuals);
        ctx.style_mut(|style| {
            style
                .text_styles
                .insert(egui::TextStyle::Small, egui::FontId::proportional(11.));
        });
        let window = web_sys::window().expect("browser window");
        let repaint = ctx.clone();
        let hash_listener = Closure::<dyn FnMut()>::new(move || repaint.request_repaint());
        window.set_onhashchange(Some(hash_listener.as_ref().unchecked_ref()));
        let preferred = window
            .local_storage()
            .ok()
            .flatten()
            .and_then(|s| s.get_item("dk2b-report-language").ok().flatten())
            .or_else(|| window.navigator().language())
            .unwrap_or_default();
        let mut app = Self {
            surface,
            _hash_listener: hash_listener,
            inbox: Default::default(),
            icons: Default::default(),
            entries: vec![],
            list_loading: false,
            selected: String::new(),
            last_hash: String::new(),
            detail: None,
            detail_loading: false,
            draft: String::new(),
            chat: vec![],
            chat_loading: false,
            chat_reload: false,
            sending: false,
            next_poll: 0.,
            list_error: None,
            detail_error: None,
            chat_error: None,
            tab: Tab::Match,
            lang: if preferred.starts_with("ru") {
                Lang::Ru
            } else {
                Lang::En
            },
        };
        app.list(ctx);
        app.sync_hash(ctx);
        app
    }

    fn list(&mut self, ctx: &Context) {
        self.list_loading = true;
        self.list_error = None;
        net::get(ctx, &self.inbox, "/api/reports".into(), Event::List);
    }

    fn sync_hash(&mut self, ctx: &Context) {
        let id = hash();
        if self.last_hash != id {
            self.last_hash.clone_from(&id);
            self.open(ctx, if valid_id(&id) { id } else { String::new() });
        }
    }

    fn navigate(&mut self, ctx: &Context, id: String) {
        if let Some(window) = web_sys::window() {
            let _ = window.location().set_hash(&id);
        }
        self.last_hash.clone_from(&id);
        self.open(ctx, id);
    }

    fn open(&mut self, ctx: &Context, id: String) {
        let _ = self.surface.set_attribute(
            "aria-label",
            self.lang.t("Match reports", "Отчёты о матчах"),
        );
        if let Some(d) = web_sys::window().and_then(|w| w.document()) {
            d.set_title(self.lang.t("dk2b · Reports", "dk2b · Отчёты"));
        }
        self.selected = id.clone();
        self.detail = None;
        self.detail_error = None;
        self.chat.clear();
        self.chat_loading = false;
        self.chat_reload = false;
        self.sending = false;
        self.chat_error = None;
        self.draft.clear();
        self.tab = Tab::Match;
        self.detail_loading = !id.is_empty();
        if self.detail_loading {
            net::get(ctx, &self.inbox, format!("/api/reports/{id}"), move |r| {
                Event::Detail(id, r)
            });
        }
    }

    fn load_chat(&mut self, ctx: &Context) {
        if !self.chat_loading {
            self.chat_loading = true;
            let id = self.selected.clone();
            net::get(
                ctx,
                &self.inbox,
                format!("/api/reports/{id}/chat"),
                move |r| Event::Chat(id, r),
            );
        }
    }

    fn events(&mut self, ctx: &Context) {
        let events = std::mem::take(&mut *self.inbox.borrow_mut());
        for event in events {
            match event {
                Event::List(result) => {
                    self.list_loading = false;
                    match result {
                        Ok(v) => self.entries = v,
                        Err(e) => self.list_error = Some(e),
                    }
                }
                Event::Detail(id, result) if self.selected == id => {
                    self.detail_loading = false;
                    match result.and_then(|report| Review::new(*report)) {
                        Ok(review) => self.detail = Some(review),
                        Err(e) => self.detail_error = Some(e),
                    }
                }
                Event::Frame(report_id, cursor, result) if self.selected == report_id => {
                    let Some(review) = self.detail.as_mut() else {
                        continue;
                    };
                    if review.loading != Some(cursor) {
                        continue;
                    }
                    review.loading = None;
                    if review.cursor == cursor {
                        let state = result.and_then(|p| {
                            if p.id == cursor.packet_id {
                                Ok((p.raw, p.teammates))
                            } else {
                                Err("Unexpected packet ID".into())
                            }
                        });
                        match state {
                            Ok(value) => review.frame = Some(value),
                            Err(e) => {
                                review.failed_frame = true;
                                self.detail_error = Some(e);
                            }
                        }
                    }
                }
                Event::Chat(id, result) if self.selected == id => {
                    self.chat_loading = false;
                    match result {
                        Ok(chat) => {
                            self.chat_error = None;
                            self.chat = chat;
                        }
                        Err(e) => self.chat_error = Some(e),
                    }
                    self.next_poll = ctx.input(|i| i.time) + 1.;
                    if std::mem::take(&mut self.chat_reload) {
                        self.load_chat(ctx);
                    }
                }
                Event::Sent(id, result) if self.selected == id => {
                    self.sending = false;
                    match result {
                        Ok(()) => {
                            self.draft.clear();
                            self.chat_error = None;
                            if self.chat_loading {
                                self.chat_reload = true;
                            } else {
                                self.load_chat(ctx);
                            }
                        }
                        Err(e) => self.chat_error = Some(e),
                    }
                }
                Event::Icon(path, Some(image)) => {
                    self.icons.entries.insert(
                        path.clone(),
                        Some(ctx.load_texture(path, image, egui::TextureOptions::LINEAR)),
                    );
                }
                _ => {}
            }
        }
    }
}

impl eframe::App for Reports {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.sync_hash(ctx);
        self.events(ctx);
        let lang = self.lang;
        let wide = ctx.content_rect().width() >= 780.;
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("DK2B").size(20.).color(MINT).strong());
                ui.separator();
                if !wide && !self.selected.is_empty() {
                    if ui.button(lang.t("‹ Reports", "‹ Отчёты")).clicked() {
                        self.navigate(ctx, String::new());
                    }
                } else {
                    ui.label(RichText::new(lang.t("Match reports", "Отчёты о матчах")).strong());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button(lang.t("RU", "EN"))
                        .on_hover_text(lang.t("Русский", "English"))
                        .clicked()
                    {
                        self.lang = if lang == Lang::En { Lang::Ru } else { Lang::En };
                        if let Some(store) =
                            web_sys::window().and_then(|w| w.local_storage().ok().flatten())
                        {
                            let _ = store.set_item("dk2b-report-language", self.lang.t("en", "ru"));
                        }
                    }
                });
            });
            ui.add_space(3.);
        });
        let mut selected = None;
        let mut reload_list = false;
        let mut list = |ui: &mut Ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{}   {}",
                        lang.t("Reports", "Отчёты"),
                        self.entries.len()
                    ))
                    .strong(),
                );
                if ui
                    .add_enabled(!self.list_loading, egui::Button::new("↻"))
                    .on_hover_text(lang.t("Refresh reports", "Обновить список"))
                    .clicked()
                {
                    reload_list = true
                }
            });
            ui.separator();
            if let Some(e) = &self.list_error {
                ui.colored_label(Color32::LIGHT_RED, e);
            }
            if self.list_loading && self.entries.is_empty() {
                ui.spinner();
            } else if self.entries.is_empty() && self.list_error.is_none() {
                ui.weak(lang.t("No reports yet", "Пока нет отчётов"));
            }
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, 53., self.entries.len(), |ui, range| {
                    for index in range {
                        let item = &self.entries[index];
                        if view::row(
                            ui,
                            item,
                            item.id == self.selected,
                            &mut self.icons,
                            &self.inbox,
                        ) {
                            selected = Some(item.id.clone());
                        }
                    }
                });
        };
        if wide {
            egui::SidePanel::left("reports_sidebar")
                .exact_width((ctx.content_rect().width() * 0.235).clamp(225., 335.))
                .resizable(false)
                .show(ctx, &mut list);
        } else if self.selected.is_empty() {
            egui::CentralPanel::default().show(ctx, &mut list);
        }
        if reload_list {
            self.list(ctx)
        }
        if let Some(id) = selected {
            self.navigate(ctx, id)
        }
        if !wide && self.selected.is_empty() {
            return;
        }
        let mut ask = false;
        let mut refresh_chat = false;
        let mut reopen = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            if self.detail_loading {
                ui.spinner();
                return;
            }
            if let Some(err) = &self.detail_error {
                ui.colored_label(Color32::LIGHT_RED, err);
                if ui.button(lang.t("Retry", "Повторить")).clicked() {
                    if let Some(r) = self.detail.as_mut() {
                        r.failed_frame = false;
                        self.detail_error = None;
                    } else {
                        reopen = true;
                    }
                }
            }
            let Some(detail) = self.detail.as_mut() else {
                if self.selected.is_empty() {
                    ui.centered_and_justified(|ui| {
                        ui.weak(lang.t("Select a report", "Выберите отчёт"))
                    });
                }
                return;
            };
            view::header(ui, detail, lang, &mut self.icons, &self.inbox);
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Match, lang.t("Snapshot", "Снимок"));
                if ui
                    .selectable_value(
                        &mut self.tab,
                        Tab::Analyst,
                        lang.t("Analyst chat", "Чат аналитика"),
                    )
                    .clicked()
                {
                    refresh_chat = true;
                }
                if detail.report.chat.is_some() {
                    ui.selectable_value(
                        &mut self.tab,
                        Tab::Player,
                        lang.t("Player chat", "Чат игрока"),
                    );
                }
            });
            ui.separator();
            match self.tab {
                Tab::Match => view::snapshot(ui, detail, lang, &mut self.icons, &self.inbox),
                Tab::Player => view::player_chat(ui, detail, lang),
                Tab::Analyst => {
                    if let Some(e) = &self.chat_error {
                        ui.colored_label(Color32::LIGHT_RED, e);
                        if ui
                            .small_button(lang.t("Refresh conversation", "Обновить переписку"))
                            .clicked()
                        {
                            refresh_chat = true;
                        }
                    }
                    let sending = self.sending || self.chat.iter().any(Message::pending);
                    ask = view::analyst_chat(
                        ui,
                        &self.chat,
                        &mut self.draft,
                        sending,
                        self.chat_loading,
                        lang,
                    );
                }
            }
        });
        if reopen {
            self.open(ctx, self.selected.clone());
        }
        if let Some(r) = self.detail.as_mut() {
            if r.frame.is_none() && r.loading.is_none() && !r.failed_frame {
                let cursor = r.cursor;
                let id = self.selected.clone();
                let query = cursor
                    .requested_clock
                    .map(|c| format!("?clock={c}"))
                    .unwrap_or_default();
                let url = format!("/api/reports/{id}/packets/{}{query}", cursor.packet_id);
                r.loading = Some(cursor);
                net::get(ctx, &self.inbox, url, move |v| Event::Frame(id, cursor, v));
            }
            if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
                let title = format!(
                    "{} · {} · dk2b",
                    crate::review::entity_name(&r.report.summary.hero),
                    crate::review::clock_text(r.clock())
                );
                if doc.title() != title {
                    doc.set_title(&title);
                }
                let description = if r.frame.is_some() {
                    format!(
                        "{title} · {} #{}",
                        lang.t("Packet", "Снимок"),
                        r.cursor.packet_id
                    )
                } else {
                    title
                };
                if self.surface.get_attribute("aria-label").as_deref() != Some(&description) {
                    let _ = self.surface.set_attribute("aria-label", &description);
                }
            }
            if ask && !self.draft.trim().is_empty() {
                self.sending = true;
                let body = json!({"question":self.draft.trim(),"packet_id":r.cursor.packet_id,
                    "requested_clock":r.clock(),"language":lang.t("en","ru")})
                .to_string();
                net::ask(ctx, &self.inbox, self.selected.clone(), body);
            }
        }
        let pending = self.tab == Tab::Analyst && self.chat.iter().any(Message::pending);
        if refresh_chat || (pending && ctx.input(|i| i.time) >= self.next_poll) {
            self.load_chat(ctx);
        }
        if pending {
            ctx.request_repaint_after(Duration::from_millis(400));
        }
    }
}

impl Drop for Reports {
    fn drop(&mut self) {
        if let Some(window) = web_sys::window() {
            window.set_onhashchange(None);
        }
    }
}
