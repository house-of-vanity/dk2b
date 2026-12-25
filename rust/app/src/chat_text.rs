//! Cached paragraph layout with inline icons; no per-word widgets or per-frame matching.
use crate::{
    entities::{Catalog, Entity},
    icons::Icons,
};
use eframe::egui;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    hash::{Hash, Hasher},
    path::PathBuf,
    sync::{
        Arc, RwLock,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};
pub(crate) const EMPHASIS_FAMILY: &str = "entity_emphasis";
struct Cached {
    source: String,
    paragraph: crate::chat_layout::MessageLayout,
}
#[derive(Default)]
struct Cache {
    entries: HashMap<u64, Arc<Cached>>,
    order: VecDeque<u64>,
    bytes: usize,
}
#[derive(Clone)]
struct ActiveCard {
    owner: egui::Id,
    layer: egui::LayerId,
    entity: Entity,
    anchor: egui::Rect,
    popup: Option<egui::Rect>,
    seen_pass: u64,
    source_hovered: bool,
    last_inside: f64,
    status: Option<(String, egui::Color32)>,
    effect: bool,
    hero_stats: Option<crate::entity_tooltip::HeroStats>,
}
pub struct ChatText {
    active: RefCell<HashMap<egui::ViewportId, ActiveCard>>,
    catalog: Arc<RwLock<Catalog>>,
    revision: Arc<AtomicU64>,
    knowledge_dir: PathBuf,
    hero_reference: RefCell<
        Option<(
            dk2b_dota_assets::reference::GameVersion,
            Option<dk2b_dota_assets::reference::Bundle>,
            std::time::Instant,
        )>,
    >,
    cache: RefCell<Cache>,
    _stop: mpsc::Sender<()>,
}
impl ChatText {
    pub fn new(directory: PathBuf) -> Self {
        let catalog = Arc::new(RwLock::new(Catalog::load(std::path::Path::new(""))));
        let revision = Arc::new(AtomicU64::new(0));
        let shared = catalog.clone();
        let generation = revision.clone();
        let (stop, rx) = mpsc::channel();
        let knowledge_dir = directory.clone();
        std::thread::spawn(move || {
            let mut last = None;
            loop {
                let fingerprint: Vec<_> = ["heroes", "items", "abilities", "hero_abilities"]
                    .iter()
                    .map(|name| {
                        std::fs::metadata(directory.join(format!("{name}.json")))
                            .ok()
                            .map(|m| (m.len(), m.modified().ok()))
                    })
                    .collect();
                if last.as_ref() != Some(&fingerprint) {
                    let next = Catalog::load(&directory);
                    if let Ok(mut catalog) = shared.write() {
                        *catalog = next;
                        generation.fetch_add(1, Ordering::Relaxed);
                    }
                    last = Some(fingerprint);
                }
                if rx
                    .recv_timeout(Duration::from_secs(2))
                    .is_err_and(|e| e == mpsc::RecvTimeoutError::Disconnected)
                {
                    break;
                }
            }
        });
        Self {
            active: RefCell::default(),
            catalog,
            revision,
            knowledge_dir,
            hero_reference: RefCell::default(),
            cache: RefCell::new(Cache::default()),
            _stop: stop,
        }
    }
    fn layout(&self, ui: &egui::Ui, text: &str) -> Arc<Cached> {
        let font = egui::TextStyle::Body.resolve(ui.style());
        let emphasis_family = egui::FontFamily::Name(EMPHASIS_FAMILY.into());
        let emphasis_font =
            if ui.fonts(|fonts| fonts.definitions().families.contains_key(&emphasis_family)) {
                egui::FontId::new(font.size, emphasis_family)
            } else {
                font.clone()
            };
        let width = ui.available_width().max(1.0);
        let normal = egui::TextFormat {
            font_id: font,
            color: ui.visuals().text_color(),
            ..Default::default()
        };
        let strong = egui::TextFormat {
            font_id: emphasis_font,
            color: ui.visuals().strong_text_color(),
            ..Default::default()
        };
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut hash);
        width.to_bits().hash(&mut hash);
        normal.hash(&mut hash);
        strong.hash(&mut hash);
        ui.ctx().pixels_per_point().to_bits().hash(&mut hash);
        self.revision.load(Ordering::Relaxed).hash(&mut hash);
        let key = hash.finish();
        if let Some(cached) = self.cache.borrow().entries.get(&key)
            && cached.source == text
        {
            return cached.clone();
        }
        let catalog = self.catalog.read().ok();
        let paragraph = crate::chat_layout::MessageLayout::new(
            ui,
            text,
            catalog.as_deref(),
            width,
            normal,
            strong,
        );
        let cached = Arc::new(Cached {
            source: text.into(),
            paragraph,
        });
        let mut cache = self.cache.borrow_mut();
        while cache.entries.len() >= 256 || cache.bytes + text.len() > 16 * 1024 * 1024 {
            let Some(old) = cache.order.pop_front() else {
                break;
            };
            if let Some(value) = cache.entries.remove(&old) {
                cache.bytes = cache.bytes.saturating_sub(value.source.len());
            }
        }
        cache.bytes += text.len();
        cache.order.push_back(key);
        cache.entries.insert(key, cached.clone());
        cached
    }
    pub(crate) fn shared_catalog(&self) -> Arc<RwLock<Catalog>> {
        self.catalog.clone()
    }
    pub fn purchase_progress(
        &self,
        raw: &serde_json::Value,
        name: &str,
    ) -> crate::purchase_progress::Progress {
        self.catalog
            .read()
            .map(|c| crate::purchase_progress::calculate(raw, name, &c))
            .unwrap_or_default()
    }
    pub fn with_definition<T>(
        &self,
        kind: &str,
        name: &str,
        f: impl FnOnce(Option<&serde_json::Value>) -> T,
    ) -> T {
        let entity = Entity {
            kind: kind.into(),
            name: name.into(),
        };
        let catalog = self.catalog.read().ok();
        f(catalog.as_ref().and_then(|c| c.definition(&entity)))
    }
    pub fn attach_tooltip(
        &self,
        response: &egui::Response,
        painted: egui::Rect,
        kind: &str,
        name: &str,
        status: Option<(String, egui::Color32)>,
    ) -> bool {
        let ctx = &response.ctx;
        let visible = painted.intersect(response.interact_rect);
        if !visible.is_positive() {
            return false;
        }
        let viewport = ctx.viewport_id();
        let pass = ctx.cumulative_pass_nr();
        // Hit-test this pass's visible cell. Widget hover flags can still refer
        // to its position before scrolling, resizing or streaming a reply.
        let transform = ctx.layer_transform_to_global(response.layer_id);
        let anchor = transform.map_or(visible, |t| t * visible);
        let current_pointer = ctx.pointer_hover_pos().is_some_and(|p| anchor.contains(p));
        // A fitted child layer is not an egui Area; layer_id_at returns its
        // parent. Trust the widget hit-test on this layer, while still testing
        // the current painted bounds to reject stale hits after resize.
        let hovered = response.enabled()
            && current_pointer
            && (ctx.rect_contains_pointer(response.layer_id, visible)
                || (transform.is_some() && response.contains_pointer()));
        let mut cards = self.active.borrow_mut();
        if let Some(card) = cards.get_mut(&viewport)
            && card.owner == response.id
            && card.entity.kind == kind
            && card.entity.name == name
        {
            if card.anchor != anchor {
                // A reflow invalidates the old route from the mention to its card.
                card.popup = None;
            }
            card.seen_pass = pass;
            card.source_hovered = hovered;
            card.anchor = anchor;
            card.status = status;
            card.effect = false;
            card.hero_stats = None;
        } else if hovered {
            cards.insert(
                viewport,
                ActiveCard {
                    owner: response.id,
                    layer: response.layer_id,
                    entity: Entity {
                        kind: kind.into(),
                        name: name.into(),
                    },
                    anchor,
                    popup: None,
                    seen_pass: pass,
                    source_hovered: true,
                    last_inside: ctx.input(|i| i.time),
                    status,
                    effect: false,
                    hero_stats: None,
                },
            );
        }
        hovered
    }
    pub(crate) fn attach_hero_tooltip(
        &self,
        response: &egui::Response,
        painted: egui::Rect,
        name: &str,
        raw: &serde_json::Value,
    ) {
        self.attach_tooltip(response, painted, "heroes", name, None);
        let mut active = self.active.borrow_mut();
        let Some(card) = active
            .get_mut(&response.ctx.viewport_id())
            .filter(|card| card.owner == response.id && card.entity.name == name)
        else {
            return;
        };
        let Ok(catalog) = self.catalog.read() else {
            return;
        };
        // Same immutable per-build reference files as the replay coach.
        // Load once per build when needed, never fetch or scan the database
        // from the tooltip. Retry an unavailable cache after a short interval.
        let version = crate::game_reference::version(raw);
        let mut reference = self.hero_reference.borrow_mut();
        if reference.as_ref().is_none_or(|(v, bundle, checked)| {
            *v != version || (bundle.is_none() && checked.elapsed().as_secs() >= 5)
        }) {
            let bundle = if version.client.is_some() && version.revision.is_some() {
                serde_json::to_vec(&version).ok().and_then(|bytes| {
                    let key = blake3::hash(&bytes).to_hex().to_string();
                    let path = self
                        .knowledge_dir
                        .join("versions")
                        .join(format!("{key}.json"));
                    if !std::fs::metadata(&path).is_ok_and(|m| m.len() <= 16 * 1024 * 1024) {
                        return None;
                    }
                    let data = std::fs::read(path).ok()?;
                    serde_json::from_slice::<dk2b_dota_assets::reference::Bundle>(&data)
                        .ok()
                        .filter(|b| b.verified && b.version == version && b.valid())
                })
            } else {
                None
            };
            *reference = Some((version, bundle, std::time::Instant::now()));
        }
        let pinned = reference
            .as_ref()
            .and_then(|(_, bundle, _)| bundle.as_ref());
        card.hero_stats = Some(crate::entity_tooltip::HeroStats::from_snapshot(
            raw,
            &catalog,
            pinned.map(|b| (&b.items, &b.abilities)),
        ));
    }

    pub fn attach_effect_tooltip(
        &self,
        response: &egui::Response,
        painted: egui::Rect,
        name: &str,
        status: Option<(String, egui::Color32)>,
    ) -> bool {
        let hovered = self.attach_tooltip(response, painted, "items", name, status);
        if let Some(card) = self
            .active
            .borrow_mut()
            .get_mut(&response.ctx.viewport_id())
            .filter(|c| c.owner == response.id)
        {
            card.effect = true;
        }
        hovered
    }
    pub fn show_active_card(&self, ctx: &egui::Context, icons: &mut Icons) {
        let viewport = ctx.viewport_id();
        let now = ctx.input(|i| i.time);
        let Some(mut card) = self.active.borrow().get(&viewport).cloned() else {
            return;
        };
        let cancelled = ctx
            .input(|i| i.key_pressed(egui::Key::Escape) || i.raw_scroll_delta != egui::Vec2::ZERO);
        let pointer = ctx.pointer_hover_pos();
        let on_source = pointer.is_some_and(|p| {
            card.anchor.contains(p)
                && (ctx.layer_id_at(p) == Some(card.layer) || card.source_hovered)
        });
        let on_popup = pointer.is_some_and(|p| card.popup.is_some_and(|r| r.contains(p)));
        // Allow the small physical gap between the two surfaces, without
        // keeping an unrelated card open elsewhere in the paragraph.
        let crossing_gap = pointer.is_some_and(|p| {
            card.anchor.expand(5.0).contains(p)
                && card.popup.is_some_and(|r| r.expand(5.0).contains(p))
        });
        if on_source || on_popup {
            card.last_inside = now;
        }
        if cancelled
            || card.seen_pass != ctx.cumulative_pass_nr()
            || !(on_source || on_popup || (crossing_gap && now - card.last_inside <= 0.3))
        {
            self.active.borrow_mut().remove(&viewport);
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        if viewport != egui::ViewportId::ROOT || crate::vulkan_overlay::is_context(ctx) {
            card.popup = crate::overlay_tooltip::show(ctx, card.anchor, card.owner, |ui| {
                if let Ok(catalog) = self.catalog.read() {
                    if card.effect {
                        crate::entity_tooltip::show_effect(ui, icons, &catalog, &card.entity);
                    } else if let Some(stats) = &card.hero_stats {
                        crate::entity_tooltip::show_hero_snapshot(
                            ui,
                            icons,
                            &catalog,
                            &card.entity,
                            stats,
                        );
                    } else {
                        crate::entity_tooltip::show(ui, icons, &catalog, &card.entity);
                    }
                }
                if let Some((text, color)) = &card.status {
                    ui.add(
                        egui::Label::new(egui::RichText::new(text).size(10.).color(*color)).wrap(),
                    );
                }
            });
            self.active.borrow_mut().insert(viewport, card);
            return;
        }
        let result = egui::Tooltip::always_open(
            ctx.clone(),
            card.layer,
            egui::Id::new("single_entity_card").with(viewport),
            card.anchor,
        )
        .gap(3.0)
        .show(|ui| {
            if let Ok(catalog) = self.catalog.read() {
                if card.effect {
                    crate::entity_tooltip::show_effect(ui, icons, &catalog, &card.entity);
                } else if let Some(stats) = &card.hero_stats {
                    crate::entity_tooltip::show_hero_snapshot(
                        ui,
                        icons,
                        &catalog,
                        &card.entity,
                        stats,
                    );
                } else {
                    crate::entity_tooltip::show(ui, icons, &catalog, &card.entity);
                }
            }
            if let Some((text, color)) = &card.status {
                ui.separator();
                ui.label(egui::RichText::new(text).color(*color));
            }
        });
        card.popup = result.map(|r| r.response.rect);
        self.active.borrow_mut().insert(viewport, card);
    }
    pub fn show(&self, ui: &mut egui::Ui, icons: &mut Icons, message_id: egui::Id, text: &str) {
        let cached = self.layout(ui, text);
        let paragraph = &cached.paragraph;
        let (rect, _) = ui.allocate_exact_size(paragraph.size, egui::Sense::hover());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let offset = rect.min.to_vec2();
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        for run in &paragraph.runs {
            let origin = run.origin + offset;
            if ui.is_rect_visible(run.galley.rect.translate(origin.to_vec2())) {
                painter.galley(origin, run.galley.clone(), ui.visuals().text_color());
            }
        }
        for (index, cell) in paragraph.cells.iter().enumerate() {
            let bounds = cell.bounds.translate(offset);
            let visible = bounds.intersect(painter.clip_rect());
            if !visible.is_positive() {
                continue;
            }
            let id = message_id.with(("entity", index, &cell.entity.kind, &cell.entity.name));
            let response = ui.interact(visible, id, egui::Sense::hover());
            let hovered = self.attach_tooltip(
                &response,
                bounds,
                &cell.entity.kind,
                &cell.entity.name,
                None,
            );
            if let Some(texture) = icons.get(ui.ctx(), &cell.entity.kind, &cell.entity.name) {
                crate::icons::paint_fitted(
                    &painter,
                    cell.image.translate(offset),
                    &texture,
                    egui::Color32::WHITE,
                );
            }
            let origin = cell.label.origin + offset;
            let label_painter = painter.with_clip_rect(visible);
            label_painter.galley(
                origin,
                cell.label.galley.clone(),
                ui.visuals().strong_text_color(),
            );
            if hovered {
                let y = bounds.bottom() - 1.0;
                label_painter.line_segment(
                    [egui::pos2(origin.x, y), egui::pos2(bounds.right(), y)],
                    (1.0, ui.visuals().strong_text_color()),
                );
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hero_card_refreshes_when_the_selected_snapshot_changes() {
        use serde_json::json;
        let (stop, _rx) = mpsc::channel();
        let chat = ChatText {
            active: RefCell::default(),
            catalog: Arc::new(RwLock::new(Catalog::from_datasets(HashMap::from([(
                "heroes".into(),
                json!({"35":{"name":"npc_dota_hero_sniper","localized_name":"Sniper","base_str":19,"base_agi":27,"base_int":15,"str_gain":2,"agi_gain":3.2,"int_gain":2.6,"attack_type":"Ranged","attack_range":550,"attack_rate":1.7}}),
            )])))),
            revision: Arc::new(AtomicU64::new(0)),
            knowledge_dir: PathBuf::new(),
            hero_reference: RefCell::default(),
            cache: RefCell::default(),
            _stop: stop,
        };
        let ctx = egui::Context::default();
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let rect = egui::Rect::from_min_size(egui::pos2(25., 25.), egui::vec2(60., 40.));
        let mut frame = |clock, strength| {
            let raw = json!({"map":{"clock_time":clock},"hero":{"name":"npc_dota_hero_sniper","level":4,"strength":strength}});
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 600.),
                    )),
                    events: vec![egui::Event::PointerMoved(rect.center())],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let response =
                            ui.interact(rect, ui.id().with("hero"), egui::Sense::hover());
                        chat.attach_hero_tooltip(&response, rect, "sniper", &raw);
                    });
                    chat.show_active_card(ctx, &mut icons);
                },
            )
        };
        fn has(shape: &egui::Shape, text: &str) -> bool {
            match shape {
                egui::Shape::Text(t) => t.galley.job.text.contains(text),
                egui::Shape::Vec(v) => v.iter().any(|s| has(s, text)),
                _ => false,
            }
        }
        frame(20, 25);
        let first = frame(20, 25);
        assert!(first.shapes.iter().any(|s| has(&s.shape, "Base stats")));
        assert!(first.shapes.iter().any(|s| has(&s.shape, "Current stats")));
        assert!(first.shapes.iter().any(|s| has(&s.shape, "0:20")));
        assert!(first.shapes.iter().any(|s| has(&s.shape, " 25")));
        let later = frame(120, 42);
        assert!(later.shapes.iter().any(|s| has(&s.shape, "2:00")));
        assert!(later.shapes.iter().any(|s| has(&s.shape, " 42")));
        assert!(!later.shapes.iter().any(|s| has(&s.shape, " 25")));
    }

    #[test]
    fn hovering_another_entity_replaces_the_previous_card() {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("items.json"),r#"{"dragon_lance":{"dname":"Dragon Lance","cost":2000,"abilities":[],"mc":false,"cd":false}}"#).unwrap();
        std::fs::write(directory.path().join("heroes.json"),r#"{"1":{"name":"npc_dota_hero_lion","localized_name":"Lion","primary_attr":"int","attack_type":"Ranged"}}"#).unwrap();
        let (stop, _rx) = mpsc::channel();
        let chat = ChatText {
            active: RefCell::default(),
            catalog: Arc::new(RwLock::new(Catalog::load(directory.path()))),
            revision: Arc::new(AtomicU64::new(0)),
            knowledge_dir: PathBuf::new(),
            hero_reference: RefCell::default(),
            cache: RefCell::new(Cache::default()),
            _stop: stop,
        };
        let ctx = egui::Context::default();
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let points = std::cell::Cell::new([egui::Pos2::ZERO; 2]);
        let mut draw = |time: f64, pointer: egui::Pos2| {
            ctx.run(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640.0, 600.0),
                    )),
                    events: vec![egui::Event::PointerMoved(pointer)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let origin = ui.next_widget_position().to_vec2();
                        let layout = chat.layout(ui, "Lion Dragon Lance");
                        points.set([
                            layout.paragraph.cells[0].bounds.center() + origin,
                            layout.paragraph.cells[1].bounds.center() + origin,
                        ]);
                        chat.show(ui, &mut icons, egui::Id::new("answer"), "Lion Dragon Lance");
                    });
                    chat.show_active_card(ctx, &mut icons);
                },
            )
        };
        fn title(shape: &egui::epaint::Shape, name: &str) -> bool {
            match shape {
                egui::epaint::Shape::Text(t) => {
                    t.galley.job.text == name
                        && t.galley.job.sections.iter().any(|s| {
                            s.format.font_id.size == if name == "Lion" { 15.0 } else { 10.0 }
                        })
                }
                egui::epaint::Shape::Vec(v) => v.iter().any(|s| title(s, name)),
                _ => false,
            }
        }
        let _ = draw(0.0, egui::pos2(600.0, 500.0));
        let lion = points.get()[0];
        let dragon = points.get()[1];
        let _ = draw(1.0, lion);
        let output = draw(2.0, lion);
        assert!(output.shapes.iter().any(|s| title(&s.shape, "Lion")));
        let _ = draw(3.0, dragon);
        let output = draw(4.0, dragon);
        assert!(
            output
                .shapes
                .iter()
                .any(|s| title(&s.shape, "Dragon Lance"))
        );
        assert!(
            !output.shapes.iter().any(|s| title(&s.shape, "Lion")),
            "Old hero card remained behind the item card"
        );
        assert_eq!(chat.active.borrow().len(), 1);
    }
    #[test]
    fn entity_card_stays_open_when_pointer_moves_onto_it() {
        assert_hover_survives(egui::ViewportId::ROOT);
    }
    #[test]
    fn overlay_viewport_card_stays_open_when_hovered() {
        assert_hover_survives(egui::ViewportId::from_hash_of("overlay-hover-test"));
    }
    fn assert_hover_survives(viewport_id: egui::ViewportId) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("items.json"),r#"{"dragon_lance":{"dname":"Dragon Lance","cost":2000,"mc":false,"cd":false,"abilities":[],"attrib":[]}}"#).unwrap();
        let (stop, _rx) = mpsc::channel();
        let chat = ChatText {
            active: RefCell::default(),
            catalog: Arc::new(RwLock::new(Catalog::load(directory.path()))),
            revision: Arc::new(AtomicU64::new(0)),
            knowledge_dir: PathBuf::new(),
            hero_reference: RefCell::default(),
            cache: RefCell::new(Cache::default()),
            _stop: stop,
        };
        let ctx = egui::Context::default();
        ctx.style_mut(|s| {
            s.interaction.tooltip_delay = 0.0;
        });
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        fn cost_position(shape: &egui::epaint::Shape) -> Option<egui::Pos2> {
            match shape {
                egui::epaint::Shape::Text(t) if t.galley.job.text.contains("2000") => Some(t.pos),
                egui::epaint::Shape::Vec(v) => v.iter().find_map(cost_position),
                _ => None,
            }
        }
        let mut frame = |time: f64, pointer: egui::Pos2| {
            ctx.run(
                egui::RawInput {
                    viewport_id,
                    viewports: {
                        let mut map = egui::RawInput::default().viewports;
                        map.insert(viewport_id, Default::default());
                        map
                    },
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        if viewport_id == egui::ViewportId::ROOT {
                            egui::vec2(640.0, 600.0)
                        } else {
                            egui::vec2(360.0, 640.0)
                        },
                    )),
                    events: vec![egui::Event::PointerMoved(pointer)],
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        chat.show(ui, &mut icons, egui::Id::new("answer"), "Dragon Lance")
                    });
                    chat.show_active_card(ctx, &mut icons);
                },
            )
        };
        let mut popup = None;
        for index in 0..5 {
            let output = frame(index as f64, egui::pos2(45.0, 18.0));
            popup = output
                .shapes
                .iter()
                .find_map(|s| cost_position(&s.shape))
                .or(popup);
        }
        let point = popup.expect("Reference card did not open") + egui::vec2(5.0, 5.0);
        assert!(point.y > 30.0, "Test pointer did not leave the entity text");
        for index in 5..9 {
            let output = frame(index as f64, point);
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|s| cost_position(&s.shape).is_some()),
                "Card disappeared when hovered"
            );
        }
    }
    #[test]
    fn unchanged_long_message_reuses_the_cached_layout() {
        let (stop, _rx) = mpsc::channel();
        let chat = ChatText {
            active: RefCell::default(),
            catalog: Arc::new(RwLock::new(Catalog::load(std::path::Path::new("")))),
            revision: Arc::new(AtomicU64::new(0)),
            knowledge_dir: PathBuf::new(),
            hero_reference: RefCell::default(),
            cache: RefCell::new(Cache::default()),
            _stop: stop,
        };
        let ctx = egui::Context::default();
        let text = "Sniper: **Wraith Band**, Desolator and Blink Dagger. ".repeat(100);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(300.0);
                let first = chat.layout(ui, &text);
                for _ in 0..50 {
                    assert!(Arc::ptr_eq(&first, &chat.layout(ui, &text)));
                }
                assert_eq!(chat.cache.borrow().entries.len(), 1);
            });
        });
    }
    #[test]
    fn inline_mentions_wrap_inside_a_narrow_chat() {
        let ctx = egui::Context::default();
        let chat = ChatText::new(PathBuf::new());
        let mut icons = Icons::new(crate::config::Config {
            port: 0,
            ..Default::default()
        });
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(340.0, 600.0))),
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.set_max_width(300.0);
                let right = ui.max_rect().right();
                chat.show(ui, &mut icons, egui::Id::new("answer"), "Для **Sniper** сравни Desolator и Wraith Band. Шрапнель и Headshot не являются эффектами предмета. Blink Dagger или Black King Bar — по ситуации.");
                assert!(ui.min_rect().right() <= right + 1.0, "Entity label overflowed chat width");
                assert!(ui.min_rect().height() > 40.0, "Text did not wrap into multiple rows");
            });
        });
    }
}

impl dota_review::icons::Catalog for ChatText {
    fn attach_hero_tooltip(
        &self,
        response: &egui::Response,
        painted: egui::Rect,
        name: &str,
        snapshot: &serde_json::Value,
    ) -> bool {
        self.attach_hero_tooltip(response, painted, name, snapshot);
        true
    }
    fn definition(&self, kind: &str, name: &str) -> Option<serde_json::Value> {
        self.with_definition(kind, name, |v| v.cloned())
    }
    fn attach_tooltip(
        &self,
        response: &egui::Response,
        painted: egui::Rect,
        kind: &str,
        name: &str,
        status: Option<(String, egui::Color32)>,
    ) -> bool {
        self.attach_tooltip(response, painted, kind, name, status)
    }
}
