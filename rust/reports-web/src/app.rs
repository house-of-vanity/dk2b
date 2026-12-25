use crate::{net, review::Review, view};
use dk2b_report_types::AnalystSettings;
use dk2b_report_types::{Cursor, PeerObservation, Report};
use egui::{Color32, Context, RichText, TextureHandle, Ui};
use serde::Deserialize;
use serde_json::json;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};
use wasm_bindgen::{JsCast, closure::Closure};

pub const MINT: Color32 = Color32::from_rgb(116, 223, 190);
pub const MUTED: Color32 = Color32::from_rgb(156, 177, 191);
pub const PANEL: Color32 = dota_review::theme::SURFACE;

pub use dk2b_locales::Language as Lang;

#[derive(Deserialize)]
pub struct Entry {
    pub id: String,
    #[serde(default = "crate::plugins::legacy_id")]
    pub game_id: String,
    pub hero: String,
    pub comment: String,
    #[serde(default)]
    pub nickname: Option<String>,
    pub requested_clock: Option<f64>,
    #[serde(default)]
    pub created_ms: i64,
    #[serde(default)]
    pub received_ms: i64,
    #[serde(default)]
    pub match_id: String,
    #[serde(default = "ready_status")]
    pub status: String,
    #[serde(default)]
    pub error: Option<String>,
}
fn ready_status() -> String {
    "ready".into()
}
impl Entry {
    pub fn ready(&self) -> bool {
        self.status == "ready"
    }
    pub fn processing(&self) -> bool {
        matches!(self.status.as_str(), "queued" | "processing")
    }
    pub fn deletable(&self) -> bool {
        self.ready() || self.status == "failed"
    }
}
pub(crate) use crate::report_filter::game_label;

fn matches_filter(entry: &Entry, search: &str, game: &str, reporter: Option<&str>) -> bool {
    crate::report_filter::matches_filter(crate::report_filter::Fields {
        nickname: entry.nickname.as_deref(), hero: &entry.hero, game: &entry.game_id,
        comment: &entry.comment, match_id: &entry.match_id,
    }, search, game, reporter)
}
fn compact_filter_label(label:&str, limit:usize)->String {
    if label.chars().count()>limit {
        label.chars().take(limit.saturating_sub(1)).collect::<String>()+"…"
    } else {label.to_owned()}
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
#[derive(Deserialize)]
pub struct ServerStatus {
    pub endpoint_id: String,
}
impl ServerStatus {
    fn valid(&self) -> bool {
        self.endpoint_id.len() == 64 && self.endpoint_id.bytes().all(|b| b.is_ascii_hexdigit())
    }
}
pub enum Event {
    Status(Result<ServerStatus, String>),
    List(u64, Result<Vec<Entry>, String>),
    Detail(String, Result<Box<Report>, String>),
    Frame(String, Cursor, Result<Frame, String>),
    Chat(String, Result<Vec<Message>, String>),
    Sent(String, Result<(), String>),
    Icon(String, Option<egui::ColorImage>),
    Terrain(Option<egui::ColorImage>),
    ReviewIndex(String, Result<serde_json::Value, String>),
    Reference(String, Result<HashMap<String, serde_json::Value>, String>),
    Defaults(Result<AnalystSettings, String>),
    Deleted(Vec<String>, Result<(), String>),
}
pub type Inbox = Rc<RefCell<Vec<Event>>>;

pub struct Icons {
    entries: HashMap<String, Option<TextureHandle>>,
    pub inbox: Inbox,
    pub catalog: Rc<crate::entities::Catalog>,
    pub terrain: Option<TextureHandle>,
    pub terrain_requested: bool,
    pub terrain_retry_at: f64,
    pub paragraphs: HashMap<u64, (String, std::sync::Arc<crate::chat_layout::MessageLayout>)>,
}
impl Default for Icons {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            inbox: Default::default(),
            terrain: None,
            terrain_requested: false,
            terrain_retry_at: 0.,
            catalog: Rc::new(crate::entities::Catalog::from_datasets(HashMap::new())),
            paragraphs: HashMap::new(),
        }
    }
}
impl Icons {
    pub fn get(&mut self, ctx: &Context, kind: &str, key: &str) -> Option<TextureHandle> {
        let path = format!("{kind}/{key}");
        if crate::assets::valid(kind, key) && !self.entries.contains_key(&path) {
            self.entries.insert(path.clone(), None);
            net::icon(ctx, &self.inbox, kind, key);
        }
        self.entries.get(&path).and_then(Clone::clone)
    }
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        inbox: &Inbox,
        kind: &str,
        key: &str,
        size: egui::Vec2,
        label: &str,
    ) {
        self.inbox = inbox.clone();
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
        let catalog = self.catalog.clone();
        response.on_hover_ui(|ui| {
            crate::entity_tooltip::show(
                ui,
                self,
                &catalog,
                &crate::entities::Entity {
                    kind: kind.into(),
                    name: key.into(),
                },
            );
            ui.weak(label);
        });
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
    search: String,
    game_filter: String,
    reporter_filter: Option<String>,
    list_loading: bool,
    list_initialized: bool,
    server_id: Option<String>,
    server_id_error: Option<String>,
    server_id_copied_until: f64,
    list_generation: u64,
    next_list_poll: f64,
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
    settings_open: bool,
    ai: AnalystSettings,
    ai_edit: AnalystSettings,
    defaults: Option<AnalystSettings>,
    settings_notice: Option<f64>,
    reference_error: Option<String>,
    checked: HashSet<String>,
    deleting: bool,
    confirm_delete: bool,
    delete_notice: Option<f64>,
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
        ctx.set_visuals(egui::Visuals::dark());
        let mut fonts = egui::FontDefinitions::default();
        crate::phosphor::install(&mut fonts);
        crate::i18n::fonts::append(&mut fonts);
        dota_review::theme::add_display_font(&mut fonts);
        crate::plugins::append_fonts(&mut fonts);
        ctx.set_fonts(fonts);
        ctx.style_mut(dota_review::theme::theme);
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
            search: String::new(),
            game_filter: String::new(),
            reporter_filter: None,
            list_loading: false,
            list_initialized: false,
            server_id: None,
            server_id_error: None,
            server_id_copied_until: 0.,
            list_generation: 0,
            next_list_poll: 0.,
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
            settings_open: false,
            ai_edit: Default::default(),
            ai: window
                .local_storage()
                .ok()
                .flatten()
                .and_then(|s| s.get_item("dk2b-report-ai").ok().flatten())
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default(),
            defaults: None,
            settings_notice: None,
            reference_error: None,
            checked: HashSet::new(),
            deleting: false,
            confirm_delete: false,
            delete_notice: None,
            lang: Lang::from_tag(&preferred),
        };
        app.list(ctx);
        net::get(ctx, &app.inbox, "/api/status".into(), Event::Status);
        net::get(ctx, &app.inbox, "/api/ai/defaults".into(), Event::Defaults);

        app.sync_hash(ctx);
        app
    }

    fn list(&mut self, ctx: &Context) {
        if self.list_loading || self.deleting {
            return;
        }
        self.list_loading = true;
        let generation = self.list_generation;
        self.next_list_poll = ctx.input(|i| i.time) + 3.;
        net::get(ctx, &self.inbox, "/api/reports".into(), move |r| {
            Event::List(generation, r)
        });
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
        let _ = self
            .surface
            .set_attribute("aria-label", self.lang.text("Match reports"));
        if let Some(d) = web_sys::window().and_then(|w| w.document()) {
            d.set_title(self.lang.text("dk2b · Reports"));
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
        self.icons.catalog = Rc::new(crate::entities::Catalog::from_datasets(HashMap::new()));
        self.icons.paragraphs.clear();
        self.reference_error = None;
        let pending = self
            .entries
            .iter()
            .any(|entry| entry.id == id && !entry.ready());
        self.detail_loading = !id.is_empty() && !pending;
        // A deep link may point to a newly accepted archive. Wait for the first
        // listing rather than requesting data that the worker has not produced.
        if self.detail_loading && self.list_initialized {
            let reference_id = id.clone();
            net::get(
                ctx,
                &self.inbox,
                format!("/api/reference?report={id}"),
                move |r| Event::Reference(reference_id, r),
            );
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
                Event::Status(result) => match result {
                    Ok(status) if status.valid() => {
                        self.server_id = Some(status.endpoint_id);
                        self.server_id_error = None;
                    }
                    Ok(_) => {
                        self.server_id_error = Some("Invalid server ID".into());
                    }
                    Err(e) => self.server_id_error = Some(e),
                },
                Event::Deleted(ids, result) => {
                    self.deleting = false;
                    match result {
                        Ok(()) => {
                            self.entries.retain(|entry| !ids.contains(&entry.id));
                            self.checked.retain(|id| !ids.contains(id));
                            if ids.contains(&self.selected) {
                                self.navigate(ctx, String::new());
                            }
                            self.delete_notice = Some(ctx.input(|i| i.time) + 3.);
                        }
                        Err(e) => self.list_error = Some(e),
                    }
                }
                Event::Reference(id, result)
                    if id == self.selected
                        && !self.entries.iter().any(|e| e.id == id && !e.ready()) =>
                {
                    match result {
                        Ok(data) if !data.is_empty() => {
                            self.icons.paragraphs.clear();
                            self.icons.catalog =
                                Rc::new(crate::entities::Catalog::from_datasets(data));
                            self.reference_error = None;
                        }
                        _ => self.reference_error = Some("Reference data unavailable".into()),
                    }
                }
                Event::Defaults(result) => match result {
                    Ok(defaults) => self.defaults = Some(defaults),
                    Err(e) => self.chat_error = Some(e),
                },
                Event::List(generation, result) if generation == self.list_generation => {
                    self.list_loading = false;
                    let first = !self.list_initialized;
                    self.list_initialized = true;
                    match result {
                        Ok(v) => {
                            let was_pending = self
                                .entries
                                .iter()
                                .any(|e| e.id == self.selected && !e.ready());
                            let now_pending = v.iter().any(|e| e.id == self.selected && !e.ready());
                            self.checked
                                .retain(|id| v.iter().any(|e| &e.id == id && e.deletable()));
                            self.entries = v;
                            self.list_error = None;
                            self.next_list_poll = ctx.input(|i| i.time)
                                + if self.entries.iter().any(Entry::processing) {
                                    1.
                                } else {
                                    3.
                                };
                            if now_pending {
                                self.detail_loading = false;
                                self.detail_error = None;
                                self.detail = None;
                            } else if !self.selected.is_empty() && (first || was_pending) {
                                self.open(ctx, self.selected.clone());
                            }
                        }
                        Err(e) => {
                            self.list_error = Some(e);
                            if first && !self.selected.is_empty() {
                                self.open(ctx, self.selected.clone());
                            }
                        }
                    }
                }
                Event::Detail(id, result)
                    if self.selected == id
                        && !self.entries.iter().any(|e| e.id == id && !e.ready()) =>
                {
                    self.detail_loading = false;
                    match result.and_then(|report| Review::new(*report)) {
                        Ok(review) => {
                            self.detail = Some(review);
                            let report_id = id.clone();
                            net::get(
                                ctx,
                                &self.inbox,
                                format!("/api/reports/{id}/review"),
                                move |r| Event::ReviewIndex(report_id, r),
                            );
                        }
                        Err(e) => self.detail_error = Some(e),
                    }
                }
                Event::ReviewIndex(id, result) if self.selected == id => {
                    if let Some(review) = self.detail.as_mut() {
                        match result.and_then(|index| crate::plugins::accept_index(review, index)) {
                            Ok(()) => review.index_error = None,
                            Err(e) => review.index_error = Some(e),
                        }
                    }
                }
                Event::Terrain(image) => {
                    self.icons.terrain = image
                        .map(|i| ctx.load_texture("dota-terrain", i, egui::TextureOptions::LINEAR));
                    if self.icons.terrain.is_none() {
                        self.icons.terrain_requested = false;
                        self.icons.terrain_retry_at = ctx.input(|i| i.time) + 60.;
                        ctx.request_repaint_after(Duration::from_secs(60));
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
                            Ok(value) => review.accept_frame(cursor, value),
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
        let now = ctx.input(|i| i.time);
        if now >= self.next_list_poll {
            self.list(ctx);
        }
        ctx.request_repaint_after(Duration::from_secs_f64(
            if self.list_loading || self.deleting {
                1.
            } else {
                (self.next_list_poll - now).max(0.1)
            },
        ));
        let lang = self.lang;
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("reference-language"), lang));
        self.icons.inbox = self.inbox.clone();
        self.settings(ctx);
        self.delete_confirmation(ctx);
        let wide = ctx.content_rect().width() >= 780.;
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Buddy")
                        .font(dota_review::theme::display(24.))
                        .color(dota_review::theme::GOLD),
                )
                .on_hover_text(concat!("Report Server ", env!("CARGO_PKG_VERSION")));
                ui.separator();
                if !wide && !self.selected.is_empty() {
                    if ui.button(lang.text("‹ Reports")).clicked() {
                        self.navigate(ctx, String::new());
                    }
                } else {
                    ui.label(RichText::new(lang.text("Match reports")).strong());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(lang.text("Settings")).clicked() {
                        self.settings_open = !self.settings_open;
                        if self.settings_open {
                            self.ai_edit = self.ai.clone();
                        }
                    }
                    egui::ComboBox::from_id_salt("report_language")
                        .selected_text(lang.locale().name)
                        .show_ui(ui, |ui| {
                            for locale in dk2b_locales::LOCALES {
                                if ui
                                    .selectable_label(lang == locale.language(), locale.name)
                                    .clicked()
                                {
                                    self.lang = locale.language();
                                    if let Some(store) = web_sys::window()
                                        .and_then(|w| w.local_storage().ok().flatten())
                                    {
                                        let _ = store
                                            .set_item("dk2b-report-language", self.lang.code());
                                    }
                                }
                            }
                        });
                    self.server_id_control(ui, false);
                });
            });
            ui.add_space(3.);
        });
        let mut selected = None;
        let mut reload_list = false;
        let mut list = |ui: &mut Ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("{}   {}", lang.text("Reports"), self.entries.len()))
                        .strong(),
                );
                if ui
                    .add_enabled(
                        !self.list_loading,
                        egui::Button::new(crate::phosphor::glyph("arrow-clockwise")),
                    )
                    .on_hover_text(lang.text("Refresh reports"))
                    .clicked()
                {
                    reload_list = true
                }
            });
            ui.separator();
            let search_changed = ui
                .add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text(lang.text("Search reports"))
                        .desired_width(f32::INFINITY),
                )
                .changed();
            let old_game = self.game_filter.clone();
            let old_reporter = self.reporter_filter.clone();
            let mut games: Vec<_> = self.entries.iter().map(|e| e.game_id.as_str()).collect();
            games.sort_unstable();
            games.dedup();
            let reporters=crate::report_filter::reporters(self.entries.iter().map(|e|e.nickname.as_deref()));
            if !self.game_filter.is_empty() && !games.contains(&self.game_filter.as_str()) {
                self.game_filter.clear();
            }
            if self.reporter_filter.as_ref().is_some_and(|r|!reporters.contains_key(r)) {
                self.reporter_filter=None;
            }
            ui.horizontal(|ui|{
                let width=((ui.available_width()-ui.spacing().item_spacing.x)/2.).max(50.);
                let limit=(width/7.).floor().max(5.) as usize;
                let game_selected=if self.game_filter.is_empty(){lang.text("All games")}else{game_label(&self.game_filter)};
                egui::ComboBox::from_id_salt("report_game_filter")
                    .selected_text(compact_filter_label(game_selected,limit))
                    .width(width)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.game_filter,String::new(),lang.text("All games"));
                        for game in games {ui.selectable_value(&mut self.game_filter,game.to_owned(),game_label(game));}
                    }).response.on_hover_text(lang.text("Filter by game"));
                let name=self.reporter_filter.as_ref().and_then(|r|reporters.get(r));
                let selected_name=match name {
                    Some(s) if s.is_empty()=>lang.text("Unknown reporter"),
                    Some(s)=>s.as_str(),
                    None=>lang.text("All reporters"),
                };
                egui::ComboBox::from_id_salt("report_reporter_filter")
                    .selected_text(compact_filter_label(selected_name,limit))
                    .width(width)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.reporter_filter,None,lang.text("All reporters"));
                        for (key,name) in &reporters {
                            ui.selectable_value(&mut self.reporter_filter,Some(key.clone()),if name.is_empty(){lang.text("Unknown reporter")}else{name});
                        }
                    }).response.on_hover_text(format!("{}: {}",lang.text("Filter by reporter"),selected_name));
            });
            if search_changed || old_game != self.game_filter || old_reporter != self.reporter_filter {
                // Clear bulk selection when the visible scope changes, preventing deletion of hidden matches.
                self.checked.clear();
                self.confirm_delete = false;
            }
            let visible: Vec<usize> = self
                .entries
                .iter()
                .enumerate()
                .filter_map(|(idx, e)| {
                    matches_filter(e, &self.search, &self.game_filter, self.reporter_filter.as_deref()).then_some(idx)
                })
                .collect();
            let visible_count = visible.len();
            ui.weak(format!("{visible_count} / {}", self.entries.len()));
            ui.add_enabled_ui(!self.deleting, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let mut eligible = visible
                        .iter()
                        .copied()
                        .filter(|&idx| self.entries[idx].deletable())
                        .peekable();
                    let has_eligible = eligible.peek().is_some();
                    let mut all = has_eligible
                        && eligible
                            .clone()
                            .all(|idx| self.checked.contains(&self.entries[idx].id));
                    if ui
                        .add_enabled(
                            has_eligible,
                            egui::Checkbox::new(&mut all, lang.text("All")),
                        )
                        .changed()
                    {
                        self.confirm_delete = false;
                        self.checked = if all {
                            eligible.map(|idx| self.entries[idx].id.clone()).collect()
                        } else {
                            HashSet::new()
                        };
                    }
                    if ui
                        .add_enabled(
                            !self.checked.is_empty(),
                            egui::Button::new(format!(
                                "{} ({})",
                                lang.text("Delete"),
                                self.checked.len()
                            )),
                        )
                        .clicked()
                    {
                        self.confirm_delete = true;
                    }
                });
            });
            ui.allocate_ui(egui::vec2(ui.available_width(), 18.), |ui| {
                if self.deleting {
                    ui.weak(lang.text("Deleting…"));
                }
            });
            if let Some(e) = &self.list_error {
                ui.colored_label(Color32::LIGHT_RED, dk2b_locales::diagnostic(lang, e));
            }
            if self.list_loading && self.entries.is_empty() {
                view::skeleton(ui, lang.text("Loading reports…"), 4);
            } else if self.entries.is_empty() && self.list_error.is_none() {
                ui.weak(lang.text("No reports yet"));
            } else if visible.is_empty() && self.list_error.is_none() {
                ui.weak(lang.text("No matching reports"));
            }
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, 53., visible.len(), |ui, range| {
                    for index in range {
                        let item = &self.entries[visible[index]];
                        ui.push_id(&item.id, |ui| {
                            ui.horizontal(|ui| {
                                let mut checked = self.checked.contains(&item.id);
                                if ui
                                    .add_enabled(
                                        !self.deleting && item.deletable(),
                                        egui::Checkbox::without_text(&mut checked),
                                    )
                                    .changed()
                                {
                                    self.confirm_delete = false;
                                    if checked {
                                        self.checked.insert(item.id.clone());
                                    } else {
                                        self.checked.remove(&item.id);
                                    }
                                }
                                if view::row(
                                    ui,
                                    item,
                                    item.id == self.selected,
                                    &mut self.icons,
                                    &self.inbox,
                                    lang,
                                ) {
                                    selected = Some(item.id.clone());
                                }
                            });
                        });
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
            if let Some(entry) = self
                .entries
                .iter()
                .find(|e| e.id == self.selected && !e.ready())
            {
                let description = format!(
                    "{} | {} | {}",
                    entry.nickname.as_deref().unwrap_or(""),
                    crate::review::entity_name(&entry.hero),
                    view::status_label(entry, lang)
                );
                let _ = self.surface.set_attribute("aria-label", &description);
                view::pending_report(ui, entry, lang, &mut self.icons, &self.inbox);
                return;
            }
            if self.detail_loading {
                view::loading_card(ui, Some(lang.text("Loading match…")));
                return;
            }
            if let Some(err) = &self.detail_error {
                ui.colored_label(Color32::LIGHT_RED, dk2b_locales::diagnostic(lang, err));
                if ui.button(lang.text("Retry")).clicked() {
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
                    ui.centered_and_justified(|ui| ui.weak(lang.text("Select a report")));
                }
                return;
            };
            if crate::plugins::full_view(&detail.report.game_id) {
                crate::plugins::snapshot(ui, detail, lang, &mut self.icons, &self.inbox);
                return;
            }
            crate::plugins::header(ui, detail, lang, &mut self.icons, &self.inbox);
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Match, lang.text("Snapshot"));
                if ui
                    .selectable_value(&mut self.tab, Tab::Analyst, lang.text("Analyst chat"))
                    .clicked()
                {
                    refresh_chat = true;
                }
                if detail.report.chat.is_some() {
                    ui.selectable_value(&mut self.tab, Tab::Player, lang.text("Player AI chat"));
                }
            });
            ui.separator();
            match self.tab {
                Tab::Match => {
                    crate::plugins::snapshot(ui, detail, lang, &mut self.icons, &self.inbox)
                }
                Tab::Player => view::player_chat(ui, detail, lang, &mut self.icons, &self.inbox),
                Tab::Analyst => {
                    if let Some(e) = &self.chat_error {
                        ui.colored_label(Color32::LIGHT_RED, e);
                        if ui.small_button(lang.text("Refresh conversation")).clicked() {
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
                        &mut self.icons,
                        &self.inbox,
                    );
                }
            }
        });
        if reopen {
            self.open(ctx, self.selected.clone());
        }
        if let Some(r) = self.detail.as_mut() {
            if r.needs_frame() {
                self.detail_error = None;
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
                        lang.text("Packet"),
                        r.displayed_cursor().packet_id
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
                    "requested_clock":r.clock(),"language":lang.code(),"ai":self.ai})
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

impl Reports {
    fn server_id_control(&mut self, ui: &mut Ui, full: bool) {
        let lang = self.lang;
        let time = ui.input(|i| i.time);
        if let Some(id) = self.server_id.as_ref() {
            let copied = time < self.server_id_copied_until;
            let label = if copied {
                format!(
                    "{} {}",
                    crate::phosphor::glyph("check"),
                    lang.text("Copied")
                )
            } else if full {
                format!(
                    "{} {}",
                    crate::phosphor::glyph("copy"),
                    lang.text("Copy server ID")
                )
            } else {
                format!(
                    "{} ID {}…{}",
                    crate::phosphor::glyph("copy"),
                    &id[..8],
                    &id[id.len() - 4..]
                )
            };
            if full {
                ui.label(RichText::new(lang.text("Server ID")).strong());
                ui.add(
                    egui::TextEdit::multiline(&mut id.as_str())
                        .font(egui::TextStyle::Monospace)
                        .desired_rows(2)
                        .desired_width(ui.available_width())
                        .interactive(true),
                );
            }
            if ui
                .add(
                    egui::Button::new(RichText::new(label).size(12.).color(if copied {
                        MINT
                    } else {
                        dota_review::theme::GOLD
                    }))
                    .frame(false),
                )
                .on_hover_text(format!("{}\n{id}", lang.text("Copy server ID")))
                .clicked()
            {
                ui.ctx().copy_text(id.clone());
                self.server_id_copied_until = time + 2.;
                ui.ctx().request_repaint_after(Duration::from_secs(2));
            }
        } else {
            let label = if self.server_id_error.is_some() {
                "Server ID unavailable"
            } else {
                "Server ID…"
            };
            if ui.small_button(lang.text(label)).clicked() {
                self.server_id_error = None;
                net::get(ui.ctx(), &self.inbox, "/api/status".into(), Event::Status);
            }
        }
    }
}
impl Reports {
    fn settings(&mut self, ctx: &Context) {
        let lang = self.lang;
        let mut open = self.settings_open;
        let mut saved = false;
        egui::Window::new(lang.text("Analyst settings"))
            .id(egui::Id::new("ai_settings")).open(&mut open)
            .default_width(370.).max_width((ctx.content_rect().width() - 32.).max(120.))
            .resizable(false).collapsible(false).show(ctx, |ui| {
                ui.set_max_width((ctx.content_rect().width() - 64.).clamp(120., 370.));
                self.server_id_control(ui,true);
                ui.separator();
                ui.label(lang.text("Provider"));
                let previous = self.ai_edit.provider.clone();
                egui::ComboBox::from_id_salt("ai_provider").width(ui.available_width())
                    .selected_text(provider_label(&self.ai_edit.provider, lang)).show_ui(ui, |ui| {
                        for key in ["", "openai", "codex", "claude"] {
                            ui.selectable_value(&mut self.ai_edit.provider, key.into(), provider_label(key, lang));
                        }
                    });
                if previous != self.ai_edit.provider {
                    self.ai_edit.model.clear(); self.ai_edit.base_url.clear(); self.ai_edit.api_key.clear();
                }
                if self.ai_edit.provider.is_empty() {
                    if let Some(defaults) = &self.defaults {
                        ui.weak(format!("{} · {}", provider_label(&defaults.provider, lang), defaults.model));
                    }
                } else {
                    ui.label(lang.text("Model (empty = provider default)"));
                    ui.add(egui::TextEdit::singleline(&mut self.ai_edit.model).desired_width(f32::INFINITY).char_limit(200));
                    if self.ai_edit.provider == "openai" {
                        ui.label(lang.text("API base URL (empty = receiver setting)"));
                        ui.add(egui::TextEdit::singleline(&mut self.ai_edit.base_url).desired_width(f32::INFINITY).char_limit(2048)
                            .hint_text("http://127.0.0.1:1234/v1"));
                        ui.label(lang.text("API key"));
                        ui.add(egui::TextEdit::singleline(&mut self.ai_edit.api_key).password(true).desired_width(f32::INFINITY).char_limit(8192));
                        ui.small(lang.text("The key stays in this tab's memory and is sent only to the receiver for analysis."));
                    } else {
                        ui.small(lang.text("Runs the same CLI as the desktop agent, on the receiver. Its CLI must be installed and signed in there."));
                    }
                }
                ui.separator();
                if self.reference_error.is_some() {
                    ui.weak(lang.text("Reference data unavailable"));
                    if ui.button(lang.text("Reload reference")).clicked() {
                        let id=self.selected.clone();
                        net::get(ctx,&self.inbox,format!("/api/reference?report={id}"),move |r|Event::Reference(id,r));
                    }
                }
                if ui.button(lang.text("Save settings")).clicked() {
                    self.ai = self.ai_edit.clone();
                    let mut stored = self.ai.clone(); stored.api_key.clear();
                    if let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
                        let _ = storage.set_item("dk2b-report-ai", &serde_json::to_string(&stored).unwrap_or_default());
                    }
                    self.settings_notice = Some(ctx.input(|i| i.time) + 3.);
                    saved = true;
                }
            });
        self.settings_open = open && !saved;
        if self
            .settings_notice
            .is_some_and(|until| ctx.input(|i| i.time) < until)
        {
            egui::Area::new(egui::Id::new("settings_toast"))
                .anchor(egui::Align2::RIGHT_BOTTOM, [-16., -16.])
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.colored_label(MINT, lang.text("Settings saved"));
                    });
                });
            ctx.request_repaint_after(Duration::from_secs(3));
        }
    }
}
fn provider_label(key: &str, lang: Lang) -> &'static str {
    match key {
        "openai" => lang.text("OpenAI-compatible API"),
        "codex" => "Codex CLI",
        "claude" => "Claude CLI",
        _ => lang.text("Receiver default"),
    }
}

impl Reports {
    fn delete_confirmation(&mut self, ctx: &Context) {
        let lang = self.lang;
        let mut open = self.confirm_delete;
        egui::Window::new(lang.text("Delete selected reports?"))
            .id(egui::Id::new("delete_reports"))
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .max_width((ctx.content_rect().width() - 40.).max(120.))
            .show(ctx, |ui| {
                ui.label(format!(
                    "{}: {}",
                    lang.text("Selected reports"),
                    self.checked.len()
                ));
                ui.label(
                    lang.text("The recording and conversations will be deleted from the receiver."),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            !self.checked.is_empty() && !self.deleting,
                            egui::Button::new(lang.text("Delete permanently")),
                        )
                        .clicked()
                    {
                        self.deleting = true;
                        self.list_generation = self.list_generation.wrapping_add(1);
                        self.list_loading = false;
                        self.list_error = None;
                        net::delete(ctx, &self.inbox, self.checked.iter().cloned().collect());
                        self.confirm_delete = false;
                    }
                    if ui.button(lang.text("Cancel")).clicked() {
                        self.confirm_delete = false;
                    }
                });
            });
        self.confirm_delete &= open;
        if self
            .delete_notice
            .is_some_and(|until| ctx.input(|i| i.time) < until)
        {
            egui::Area::new(egui::Id::new("delete_toast"))
                .anchor(egui::Align2::RIGHT_BOTTOM, [-16., -16.])
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.colored_label(MINT, lang.text("Reports deleted"));
                    });
                });
            ctx.request_repaint_after(Duration::from_secs(3));
        }
    }
}

impl dota_review::icons::Icons for Icons {
    fn get(&mut self, ctx: &egui::Context, kind: &str, name: &str) -> Option<TextureHandle> {
        self.get(ctx, kind, name)
    }
}
pub struct ReviewCatalog<'a> {
    pub catalog: Rc<crate::entities::Catalog>,
    pub reference: Option<&'a serde_json::Value>,
    pub icons: RefCell<Icons>,
}
impl Icons {
    pub fn review_catalog<'a>(
        &self,
        reference: Option<&'a serde_json::Value>,
    ) -> ReviewCatalog<'a> {
        ReviewCatalog {
            catalog: self.catalog.clone(),
            reference,
            icons: RefCell::new(Icons {
                entries: self.entries.clone(),
                inbox: self.inbox.clone(),
                catalog: self.catalog.clone(),
                ..Default::default()
            }),
        }
    }
    pub fn terrain(
        &mut self,
        ctx: &Context,
        raw: &serde_json::Value,
    ) -> Option<dota_review::review_map::MapBackground> {
        if !dota_review::review_map::standard_map(raw) {
            return None;
        }
        if !self.terrain_requested && ctx.input(|i| i.time) >= self.terrain_retry_at {
            self.terrain_requested = true;
            net::terrain(ctx, &self.inbox);
        }
        dota_review::review_map::background(self.terrain.as_ref()?.id(), raw)
    }
}
impl dota_review::icons::Catalog for ReviewCatalog<'_> {
    fn definition(&self, kind: &str, name: &str) -> Option<serde_json::Value> {
        self.catalog
            .definition(&crate::entities::Entity {
                kind: kind.into(),
                name: name.into(),
            })
            .cloned()
    }
    fn attach_tooltip(
        &self,
        response: &egui::Response,
        _: egui::Rect,
        kind: &str,
        name: &str,
        status: Option<(String, Color32)>,
    ) -> bool {
        response.clone().on_hover_ui(|ui| {
            if let Some((text, color)) = status {
                ui.colored_label(color, text);
            }
            crate::entity_tooltip::show(
                ui,
                &mut self.icons.borrow_mut(),
                &self.catalog,
                &crate::entities::Entity {
                    kind: kind.into(),
                    name: name.into(),
                },
            );
        });
        response.hovered()
    }
    fn attach_hero_tooltip(
        &self,
        response: &egui::Response,
        _: egui::Rect,
        name: &str,
        snapshot: &serde_json::Value,
    ) -> bool {
        response.clone().on_hover_ui(|ui| {
            let pinned = self
                .reference
                .filter(|r| {
                    r["verified"] == true
                        && r["version"] == snapshot["dk2b_game_version"]
                        && self
                            .catalog
                            .definition(&crate::entities::Entity {
                                kind: "heroes".into(),
                                name: name.into(),
                            })
                            .is_some()
                })
                .map(|r| (&r["items"], &r["abilities"]));
            let stats =
                crate::entity_tooltip::HeroStats::from_snapshot(snapshot, &self.catalog, pinned);
            crate::entity_tooltip::show_hero_snapshot(
                ui,
                &mut self.icons.borrow_mut(),
                &self.catalog,
                &crate::entities::Entity {
                    kind: "heroes".into(),
                    name: name.into(),
                },
                &stats,
            );
        });
        response.hovered()
    }
}
