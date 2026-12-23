use super::{
    overlay_composer::{self as composer, RenderContext},
    overlay_document::{self as doc, Node, Workspace},
    *,
};
use std::collections::BTreeMap;
#[path = "overlay_editor_conditions.rs"]
mod conditions;
#[path = "overlay_editor_drag.rs"]
mod drag;
#[path = "overlay_editor_free.rs"]
mod free;
#[path = "overlay_editor_samples.rs"]
mod samples;

pub(super) struct State {
    draft: Option<Workspace>,
    selected: Option<String>,
    scene: String,
    undo: Vec<Workspace>,
    redo: Vec<Workspace>,
    preview_state: BTreeMap<String, bool>,
    scene_rect: egui::Rect,
    interact: bool,
    sample: bool,
    popup: bool,
    popup_anchor: egui::Rect,
    rects: BTreeMap<String, egui::Rect>,
    intrinsic: BTreeMap<String, egui::Vec2>,
    palette_query: String,
    free_drag: Option<free::Drag>,
    free_resize: Option<free::Resize>,
    pointer_target: Option<String>,
    library_node: Option<Node>,
    scene_initialized: bool,
    zoom: f32,
    demo_height: f32,
    demo_mode: String,
}
impl Default for State {
    fn default() -> Self {
        Self {
            draft: None,
            selected: Some("players".into()),
            scene: "match".into(),
            undo: vec![],
            redo: vec![],
            preview_state: Default::default(),
            scene_rect: egui::Rect::from_min_size(egui::pos2(-20., -40.), egui::vec2(390., 300.)),
            interact: false,
            sample: true,
            popup: false,
            popup_anchor: egui::Rect::ZERO,
            rects: Default::default(),
            intrinsic: Default::default(),
            palette_query: String::new(),
            free_drag: None,
            free_resize: None,
            pointer_target: None,
            library_node: None,
            scene_initialized: false,
            zoom: 1.,
            demo_height: 80.,
            demo_mode: "default".into(),
        }
    }
}

impl BuddyApp {
    pub fn open_overlay_editor(&mut self) {
        if self.overlay_editor.draft.is_none() {
            self.overlay_editor.draft = Some(self.prefs.layouts.clone());
        }
        self.tab = Tab::OverlayEditor;
    }

    pub(super) fn overlay_profile_menu(&mut self, ui: &mut egui::Ui) {
        let l = lang(ui);
        ui.weak(l.text("Overlay profile"));
        let mut selected = None;
        for profile in &self.prefs.layouts.profiles {
            if ui
                .selectable_label(
                    profile.id == self.prefs.layouts.active,
                    l.text(&profile.name),
                )
                .clicked()
            {
                selected = Some(profile.id.clone());
                ui.close();
            }
        }
        if let Some(id) = selected {
            self.activate_overlay_profile(id);
        }
    }

    fn activate_overlay_profile(&mut self, id: String) {
        if self.prefs.layouts.active == id {
            return;
        }
        if self.prefs.layouts.profiles.iter().any(|p| p.id == id) {
            self.prefs.layouts.active = id;
            self.toasts.success("Overlay profile switched");
        }
    }

    pub(super) fn overlay_editor_page(&mut self, ui: &mut egui::Ui) {
        let mut editor = std::mem::take(&mut self.overlay_editor);
        let popup_was_open = editor.popup;
        let popup_previous_selection = editor.selected.clone();
        let child_popup_was_open = egui::Popup::is_any_open(ui.ctx());
        let mut draft = editor
            .draft
            .take()
            .unwrap_or_else(|| self.prefs.layouts.clone());
        let before = draft.clone();
        let l = lang(ui);
        let mut apply = false;
        let mut undo = false;
        let mut redo = false;
        let mut reset = false;
        let mut duplicate_profile = false;
        let mut create_profile = false;
        let mut delete_profile = false;
        let dirty = draft != self.prefs.layouts;
        if !ui.ctx().wants_keyboard_input() {
            ui.input_mut(|input| {
                undo |= input.consume_key(egui::Modifiers::CTRL, egui::Key::Z);
                redo |= input.consume_key(egui::Modifiers::CTRL, egui::Key::Y)
                    || input
                        .consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Z);
            });
        }
        // Two reserved toolbar rows: neither dirty state nor selection changes their height.
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 62.),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.horizontal(|ui| {
                    if ui.button(format!("‹ {}", l.text("Settings"))).clicked() {
                        self.tab = Tab::Settings;
                    }
                    ui.strong(l.text("Overlay editor"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        apply = ui
                            .add_enabled(dirty, desktop::primary(l.text("Apply")))
                            .clicked();
                        let response = ui.button("⋯");
                        egui::Popup::menu(&response).show(|ui| {
                            delete_profile = ui
                                .add_enabled(
                                    draft.profiles.len() > 1,
                                    egui::Button::new(l.text("Delete profile")),
                                )
                                .clicked();
                            reset = ui.button(l.text("Restore default layout")).clicked();
                            if duplicate_profile || delete_profile || reset {
                                ui.close();
                            }
                        });
                        redo |= desktop::icon_action(
                            ui,
                            "arrow-clockwise",
                            l.text("Redo"),
                            !editor.redo.is_empty(),
                        )
                        .clicked();
                        undo |= desktop::icon_action(
                            ui,
                            "arrow-counter-clockwise",
                            l.text("Undo"),
                            !editor.undo.is_empty(),
                        )
                        .clicked();
                    });
                });
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("editor_profile")
                        .width(124.)
                        .truncate()
                        .selected_text(l.text(&draft.active_profile().name))
                        .show_ui(ui, |ui| {
                            for profile in &draft.profiles {
                                ui.selectable_value(
                                    &mut draft.active,
                                    profile.id.clone(),
                                    l.text(&profile.name),
                                );
                            }
                            ui.separator();
                            if ui
                                .add_enabled(
                                    draft.profiles.len() < 32,
                                    egui::Button::new(l.text("New profile")),
                                )
                                .clicked()
                            {
                                create_profile = true;
                                ui.close();
                            }
                        });
                    duplicate_profile |= desktop::icon_action(
                        ui,
                        "copy",
                        l.text("Create from demo"),
                        draft.profiles.len() < 32,
                    )
                    .clicked();
                    let old_scene = editor.scene.clone();
                    view_controls(
                        ui,
                        &mut draft
                            .profiles
                            .iter_mut()
                            .find(|p| p.id == draft.active)
                            .unwrap()
                            .windows[0],
                        &mut editor.scene,
                    );
                    if old_scene != editor.scene {
                        editor.free_drag = None;
                        editor.selected = None;
                        editor.popup = false;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_sized(
                            [144., 22.],
                            egui::Label::new(
                                RichText::new(l.text(if dirty {
                                    "Unapplied changes"
                                } else {
                                    "Applied"
                                }))
                                .small()
                                .color(if dirty {
                                    super::MUTED
                                } else {
                                    super::GREEN
                                }),
                            )
                            .truncate(),
                        );
                    });
                });
            },
        );
        ui.separator();
        if duplicate_profile || create_profile {
            add_profile(&mut draft, duplicate_profile, l);
            editor.scene = if duplicate_profile {
                "match"
            } else {
                "main_view"
            }
            .into();
            editor.selected = None;
            editor.popup = false;
            editor.free_drag = None;
            editor.scene_initialized = false;
        }
        if delete_profile {
            draft.profiles.retain(|p| p.id != draft.active);
            draft.active = draft.profiles[0].id.clone();
        }
        if reset {
            let replacement = Workspace::default().profiles.remove(0).windows.remove(0);
            let profile = draft
                .profiles
                .iter_mut()
                .find(|p| p.id == draft.active)
                .unwrap();
            profile.windows[0].scenes = replacement.scenes;
            profile.windows[0].view_rules = replacement.view_rules;
            profile.windows[0].width = None;
            editor.preview_state.clear();
        }
        let profile = draft
            .profiles
            .iter_mut()
            .find(|p| p.id == draft.active)
            .unwrap();
        let namespace = format!("{}/{}", profile.id, profile.windows[0].id);
        let window = &mut profile.windows[0];
        let height = ui.available_height().max(80.);
        let total = ui.available_width();
        let tree_width = if total < 760. { 238. } else { 300. };
        let canvas_width = (total - tree_width - 8.).max(80.);
        let mut operation = None;
        ui.horizontal_top(|ui| {
            panel(ui, tree_width, height, "editor_tree", |ui| {
                ui.strong(l.text("Structure"));
                ui.separator();
                let root = ui.selectable_label(
                    editor.selected.is_none(),
                    format!(
                        "{}  {}",
                        crate::phosphor::glyph("arrows-out"),
                        l.text("Main overlay")
                    ),
                );
                if root.clicked() {
                    editor.selected = None;
                    editor.popup = true;
                    editor.popup_anchor = root.rect;
                }
                if let Some(id) = root.dnd_release_payload::<String>() {
                    operation = Some(Operation::Move((*id).clone(), None));
                }
                egui::ScrollArea::both()
                    .id_salt("tree_scroll")
                    .max_height((height * 0.25).clamp(70., 170.))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        tree(
                            ui,
                            window
                                .scenes
                                .get(&editor.scene)
                                .map(Vec::as_slice)
                                .unwrap_or_default(),
                            0,
                            &mut editor.selected,
                            &mut operation,
                            &mut editor.popup,
                            &mut editor.popup_anchor,
                        );
                    });
                ui.separator();
                library(ui, self, &mut editor, window);
            });
            panel(ui, canvas_width, height, "editor_canvas", |ui| {
                let mut actual_size = false;
                ui.horizontal(|ui| {
                    ui.strong(l.text("Preview"))
                        .on_hover_text(l.text("Alt-click to select a block underneath."));
                    ui.add_sized(
                        [44., 18.],
                        egui::Label::new(format!(
                            "{:.0}%",
                            editor.zoom / self.prefs.scale() * 100.
                        )),
                    );
                    actual_size = ui
                        .small_button("1:1")
                        .on_hover_text(l.text("Actual size"))
                        .clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button(l.text("Fit")).clicked() {
                            let width = window.width.unwrap_or(self.prefs.overlay_width(4));
                            editor.scene_rect = egui::Rect::from_min_size(
                                egui::pos2(-16., -30.),
                                egui::vec2(width + 32., 250.),
                            );
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut editor.interact, l.text("Interact"));
                    ui.checkbox(&mut editor.sample, l.text("Sample"));
                });
                ui.separator();
                let snapshot = if editor.sample {
                    Some(std::sync::Arc::new(sample_snapshot()))
                } else {
                    self.snapshot.clone()
                };
                let width = window.width.unwrap_or_else(|| {
                    let slots = snapshot
                        .as_ref()
                        .and_then(|s| s.live.as_ref())
                        .map(|r| {
                            crate::readiness::spell_timing::visible_slots(&r["abilities"]).len()
                        })
                        .unwrap_or(4)
                        .max(4);
                    (crate::overlay_dashboard::row_width(self.prefs.compact, slots)
                        + 2. * self.prefs.panel_margin()
                        + 1.4)
                        .ceil()
                });
                let compact = self.prefs.compact;
                let margin = self.prefs.panel_margin();
                let mut pause = if editor.sample {
                    pause_review::PauseReview::sample()
                } else {
                    pause_review::PauseReview::default()
                };
                if !editor.scene_initialized || actual_size {
                    editor.scene_rect = egui::Rect::from_center_size(
                        egui::pos2(width / 2., 100.),
                        ui.available_size() / self.prefs.scale(),
                    );
                    editor.scene_initialized = true;
                }
                let canvas_parent_layer = ui.layer_id();
                // Scene coordinates remain fixed while game data and inspector contents change.
                egui::Scene::new()
                    .zoom_range(0.2..=3.)
                    .max_inner_size([1600., 4000.])
                    .drag_pan_buttons(
                        egui::DragPanButtons::MIDDLE | egui::DragPanButtons::SECONDARY,
                    )
                    .show(ui, &mut editor.scene_rect, |ui| {
                        let _density = crate::overlay_scale::LayerDensity::for_ui(ui);
                        ui.set_width(width);
                        let mut display_window = window.clone();
                        if let Some(drag) = &editor.free_drag {
                            display_window
                                .scenes
                                .insert(editor.scene.clone(), drag.nodes.clone());
                        }
                        if let Some(resize) = &editor.free_resize {
                            display_window
                                .scenes
                                .insert(editor.scene.clone(), resize.nodes.clone());
                        }
                        let sample_window =
                            editor.sample.then(|| samples::prepare(&display_window));
                        let data = super::overlay_contract::Evaluation::new(
                            sample_window.as_ref().unwrap_or(&display_window),
                            snapshot.as_deref(),
                        );
                        let mut cx = RenderContext {
                            app: self,
                            snapshot,
                            pause: &mut pause,
                            state: &mut editor.preview_state,
                            namespace: format!("preview/{namespace}"),
                            interactive: editor.interact,
                            playback: false,
                            preview: true,
                            editing: !editor.interact,
                            compact,
                            expanded: true,
                            fraction: 1.,
                            note_corner: None,
                            rects: vec![],
                            layers: vec![],
                            root_layer: None,
                            intrinsic: Default::default(),
                            origins: Default::default(),
                            layout_rects: Default::default(),
                            data,
                        };
                        let _frame = egui::Frame::new()
                            .fill(Color32::from_rgb(12, 19, 28))
                            .stroke(egui::Stroke::new(0.7_f32, Color32::from_rgb(82, 112, 137)))
                            .corner_radius(crate::native_overlay::CORNER_RADIUS)
                            .inner_margin(margin)
                            .show(ui, |ui| {
                                ui.set_width(width - 2. * margin - 1.4);
                                composer::render(ui, &display_window, &editor.scene, &mut cx);
                            });
                        let transform = ui
                            .ctx()
                            .layer_transform_to_global(ui.layer_id())
                            .unwrap_or_default();
                        editor.zoom = transform.scaling;
                        editor.intrinsic = cx.intrinsic.clone();
                        editor.rects = cx
                            .rects
                            .iter()
                            .map(|(id, rect)| (id.clone(), transform * *rect))
                            .collect();
                        if let Some(id) = &editor.selected
                            && let Some((_, rect)) = cx.rects.iter().find(|(key, _)| key == id)
                        {
                            editor.popup_anchor = transform * *rect;
                        }
                        if !editor.interact {
                            let scene_layer = ui.layer_id();
                            let edit_layer = egui::LayerId::new(
                                scene_layer.order,
                                ui.id().with("editor_handles"),
                            );
                            ui.ctx().set_sublayer(composer::paint_root(ui), edit_layer);
                            ui.ctx().move_to_top(edit_layer);
                            ui.ctx().set_transform_layer(edit_layer, transform);
                            let mut edit_ui = ui.new_child(
                                egui::UiBuilder::new()
                                    .layer_id(edit_layer)
                                    .id_salt("editor_handles")
                                    .max_rect(ui.max_rect()),
                            );
                            edit_ui.set_clip_rect(ui.clip_rect());
                            let ui = &mut edit_ui;
                            // Scene is a sublayer rather than an Area. Its parent
                            // can be returned by layer_id_at, so test coordinates
                            // in scene space while excluding popup/tooltip layers.
                            let pointer = ui.input(|i| i.pointer.hover_pos());
                            let unobscured = pointer
                                .and_then(|p| ui.ctx().layer_id_at(p))
                                .is_some_and(|layer| {
                                    layer == ui.layer_id()
                                        || layer == canvas_parent_layer
                                        || layer == scene_layer
                                        || cx.layers.contains(&layer)
                                });
                            let local_pointer = pointer.map(|p| transform.inverse() * p);
                            let hit = if unobscured {
                                local_pointer.and_then(|point| {
                                    free::hit(
                                        display_window
                                            .scenes
                                            .get(&editor.scene)
                                            .map(Vec::as_slice)
                                            .unwrap_or_default(),
                                        &cx.rects,
                                        point,
                                        if ui.input(|i| i.modifiers.alt) {
                                            editor.selected.as_deref()
                                        } else {
                                            None
                                        },
                                    )
                                })
                            } else {
                                None
                            };
                            // One stable input surface owns canvas gestures. Resolve a block
                            // once on press; render layers and overlapping widgets cannot steal it.
                            let response = ui.interact(
                                ui.clip_rect(),
                                ui.id().with("canvas_gesture"),
                                egui::Sense::click_and_drag(),
                            );
                            if unobscured && ui.input(|i| i.pointer.primary_pressed()) {
                                editor.pointer_target = hit.as_ref().map(|(id, _)| id.clone());
                            }
                            if response.drag_started() && editor.free_resize.is_none() {
                                if let Some(id) = &editor.pointer_target {
                                    editor.selected = Some(id.clone());
                                    editor.popup = false;
                                    egui::DragAndDrop::set_payload(ui.ctx(), id.clone());
                                }
                            }
                            if response.clicked() && unobscured {
                                if let Some(id) = editor.pointer_target.clone() {
                                    editor.popup_anchor = editor.rects[&id];
                                    editor.selected = Some(id);
                                    editor.popup = true;
                                }
                            }
                            let canvas_origin = display_window
                                .scenes
                                .get(&editor.scene)
                                .and_then(|nodes| nodes.first())
                                .and_then(|n| cx.origins.get(&n.id))
                                .copied()
                                .unwrap_or(_frame.response.rect.min + egui::vec2(margin, margin));
                            let bounds = egui::Rect::from_min_size(
                                canvas_origin,
                                egui::vec2(
                                    width - 2. * margin - 1.4,
                                    (_frame.response.rect.bottom() - canvas_origin.y - margin)
                                        .max(40.),
                                ),
                            );
                            paint_guides(ui, &cx.rects, bounds, &[], transform.scaling);
                            if let Some(id) = &editor.selected
                                && let Some((_, rect)) = cx.rects.iter().find(|(key, _)| key == id)
                                && editor.free_drag.is_none()
                            {
                                let handle = egui::Rect::from_center_size(
                                    rect.right_bottom(),
                                    egui::Vec2::splat(10. / transform.scaling),
                                );
                                ui.painter()
                                    .rect_filled(handle, 2. / transform.scaling, GREEN);
                                ui.painter().rect_stroke(
                                    handle,
                                    2. / transform.scaling,
                                    egui::Stroke::new(1. / transform.scaling, Color32::BLACK),
                                    egui::StrokeKind::Inside,
                                );
                                let resize = ui.interact(
                                    handle.expand(3. / transform.scaling),
                                    ui.id().with(("resize", id)),
                                    egui::Sense::drag(),
                                );
                                if resize.hovered() || editor.free_resize.is_some() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
                                }
                                if resize.drag_started() {
                                    editor.popup = false;
                                    let rects = cx
                                        .layout_rects
                                        .iter()
                                        .map(|(id, r)| (id.clone(), *r))
                                        .collect::<Vec<_>>();
                                    editor.free_resize = free::Resize::begin(
                                        window
                                            .scenes
                                            .get(&editor.scene)
                                            .map(Vec::as_slice)
                                            .unwrap_or_default(),
                                        &rects,
                                        &cx.origins,
                                        id,
                                        bounds,
                                        cx.intrinsic.get(id).copied(),
                                    );
                                    egui::DragAndDrop::clear_payload(ui.ctx());
                                }
                            }
                            if let Some(resize) = &mut editor.free_resize {
                                editor.popup = false;
                                if let Some(point) = local_pointer {
                                    resize.update(point);
                                }
                                ui.ctx().request_repaint();
                                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                    editor.free_resize = None;
                                } else if ui.input(|i| i.pointer.any_released()) {
                                    operation = Some(Operation::FreeScene(
                                        editor.free_resize.take().unwrap().nodes,
                                    ));
                                }
                            }
                            let source = egui::DragAndDrop::payload::<String>(ui.ctx());
                            let library = egui::DragAndDrop::payload::<LibraryPayload>(ui.ctx());
                            if editor.free_resize.is_none()
                                && (source.is_some()
                                    || library.is_some()
                                    || editor.free_drag.is_some())
                            {
                                editor.popup = false;
                                let point = local_pointer.unwrap_or(bounds.min);
                                if editor.free_drag.is_none()
                                    && unobscured
                                    && ui.clip_rect().contains(point)
                                {
                                    let nodes = window
                                        .scenes
                                        .get(&editor.scene)
                                        .map(Vec::as_slice)
                                        .unwrap_or_default();
                                    let mut rects: Vec<_> = cx
                                        .layout_rects
                                        .iter()
                                        .map(|(id, r)| (id.clone(), *r))
                                        .collect();
                                    let mut origins = cx.origins.clone();
                                    let mut candidate = library.as_ref().map(|p| {
                                        let mut n = p.node.clone();
                                        n.fresh_ids();
                                        rects.push((
                                            n.id.clone(),
                                            egui::Rect::from_center_size(point, p.size),
                                        ));
                                        origins.insert(n.id.clone(), bounds.min);
                                        n
                                    });
                                    let id = candidate
                                        .as_ref()
                                        .map(|n| n.id.as_str())
                                        .or(source.as_deref().map(|s| s.as_str()))
                                        .unwrap_or("")
                                        .to_owned();
                                    editor.free_drag = free::Drag::begin(
                                        nodes,
                                        &rects,
                                        &origins,
                                        &id,
                                        if candidate.is_some() {
                                            point
                                        } else {
                                            ui.input(|i| i.pointer.press_origin())
                                                .map(|p| transform.inverse() * p)
                                                .unwrap_or(point)
                                        },
                                        bounds,
                                        candidate.take(),
                                    );
                                }
                                if let Some(drag) = &mut editor.free_drag {
                                    let guides = drag.update(
                                        point,
                                        &cx.rects,
                                        bounds,
                                        6. / transform.scaling,
                                        ui.input(|i| i.modifiers.shift),
                                    );
                                    paint_guides(ui, &cx.rects, bounds, &guides, transform.scaling);
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                                    ui.ctx().request_repaint();
                                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                        editor.free_drag = None;
                                        egui::DragAndDrop::clear_payload(ui.ctx());
                                    } else if ui.input(|i| i.pointer.any_released()) {
                                        if unobscured
                                            && bounds.contains(point)
                                            && ui.clip_rect().contains(point)
                                        {
                                            operation = Some(Operation::FreeScene(
                                                editor.free_drag.take().unwrap().nodes,
                                            ));
                                        } else {
                                            editor.free_drag = None;
                                        }
                                        egui::DragAndDrop::clear_payload(ui.ctx());
                                    }
                                }
                            } else if let Some((_id, rect)) = hit {
                                ui.painter()
                                    .rect_filled(rect, 2., GREEN.gamma_multiply(0.08));
                                ui.painter().rect_stroke(
                                    rect,
                                    2.,
                                    egui::Stroke::new(1.5_f32 / transform.scaling, GREEN),
                                    egui::StrokeKind::Inside,
                                );
                            }
                        }
                        if let Some(id) = &editor.selected
                            && let Some((_, rect)) = cx.rects.iter().find(|(key, _)| key == id)
                        {
                            ui.painter().rect_stroke(
                                *rect,
                                2.,
                                egui::Stroke::new(1_f32 / transform.scaling, GREEN),
                                egui::StrokeKind::Inside,
                            );
                        }
                    });
            });
        });
        let schema = window.clone();
        let mut popup_open = editor.popup;
        let popup_response=egui::Popup::new(egui::Id::new(("overlay_block_properties",&editor.selected)),ui.ctx().clone(),egui::PopupAnchor::ParentRect(editor.popup_anchor),ui.layer_id())
            .open(popup_open).width(368.).gap(6.).align(egui::RectAlign::RIGHT_START)
            .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
            .frame(desktop::surface().inner_margin(8)).show(|ui| {
                ui.set_width(352_f32.min(ui.ctx().content_rect().width()-32.));
                // Allow the content to grow past the Area's remembered height;
                // otherwise a tiny old height can force a permanent scrollbar.
                ui.set_max_height((ui.ctx().content_rect().height()-56.).max(180.));
                ui.spacing_mut().item_spacing=egui::vec2(4.,2.);
                ui.spacing_mut().button_padding=egui::vec2(5.,2.);
                let selected=editor.selected.as_deref().and_then(|id|schema.scenes.get(&editor.scene).and_then(|nodes|doc::find(nodes,id)));
                ui.horizontal(|ui|{
                    ui.strong(l.text(selected.as_ref().and_then(|n|composer::plugin(&n.plugin)).map_or("Main overlay",|p|p.title())));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{if ui.small_button("×").clicked(){popup_open=false;}});
                });
                let scroll=egui::ScrollArea::vertical().id_salt(("properties_scroll",&editor.selected)).max_height((ui.ctx().content_rect().height()-100.).max(160.)).show(ui,|ui| {
                    let nodes=window.scenes.entry(editor.scene.clone()).or_default();
                    if let Some(node)=editor.selected.as_deref().and_then(|id|doc::find_mut(nodes,id)) {
                        let plugin=composer::plugin(&node.plugin).unwrap();
                        ui.horizontal(|ui|{
                            ui.add(egui::TextEdit::singleline(&mut node.name).hint_text(l.text("Block name")).desired_width((ui.available_width()-118.).max(80.)).char_limit(80));
                            if ui.small_button("↑").on_hover_text(l.text("Move up")).clicked(){operation=Some(Operation::Order(-1));}
                            if ui.small_button("↓").on_hover_text(l.text("Move down")).clicked(){operation=Some(Operation::Order(1));}
                            if desktop::icon_action(ui,"copy",l.text("Duplicate block"),true).clicked(){operation=Some(Operation::Duplicate);}
                            if desktop::icon_action(ui,"trash",l.text("Delete block"),true).clicked(){operation=Some(Operation::Delete);popup_open=false;}
                        });
                        ui.horizontal(|ui|{
                            ui.checkbox(&mut node.enabled,l.text("Visible"));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
                                ui.menu_button(l.text("Move into…"),|ui|{
                                    if ui.button(l.text("Main overlay")).clicked(){operation=Some(Operation::Move(node.id.clone(),None));ui.close();}
                                    for (id,title) in container_targets(schema.scenes.get(&editor.scene).unwrap(),node){if ui.button(l.text(&title)).clicked(){operation=Some(Operation::Move(node.id.clone(),Some(id)));ui.close();}}
                                });
                                if node.placement.is_some() {
                                    ui.menu_button(l.text("Layers"), |ui| {
                                        if ui.button(l.text("Bring to front")).clicked() { operation=Some(Operation::Order(isize::MAX)); ui.close(); }
                                        if ui.button(l.text("Send to back")).clicked() { operation=Some(Operation::Order(isize::MIN)); ui.close(); }
                                    });
                                }
                            });
                        });
                        let previous_appearance = node.settings["appearance"].clone();
                        ui.push_id(&node.id,|ui|plugin.inspect(ui,&mut node.settings));
                        if node.plugin == "roshan" && node.settings["appearance"] != previous_appearance {
                            if let Some(p) = &mut node.placement {
                                let old = super::overlay_roshan::appearance_size(&previous_appearance);
                                let scale = (p.size[0] / old[0]).min(p.size[1] / old[1]);
                                let size = super::overlay_roshan::size(&node.settings);
                                p.content_size = Some([size.x,size.y]);
                                p.size = [size.x*scale,size.y*scale];
                            }
                        }
                        for input in plugin.contract().inputs {
                            ui.separator();ui.weak(l.text(input.title));
                            let source=node.inputs.entry(input.key.into()).or_default();
                            ui.push_id(input.key,|ui|{conditions::source_picker(ui,&schema,source);});
                        }
                        ui.separator();
                        if plugin.supports_width() && node.placement.is_none() {
                        ui.horizontal(|ui|{
                            ui.label(l.text("Block width"));
                            let mut mode=if node.grow{1}else if node.width.is_some(){2}else{0};
                            let old_mode=mode;
                            egui::ComboBox::from_id_salt("block_width_mode").width(150.).truncate().selected_text(l.text(match mode{1=>"Fill width",2=>"Fixed width",_=>"Automatic"})).show_ui(ui,|ui|{
                                for (value,title) in [(0,"Automatic"),(1,"Fill width"),(2,"Fixed width")]{ui.selectable_value(&mut mode,value,l.text(title));}
                            });
                            if mode!=old_mode{node.grow=mode==1;node.width=if mode==2{Some(node.width.unwrap_or(80.))}else{None};}
                            if let Some(width)=&mut node.width{ui.add(egui::DragValue::new(width).range(8. ..=1200.).suffix(" px"));}
                        });
                        }
                        if schema.scenes.values().any(|nodes|has_row_parent(nodes,&node.id)) {
                            composer::alignment_picker(ui,&mut node.settings,"layout_align_y","Align in row",true);
                        }
                        if plugin.supports_width() && node.width.is_some() {
                            composer::alignment_picker(ui,&mut node.settings,"layout_align_x","Horizontal alignment",false);
                        }
                        if let Some(placement)=&mut node.placement {
                            ui.horizontal(|ui|{ui.label(l.text("Position"));ui.add(egui::DragValue::new(&mut placement.position[0]).prefix("X ").range(0. ..=4000.));ui.add(egui::DragValue::new(&mut placement.position[1]).prefix("Y ").range(0. ..=4000.));});
                            let base = if node.plugin == "roshan" { let size = super::overlay_roshan::size(&node.settings); [size.x,size.y] } else { placement.content_size.unwrap_or_else(|| editor.intrinsic.get(&node.id).map(|size| [size.x,size.y]).unwrap_or(placement.size)) };
                            let mut scale = (placement.size[0] / base[0]).min(placement.size[1] / base[1]) * 100.;
                            ui.horizontal(|ui| {
                                ui.label(l.text("Scale"));
                                if ui.add(egui::DragValue::new(&mut scale).range((100. / base[0].min(base[1])).max(10.)..=(400000. / base[0].max(base[1])).min(800.)).suffix(" %")).changed() {
                                    placement.content_size = Some(base);
                                    placement.size = [base[0] * scale / 100., base[1] * scale / 100.];
                                }
                            });
                        }
                        let mut conditional=node.condition.is_some();
                        ui.horizontal(|ui|{
                            if ui.checkbox(&mut conditional,l.text("Display when…")).on_hover_text(l.text("Unknown values hide the block. Use Is unknown to handle missing data.")).changed(){node.condition=if conditional{Some(Default::default())}else{None};}
                            if conditional {ui.checkbox(&mut node.reserve_space,l.text("Keep space")).on_hover_text(l.text("Keep space while hidden"));}
                        });
                        if let Some(condition)=&mut node.condition {
                            ui.push_id("condition",|ui|conditions::edit(ui,&schema,condition,0));
                        }
                    } else {
                        ui.weak(l.text("Profile name"));
                        ui.add(egui::TextEdit::singleline(&mut profile.name).desired_width(ui.available_width()).char_limit(80));
                        ui.add_space(8.);ui.weak(l.text("Window width"));
                        let mut automatic=window.width.is_none();
                        if ui.checkbox(&mut automatic,l.text("Automatic")).changed(){window.width=if automatic{None}else{Some(self.prefs.overlay_width(4))};}
                        ui.add_enabled_ui(!automatic,|ui|{let mut value=window.width.unwrap_or(self.prefs.overlay_width(4));if ui.add(egui::DragValue::new(&mut value).range(180. ..=1200.).suffix(" px")).changed(){window.width=Some(value);}});
                        ui.separator();ui.weak(l.text("One active window. Each profile stores its own windows and blocks."));
                    }
                });
                ui.data_mut(|d|{
                    d.insert_temp(egui::Id::new("properties_content_size"),scroll.content_size);
                    d.insert_temp(egui::Id::new("properties_view_rect"),scroll.inner_rect);
                });
            });
        // A ComboBox is a separate popup layer, not a submenu of this inspector.
        // Its opening/selection clicks must not dismiss the inspector beneath it.
        if popup_was_open
            && popup_previous_selection == editor.selected
            && !child_popup_was_open
            && !egui::Popup::is_any_open(ui.ctx())
        {
            if ui.input(|input| input.key_pressed(egui::Key::Escape))
                || popup_response
                    .as_ref()
                    .is_some_and(|response| response.response.clicked_elsewhere())
            {
                popup_open = false;
            }
        }
        editor.popup = popup_open;
        if let Some(op) = operation {
            let nodes = window.scenes.entry(editor.scene.clone()).or_default();
            apply_operation(nodes, &mut editor.selected, op);
        }
        if draft != before {
            if draft.validate().is_ok() {
                if editor.undo.last() != Some(&before) {
                    editor.undo.push(before);
                }
                if editor.undo.len() > 100 {
                    editor.undo.remove(0);
                }
                editor.redo.clear();
            } else {
                let error = draft.validate().unwrap_err();
                #[cfg(test)]
                eprintln!("Editor operation rejected: {error}");
                draft = before;
                self.toasts.error(format!(
                    "{} {error}",
                    l.text("Cannot apply this block operation.")
                ));
            }
        }
        if undo && let Some(previous) = editor.undo.pop() {
            editor.redo.push(draft);
            draft = previous;
        }
        if redo && let Some(next) = editor.redo.pop() {
            editor.undo.push(draft);
            draft = next;
        }
        if apply {
            match draft.validate() {
                Ok(()) => {
                    let old_defaults = self.prefs.layouts.initial_state();
                    let defaults = draft.initial_state();
                    self.prefs
                        .block_state
                        .retain(|key, _| defaults.contains_key(key));
                    for (key, value) in defaults {
                        if old_defaults.get(&key) != Some(&value) {
                            self.prefs.block_state.insert(key, value);
                        } else {
                            self.prefs.block_state.entry(key).or_insert(value);
                        }
                    }
                    self.prefs.layouts = draft.clone();
                    self.toasts.success("Overlay layout applied");
                    ui.ctx().request_repaint();
                }
                Err(error) => self.toasts.error(error),
            }
        }
        editor.draft = Some(draft);
        self.overlay_editor = editor;
    }
}

fn view_controls(ui: &mut egui::Ui, window: &mut doc::Window, scene: &mut String) {
    use super::overlay_view_rules::{self as rules, GameEvent, ViewRule};
    let l = lang(ui);
    if !window.scenes.contains_key(scene) {
        *scene = window.scenes.keys().next().cloned().unwrap_or_default();
    }
    egui::ComboBox::from_id_salt("editor_scene")
        .width(110.)
        .truncate()
        .selected_text(l.text(rules::title(window, scene)))
        .show_ui(ui, |ui| {
            for id in window.scenes.keys() {
                ui.selectable_value(scene, id.clone(), l.text(rules::title(window, id)));
            }
        });
    let settings = desktop::icon_action(ui, "gear", l.text("View settings"), true);
    egui::Popup::menu(&settings)
        .width(340.)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let rule = window
                .view_rules
                .entry(scene.clone())
                .or_insert_with(|| ViewRule {
                    name: scene.clone(),
                    events: vec![],
                    priority: 200,
                });
            ui.strong(l.text("View settings"));
            ui.horizontal(|ui| {
                ui.label(l.text("Name"));
                ui.add(
                    egui::TextEdit::singleline(&mut rule.name)
                        .char_limit(64)
                        .desired_width(240.),
                );
            });
            ui.horizontal(|ui| {
                ui.label(l.text("View priority"));
                ui.add(egui::DragValue::new(&mut rule.priority).range(-1000..=1000));
            })
            .response
            .on_hover_text(l.text("When several views match, the highest priority wins."));
            ui.separator();
            ui.label(l.text("Show when any state matches"));
            egui::ScrollArea::vertical()
                .id_salt("view_states")
                .max_height(220.)
                .show(ui, |ui| {
                    egui::Grid::new("view_event_grid")
                        .num_columns(2)
                        .spacing([8., 3.])
                        .show(ui, |ui| {
                            for (i, event) in GameEvent::ALL.iter().enumerate() {
                                let mut enabled = rule.events.contains(event);
                                if ui
                                    .add_sized(
                                        [158., 22.],
                                        egui::Checkbox::new(&mut enabled, l.text(event.title())),
                                    )
                                    .on_hover_text(l.text(event.title()))
                                    .changed()
                                {
                                    if enabled {
                                        rule.events.push(*event);
                                    } else {
                                        rule.events.retain(|e| e != event);
                                    }
                                }
                                if i % 2 == 1 {
                                    ui.end_row();
                                }
                            }
                        });
                });
            ui.separator();
            ui.weak(l.text("No states selected: editor preview only."));
        });
    ui.menu_button("+", |ui| {
        if ui.button(l.text("New view")).clicked() && window.scenes.len() < 32 {
            let id = uuid::Uuid::new_v4().to_string();
            window.scenes.insert(id.clone(), vec![]);
            window.view_rules.insert(
                id.clone(),
                ViewRule {
                    name: l.text("New view").into(),
                    events: vec![],
                    priority: 200,
                },
            );
            *scene = id;
            ui.close();
        }
        if ui.button(l.text("Duplicate view")).clicked() && window.scenes.len() < 32 {
            let id = uuid::Uuid::new_v4().to_string();
            let mut nodes = window.scenes.get(scene).cloned().unwrap_or_default();
            // Remap references across the whole view, including between siblings.
            let mut root = Node::new("copy_root", "column", serde_json::json!({}));
            root.children = std::mem::take(&mut nodes);
            root.fresh_ids();
            nodes = root.children;
            let mut rule = window.view_rules.get(scene).cloned().unwrap_or(ViewRule {
                name: scene.clone(),
                events: vec![],
                priority: 200,
            });
            rule.name = format!("{} · {}", l.text(&rule.name), l.text("Copy"));
            rule.events.clear();
            window.scenes.insert(id.clone(), nodes);
            window.view_rules.insert(id.clone(), rule);
            *scene = id;
            ui.close();
        }
        if ui
            .add_enabled(
                window.scenes.len() > 1,
                egui::Button::new(l.text("Delete view")),
            )
            .clicked()
        {
            window.scenes.remove(scene);
            window.view_rules.remove(scene);
            *scene = window.scenes.keys().next().unwrap().clone();
            ui.close();
        }
    });
}

#[derive(Clone)]
struct LibraryPayload {
    node: Node,
    size: egui::Vec2,
}
fn library(ui: &mut egui::Ui, app: &mut BuddyApp, editor: &mut State, window: &doc::Window) {
    let l = lang(ui);
    ui.horizontal(|ui| {
        ui.strong(l.text("Block library"));
    });
    {
        ui.add(
            egui::TextEdit::singleline(&mut editor.palette_query)
                .hint_text(l.text("Search blocks"))
                .desired_width(ui.available_width()),
        );
        let filter = editor.palette_query.to_lowercase();
        egui::ScrollArea::vertical()
            .id_salt("library_groups")
            .max_height((ui.available_height() * 0.30).clamp(35., 160.))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for category in [
                    "Layout blocks",
                    "Game blocks",
                    "AI suggestions",
                    "Match screens",
                ] {
                    let plugins: Vec<_> = composer::plugins()
                        .filter(|p| {
                            p.category() == category
                                && (filter.is_empty()
                                    || format!("{} {}", l.text(p.title()), l.text(p.description()))
                                        .to_lowercase()
                                        .contains(&filter))
                        })
                        .collect();
                    if plugins.is_empty() {
                        continue;
                    }
                    egui::CollapsingHeader::new(l.text(category))
                        .id_salt(category)
                        .default_open(true)
                        .show(ui, |ui| {
                            for plugin in plugins {
                                let selected = editor
                                    .library_node
                                    .as_ref()
                                    .is_some_and(|n| n.plugin == plugin.key());
                                let label = format!(
                                    "{}  {}",
                                    crate::phosphor::glyph(plugin.icon()),
                                    l.text(plugin.title())
                                );
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 21.],
                                        egui::Button::selectable(selected, label)
                                            .truncate()
                                            .right_text(""),
                                    )
                                    .on_hover_text(l.text(plugin.description()))
                                    .clicked()
                                {
                                    editor.demo_height = 80.;
                                    editor.library_node = Some(Node::new(
                                        &uuid::Uuid::new_v4().to_string(),
                                        plugin.key(),
                                        plugin.defaults(),
                                    ));
                                }
                            }
                        });
                }
            });
        ui.separator();
    }
    let Some(node) = editor.library_node.as_mut() else {
        ui.weak(l.text("Select a block to try its settings and preview."));
        return;
    };
    let Some(plugin) = composer::plugin(&node.plugin) else {
        return;
    };
    ui.strong(l.text(plugin.title()))
        .on_hover_text(l.text(plugin.description()));
    let modes = samples::modes(plugin.key());
    if !modes.iter().any(|(key, _)| *key == editor.demo_mode) {
        editor.demo_mode = modes[0].0.into();
    }
    egui::ComboBox::from_id_salt("block_demo_state")
        .selected_text(
            l.text(
                modes
                    .iter()
                    .find(|(key, _)| *key == editor.demo_mode)
                    .unwrap()
                    .1,
            ),
        )
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for (key, title) in modes {
                ui.selectable_value(&mut editor.demo_mode, (*key).into(), l.text(title));
            }
        });
    let available =
        window.width.unwrap_or(app.prefs.overlay_width(4)) - 2. * app.prefs.panel_margin() - 1.4;
    let natural_width = plugin
        .preferred_width_for(&node.settings, available)
        .unwrap_or(available);
    let height = editor
        .demo_height
        .clamp(36., 140.)
        .min((ui.available_height() - 58.).max(24.));
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    ui.weak(format!(
        "{:.0} × {:.0} px · {}",
        natural_width,
        (editor.demo_height - 10.).max(20.),
        l.text("Drag preview to add")
    ));
    let snapshot = std::sync::Arc::new(samples::scenario(&editor.demo_mode));
    let data = egui::ScrollArea::vertical()
        .id_salt(("library_details", plugin.key()))
        .max_height((ui.available_height() - 6.).max(1.))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            plugin.inspect(ui, &mut node.settings);
            for input in plugin.contract().inputs {
                ui.label(l.text(input.title));
                let source = node.inputs.entry(input.key.into()).or_default();
                ui.push_id(input.key, |ui| {
                    conditions::source_picker(ui, window, source)
                });
            }
            let mut demo_window = window.clone();
            demo_window
                .scenes
                .insert("library_demo".into(), vec![node.clone()]);
            let demo_window = samples::prepare(&demo_window);
            let data = super::overlay_contract::Evaluation::new(&demo_window, Some(&snapshot));
            ui.separator();
            ui.weak(l.text("Published values"));
            if let Some(output) = data.blocks.get(&node.id) {
                for port in plugin.contract().outputs {
                    let value = output
                        .fields
                        .get(port.key)
                        .map(|v| match v {
                            super::overlay_contract::Scalar::Bool(v) => v.to_string(),
                            super::overlay_contract::Scalar::Number(v) => format!("{v:.2}"),
                            super::overlay_contract::Scalar::Text(v) => l
                                .text(match v.as_str() {
                                    "upper_pit" => "Upper pit",
                                    "lower_pit" => "Lower pit",
                                    "moving_upper" => "Moving to upper pit",
                                    "moving_lower" => "Moving to lower pit",
                                    "dead" if plugin.key() == "roshan" => "Roshan defeated",
                                    "stale" => "Stale data",
                                    "unavailable" => "No data",
                                    _ => v,
                                })
                                .to_owned(),
                        })
                        .unwrap_or_else(|| l.text("Unknown").into());
                    ui.horizontal(|ui| {
                        ui.label(l.text(port.title));
                        ui.weak(value);
                    });
                }
            }
            data
        })
        .inner;
    let mut demo_window = window.clone();
    demo_window
        .scenes
        .insert("library_demo".into(), vec![node.clone()]);
    let demo_window = samples::prepare(&demo_window);
    let mut pause = pause_review::PauseReview::sample();
    let mut state = std::mem::take(&mut editor.preview_state);
    let compact = app.prefs.compact;
    let mut cx = RenderContext {
        app,
        snapshot: Some(snapshot),
        pause: &mut pause,
        state: &mut state,
        namespace: format!("library/{}", node.id),
        interactive: true,
        playback: false,
        preview: true,
        editing: false,
        compact,
        expanded: true,
        fraction: 1.,
        note_corner: None,
        rects: vec![],
        layers: vec![],
        root_layer: None,
        intrinsic: Default::default(),
        origins: Default::default(),
        layout_rects: Default::default(),
        data,
    };
    ui.painter()
        .rect_filled(rect, 4., Color32::from_rgb(12, 19, 28));
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt("library_render").max_rect(
        egui::Rect::from_min_size(
            rect.min + egui::vec2(5., 5.),
            egui::vec2(natural_width, 10000.),
        ),
    ));
    child.set_width(natural_width);
    child.set_clip_rect(rect.shrink(4.));
    composer::render(&mut child, &demo_window, "library_demo", &mut cx);
    let size = egui::vec2(natural_width, child.min_rect().height().max(20.));
    editor.demo_height = size.y + 10.;
    editor.preview_state = state;
    let response = ui.interact(rect, ui.id().with("library_drag"), egui::Sense::drag());
    ui.ctx().data_mut(|d| {
        d.insert_temp(egui::Id::new("library_demo_rect"), rect);
        d.insert_temp(egui::Id::new("library_demo_size"), size);
    });
    response.dnd_set_drag_payload(LibraryPayload {
        node: node.clone(),
        size,
    });
}

fn add_profile(workspace: &mut Workspace, demo: bool, l: Language) {
    if workspace.profiles.len() >= 32 {
        return;
    }
    let prefix = if demo { "Copy" } else { l.text("New profile") };
    let number = workspace
        .profiles
        .iter()
        .filter_map(|p| {
            p.name
                .strip_prefix(&format!("{prefix} "))
                .and_then(|s| s.parse::<u32>().ok())
        })
        .max()
        .unwrap_or(0)
        + 1;
    let mut profile = Workspace::default().profiles.remove(0);
    profile.id = uuid::Uuid::new_v4().to_string();
    profile.name = format!("{prefix} {number}");
    if !demo {
        let window = &mut profile.windows[0];
        window.scenes = BTreeMap::from([(
            "main_view".into(),
            vec![Node::new(
                "canvas",
                "canvas",
                serde_json::json!({"height":120.}),
            )],
        )]);
        window.view_rules = BTreeMap::from([(
            "main_view".into(),
            super::overlay_view_rules::ViewRule {
                name: l.text("Main view").into(),
                events: vec![super::overlay_view_rules::GameEvent::Fallback],
                priority: 0,
            },
        )]);
    }
    workspace.active = profile.id.clone();
    workspace.profiles.push(profile);
}

fn paint_guides(
    ui: &mut egui::Ui,
    rects: &[(String, egui::Rect)],
    bounds: egui::Rect,
    guides: &[(bool, f32)],
    zoom: f32,
) {
    for (_, rect) in rects {
        ui.painter().rect_stroke(
            *rect,
            1.,
            egui::Stroke::new(0.7 / zoom, GREEN.gamma_multiply(0.3)),
            egui::StrokeKind::Inside,
        );
    }
    for offset in [0., 8.] {
        ui.painter().rect_stroke(
            bounds.shrink(offset),
            0.,
            egui::Stroke::new(0.7 / zoom, GREEN.gamma_multiply(0.4)),
            egui::StrokeKind::Inside,
        );
    }
    for &(vertical, line) in guides {
        if vertical {
            ui.painter()
                .vline(line, bounds.y_range(), egui::Stroke::new(1. / zoom, GREEN));
        } else {
            ui.painter()
                .hline(bounds.x_range(), line, egui::Stroke::new(1. / zoom, GREEN));
        }
    }
}

fn has_row_parent(nodes: &[Node], id: &str) -> bool {
    nodes.iter().any(|node| {
        (node.plugin == "row" && node.children.iter().any(|child| child.id == id))
            || has_row_parent(&node.children, id)
    })
}

fn panel(ui: &mut egui::Ui, width: f32, height: f32, id: &str, draw: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            ui.set_height(height);
            let response = egui::Frame::new()
                .fill(desktop::SURFACE)
                .corner_radius(4)
                .inner_margin(5)
                .show(ui, |ui| {
                    ui.set_width(width - 10.);
                    ui.set_min_height(height - 10.);
                    ui.set_max_height(height - 10.);
                    ui.push_id(id, draw);
                });
            ui.data_mut(|d| {
                d.insert_temp(egui::Id::new(("editor_panel", id)), response.response.rect)
            });
        },
    );
}

enum Operation {
    FreeScene(Vec<Node>),
    Delete,
    Duplicate,
    Order(isize),
    Move(String, Option<String>),
    Place(String, String, bool),
}

fn apply_operation(nodes: &mut Vec<Node>, selected: &mut Option<String>, op: Operation) {
    match op {
        Operation::FreeScene(replacement) => {
            *selected = replacement
                .first()
                .and_then(|n| n.children.last())
                .map(|n| n.id.clone());
            *nodes = replacement;
        }
        Operation::Delete => {
            if let Some(id) = selected.take() {
                doc::remove(nodes, &id);
            }
        }
        Operation::Duplicate => {
            if let Some(mut copy) = selected.as_deref().and_then(|id| doc::find(nodes, id)) {
                copy.fresh_ids();
                *selected = Some(copy.id.clone());
                nodes.push(copy);
            }
        }
        Operation::Order(delta) => {
            if let Some(id) = selected {
                doc::reorder(nodes, id, delta);
            }
        }
        Operation::Place(id, target, after) => {
            if id == target {
                return;
            }
            let Some(subtree) = doc::find(nodes, &id) else {
                return;
            };
            if subtree.find(&target).is_some() {
                return;
            }
            let Some(node) = doc::remove(nodes, &id) else {
                return;
            };
            fn insert(
                nodes: &mut Vec<Node>,
                target: &str,
                node: &mut Option<Node>,
                after: bool,
            ) -> bool {
                if let Some(index) = nodes.iter().position(|n| n.id == target) {
                    nodes.insert(index + usize::from(after), node.take().unwrap());
                    return true;
                }
                nodes
                    .iter_mut()
                    .any(|n| insert(&mut n.children, target, node, after))
            }
            let mut node = Some(node);
            if !insert(nodes, &target, &mut node, after) {
                nodes.push(node.unwrap());
            }
        }
        Operation::Move(id, target) => {
            let Some(subtree) = doc::find(nodes, &id) else {
                return;
            };
            if target.as_ref().is_some_and(|t| subtree.find(t).is_some()) {
                return;
            }
            if target.as_ref().is_some_and(|t| {
                doc::find(nodes, t)
                    .is_none_or(|n| !composer::plugin(&n.plugin).is_some_and(|p| p.container()))
            }) {
                return;
            }
            let Some(node) = doc::remove(nodes, &id) else {
                return;
            };
            if let Some(parent) = target.as_deref().and_then(|t| doc::find_mut(nodes, t)) {
                parent.children.push(node);
            } else {
                nodes.push(node);
            }
        }
    }
}

fn tree(
    ui: &mut egui::Ui,
    nodes: &[Node],
    depth: usize,
    selected: &mut Option<String>,
    operation: &mut Option<Operation>,
    popup: &mut bool,
    anchor: &mut egui::Rect,
) {
    tree_rows(ui, nodes, nodes, depth, selected, operation, popup, anchor);
}

fn tree_rows(
    ui: &mut egui::Ui,
    all: &[Node],
    nodes: &[Node],
    depth: usize,
    selected: &mut Option<String>,
    operation: &mut Option<Operation>,
    popup: &mut bool,
    anchor: &mut egui::Rect,
) {
    let l = lang(ui);
    for node in nodes {
        ui.horizontal(|ui| {
            ui.add_space(depth as f32 * 10.);
            ui.add(
                egui::Label::new(crate::phosphor::glyph("dots-three")).sense(egui::Sense::drag()),
            )
            .dnd_set_drag_payload(node.id.clone());
            let plugin = composer::plugin(&node.plugin).unwrap();
            let title = if node.name.is_empty() {
                node.settings["title"].as_str().unwrap_or(plugin.title())
            } else {
                &node.name
            };
            let response = ui.add_sized(
                [ui.available_width().max(24.), 22.],
                egui::Button::selectable(
                    selected.as_ref() == Some(&node.id),
                    RichText::new(format!(
                        "{}  {}",
                        crate::phosphor::glyph(plugin.icon()),
                        l.text(title)
                    ))
                    .color(if node.enabled {
                        ui.visuals().text_color()
                    } else {
                        MUTED
                    }),
                )
                .truncate()
                .right_text("")
                .sense(egui::Sense::click_and_drag()),
            );
            response.dnd_set_drag_payload(node.id.clone());
            if response.drag_started() {
                *selected = Some(node.id.clone());
                *popup = false;
            }
            if response.clicked() {
                *selected = Some(node.id.clone());
                *popup = true;
                *anchor = response.rect;
            }
            if let Some(source) = response.dnd_hover_payload::<String>() {
                let point = ui
                    .input(|i| i.pointer.hover_pos())
                    .unwrap_or(response.rect.center());
                let fraction = (point.y - response.rect.top()) / response.rect.height().max(1.);
                if let Some(placement) = drag::tree_target(
                    all,
                    &source,
                    node,
                    fraction >= 0.5,
                    (0.25..=0.75).contains(&fraction),
                ) {
                    if matches!(placement, drag::Placement::Into(_)) {
                        ui.painter()
                            .rect_filled(response.rect, 3., GREEN.gamma_multiply(0.18));
                        ui.painter().rect_stroke(
                            response.rect,
                            3.,
                            egui::Stroke::new(1.5_f32, GREEN),
                            egui::StrokeKind::Inside,
                        );
                    } else {
                        ui.painter().hline(
                            response.rect.x_range(),
                            if fraction >= 0.5 {
                                response.rect.bottom()
                            } else {
                                response.rect.top()
                            },
                            egui::Stroke::new(2_f32, GREEN),
                        );
                    }
                    if ui.input(|i| i.pointer.any_released()) {
                        *operation = Some(match placement {
                            drag::Placement::Into(parent) => {
                                Operation::Move((*source).clone(), parent)
                            }
                            drag::Placement::Beside { target, after, .. } => {
                                Operation::Place((*source).clone(), target, after)
                            }
                        });
                        *popup = false;
                        egui::DragAndDrop::clear_payload(ui.ctx());
                    }
                } else {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
                }
            }
        });
        tree_rows(
            ui,
            all,
            &node.children,
            depth + 1,
            selected,
            operation,
            popup,
            anchor,
        );
    }
}

fn container_targets(nodes: &[Node], subtree: &Node) -> Vec<(String, String)> {
    let mut result = vec![];
    for node in nodes {
        if subtree.find(&node.id).is_some() {
            continue;
        }
        if composer::plugin(&node.plugin).is_some_and(|p| p.container()) {
            result.push((
                node.id.clone(),
                node.settings["title"]
                    .as_str()
                    .unwrap_or(composer::plugin(&node.plugin).unwrap().title())
                    .into(),
            ));
        }
        result.extend(container_targets(&node.children, subtree));
    }
    result
}

pub(super) fn sample_snapshot() -> UiSnapshot {
    samples::snapshot()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, Rect, Vec2};

    #[test]
    fn new_profiles_are_empty_and_demo_copies_are_numbered_from_the_stock_layout() {
        let mut workspace = Workspace::default();
        workspace.profiles[0].windows[0]
            .scenes
            .get_mut("match")
            .unwrap()
            .clear();
        add_profile(&mut workspace, false, Language::English);
        let profile = workspace.active_profile();
        assert_eq!(profile.windows.len(), 1);
        let window = &profile.windows[0];
        assert_eq!(window.scenes.len(), 1);
        assert_eq!(window.scenes["main_view"][0].plugin, "canvas");
        assert!(window.scenes["main_view"][0].children.is_empty());
        assert!(workspace.ai_tasks().is_empty());
        add_profile(&mut workspace, true, Language::English);
        assert_eq!(workspace.active_profile().name, "Copy 1");
        assert_eq!(
            workspace.active_window().scenes,
            Workspace::default().active_window().scenes
        );
        add_profile(&mut workspace, true, Language::English);
        assert_eq!(workspace.active_profile().name, "Copy 2");
        assert!(workspace.validate().is_ok());
    }

    #[test]
    fn roshan_library_renders_all_states_with_stable_height() {
        for language in [Language::English, Language::Russian] {
            let (mut app, commands, _dir) = super::super::review_layout_tests::archived_app();
            app.open_overlay_editor();
            app.overlay_editor.library_node =
                Some(Node::new("demo_roshan", "roshan", serde_json::json!({})));
            let ctx = context(language);
            for (mode, title) in samples::modes("roshan") {
                app.overlay_editor.demo_mode = (*mode).into();
                for _ in 0..3 {
                    editor_frame(&ctx, &mut app, vec![]);
                }
                let output = editor_frame(&ctx, &mut app, vec![]);
                let texts = text(&output);
                let expected = language.text(if *mode == "offline" { "No data" } else { title });
                assert!(
                    texts.iter().any(|(t, _)| t.ends_with(expected)),
                    "{mode}: {texts:?}"
                );
                assert!(
                    texts
                        .iter()
                        .any(|(t, _)| t == crate::phosphor::glyph("skull"))
                );
                let size: Vec2 =
                    ctx.data(|d| d.get_temp(egui::Id::new("library_demo_size")).unwrap());
                assert!((size.y - 22.).abs() < 1., "{mode}: {size:?}");
            }
            assert!(commands.try_iter().next().is_none());
        }
    }

    #[test]
    fn roshan_demo_modes_use_live_contract_without_changing_document() {
        use super::super::overlay_contract::{Evaluation, Scalar};
        let mut window = Workspace::default().active_window().clone();
        window.scenes.insert(
            "demo".into(),
            vec![Node::new("r", "roshan", serde_json::json!({}))],
        );
        let saved = window.clone();
        for (mode, _) in samples::modes("roshan") {
            let snapshot = samples::scenario(mode);
            let evaluated = Evaluation::new(&window, Some(&snapshot));
            let output = &evaluated.blocks["r"].fields;
            match *mode {
                "offline" | "stale" | "game_clock" | "respawn_possible" => {
                    assert!(!output.contains_key("location"))
                }
                mode => assert_eq!(
                    output["location"],
                    Scalar::Text(if mode == "roshan_dead" { "dead" } else { mode }.into())
                ),
            }
        }
        assert_eq!(window, saved);
    }

    #[test]
    fn demo_keeps_intrinsic_icon_dimensions_and_actual_size_preview() {
        let (mut app, commands, _dir) = super::super::review_layout_tests::archived_app();
        app.open_overlay_editor();
        app.overlay_editor.library_node = Some(Node::new(
            "demo_connection",
            "connection",
            serde_json::json!({}),
        ));
        let ctx = context(Language::English);
        for _ in 0..5 {
            editor_frame(&ctx, &mut app, vec![]);
        }
        let size: Vec2 = ctx.data(|d| d.get_temp(egui::Id::new("library_demo_size")).unwrap());
        assert_eq!(size, egui::vec2(11., 20.));
        assert!((app.overlay_editor.zoom - app.prefs.scale()).abs() < 0.01);
        assert!(commands.try_iter().next().is_none());
        app.overlay_editor.library_node = Some(Node::new(
            "square_roshan",
            "roshan",
            serde_json::json!({"appearance":"square"}),
        ));
        for _ in 0..4 {
            editor_frame(&ctx, &mut app, vec![]);
        }
        let size: Vec2 = ctx.data(|d| d.get_temp(egui::Id::new("library_demo_size")).unwrap());
        assert_eq!(size, egui::vec2(22., 22.));
    }

    #[test]
    fn configured_library_demo_creates_a_copy_on_drop_and_cancels_outside() {
        for cancel in [false, true] {
            let (mut app, commands, _dir) = super::super::review_layout_tests::archived_app();
            app.open_overlay_editor();
            app.overlay_editor.library_node = Some(Node::new(
                "demo_text",
                "text",
                serde_json::json!({"text":"Custom demo"}),
            ));
            let ctx = context(Language::English);
            for _ in 0..5 {
                editor_frame(&ctx, &mut app, vec![]);
            }
            let demo: Rect = ctx.data(|d| d.get_temp(egui::Id::new("library_demo_rect")).unwrap());
            let original = app.overlay_editor.draft.clone().unwrap();
            let target = app.overlay_editor.rects["players"].center();
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                pressed,
                button: egui::PointerButton::Primary,
                modifiers: Default::default(),
            };
            let source = demo.center();
            editor_frame(
                &ctx,
                &mut app,
                vec![egui::Event::PointerMoved(source), button(source, true)],
            );
            editor_frame(
                &ctx,
                &mut app,
                vec![egui::Event::PointerMoved(source + egui::vec2(12., 0.))],
            );
            assert!(
                egui::DragAndDrop::payload::<LibraryPayload>(&ctx).is_some(),
                "Demo must initiate a drag"
            );
            editor_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(target)]);
            assert!(app.overlay_editor.free_drag.is_some());
            let destination = if cancel { egui::pos2(5., 5.) } else { target };
            editor_frame(
                &ctx,
                &mut app,
                vec![
                    egui::Event::PointerMoved(destination),
                    button(destination, false),
                ],
            );
            if cancel {
                assert_eq!(app.overlay_editor.draft.as_ref().unwrap(), &original);
            } else {
                let draft = app.overlay_editor.draft.as_ref().unwrap();
                let nodes = &draft.active_window().scenes["match"];
                assert_eq!(nodes[0].plugin, "canvas");
                let copy = nodes[0].children.last().unwrap();
                assert_ne!(copy.id, "demo_text");
                assert_eq!(copy.settings["text"], "Custom demo");
                assert!(copy.placement.is_some());
                assert_eq!(app.overlay_editor.undo.last(), Some(&original));
                assert!(draft.validate().is_ok());
            }
            assert!(commands.try_iter().next().is_none());
            assert_eq!(app.prefs.layouts, original);
        }
    }

    #[test]
    fn column_width_and_row_alignment_match_visible_content() {
        for alignment in ["start", "center", "end"] {
            let (mut app, commands, _dir) = super::super::review_layout_tests::archived_app();
            app.open_overlay_editor();
            let mut column = Node::new("narrow", "column", serde_json::json!({}));
            column.width = Some(120.);
            column
                .children
                .push(Node::new("party_sample", "party", serde_json::json!({})));
            let mut row = Node::new(
                "aligned",
                "row",
                serde_json::json!({"layout_align_y":alignment}),
            );
            row.children = vec![
                column,
                Node::new("status_sample", "connection", serde_json::json!({})),
            ];
            app.overlay_editor.draft.as_mut().unwrap().profiles[0].windows[0]
                .scenes
                .insert("match".into(), vec![row]);
            let ctx = context(Language::English);
            for _ in 0..5 {
                editor_frame(&ctx, &mut app, vec![]);
            }
            let rects = &app.overlay_editor.rects;
            let column = rects["narrow"];
            let status = rects["status_sample"];
            assert!(column.width() < rects["aligned"].width() * 0.7);
            let expected = match alignment {
                "center" => column.center().y,
                "end" => column.bottom() - status.height() / 2.,
                _ => column.top() + status.height() / 2.,
            };
            assert!(
                (status.center().y - expected).abs() < 2.,
                "{alignment}: {column:?} / {status:?}"
            );
            assert!(commands.try_iter().next().is_none());
        }
    }

    #[test]
    fn root_column_honors_width_and_report_migration_does_not_restore_deleted_block() {
        let mut workspace = Workspace::default();
        workspace.version = 1;
        doc::remove(
            workspace.profiles[0].windows[0]
                .scenes
                .get_mut("match")
                .unwrap(),
            "report_button",
        );
        workspace.upgrade_legacy();
        assert_eq!(workspace.version, doc::VERSION);
        let footer = doc::find(&workspace.active_window().scenes["match"], "footer").unwrap();
        let report = footer
            .children
            .iter()
            .find(|n| n.plugin == "report_button")
            .unwrap()
            .id
            .clone();
        doc::remove(
            workspace.profiles[0].windows[0]
                .scenes
                .get_mut("match")
                .unwrap(),
            &report,
        );
        workspace.upgrade_legacy();
        assert!(doc::find(&workspace.active_window().scenes["match"], &report).is_none());
        let (mut app, _, _dir) = super::super::review_layout_tests::archived_app();
        app.open_overlay_editor();
        let mut column = Node::new(
            "root_column",
            "column",
            serde_json::json!({"layout_align_x":"end"}),
        );
        column.width = Some(100.);
        column.children.push(Node::new(
            "root_text",
            "text",
            serde_json::json!({"text":"Note"}),
        ));
        app.overlay_editor.draft.as_mut().unwrap().profiles[0].windows[0]
            .scenes
            .insert("match".into(), vec![column]);
        let ctx = context(Language::English);
        for _ in 0..4 {
            editor_frame(&ctx, &mut app, vec![]);
        }
        let rects = &app.overlay_editor.rects;
        assert!((rects["root_column"].width() - rects["root_text"].width()).abs() < 1.);
        assert!((rects["root_column"].left() - rects["root_text"].left()).abs() < 1.);
    }

    #[test]
    fn sample_blocks_have_outputs_without_altering_saved_bindings() {
        use super::super::overlay_contract::{Evaluation, Scalar};
        let mut workspace = doc::Workspace::default();
        let window = &mut workspace.profiles[0].windows[0];
        for key in ["roshan", "signal", "combat_combo"] {
            window.scenes.get_mut("match").unwrap().push(Node::new(
                key,
                key,
                serde_json::json!({}),
            ));
        }
        let snapshot = sample_snapshot();
        let prepared = samples::prepare(window);
        let evaluation = Evaluation::new(&prepared, Some(&snapshot));
        assert_eq!(
            evaluation.blocks["roshan"].fields["location"],
            Scalar::Text("upper_pit".into())
        );
        assert_eq!(
            evaluation.blocks["signal"].fields["value"],
            Scalar::Number(340.)
        );
        assert!(
            doc::find(&window.scenes["match"], "signal")
                .unwrap()
                .inputs
                .is_empty()
        );
        assert_eq!(snapshot.teammates.len(), 2);
        assert_eq!(
            snapshot.live.as_ref().unwrap()["dk2b_draft"]
                .as_object()
                .unwrap()
                .len(),
            10
        );
        assert_eq!(snapshot.overlay_plan.as_ref().unwrap().combo.len(), 3);
    }

    fn context(language: Language) -> egui::Context {
        let ctx = egui::Context::default();
        super::super::install_font(&ctx);
        crate::i18n::install(&ctx, language);
        ctx
    }
    fn text(output: &egui::FullOutput) -> Vec<(String, Pos2)> {
        output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.job.text.clone(), t.pos)),
                _ => None,
            })
            .collect()
    }

    fn editor_frame(
        ctx: &egui::Context,
        app: &mut BuddyApp,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1104., 680.))),
            events,
            ..Default::default()
        };
        input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(1.25);
        ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.overlay_editor_page(ui));
        })
    }

    #[test]
    fn canvas_rasterizes_at_zoom_density_and_popover_uses_desktop_density() {
        let (mut app, _commands, _dir) = super::super::review_layout_tests::archived_app();
        app.open_overlay_editor();
        app.overlay_editor.scene_initialized = true;
        let ctx = context(Language::English);
        for _ in 0..3 {
            editor_frame(&ctx, &mut app, vec![]);
        }
        app.overlay_editor.popup = true;
        for _ in 0..2 {
            editor_frame(&ctx, &mut app, vec![]);
        }
        let output = editor_frame(&ctx, &mut app, vec![]);
        let density = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text == label => {
                        Some(t.galley.pixels_per_point)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}: {:?}", text(&output)))
        };
        assert!(density("GPM 228") > 1.25);
        assert_eq!(density("Overlay editor"), 1.25);
        assert_eq!(density("Resource bars"), 1.25);
        assert_eq!(output.pixels_per_point, 1.25);
    }

    #[test]
    fn overlapping_nested_blocks_pick_the_front_layer_after_reordering() {
        for zoom in [80, 180] {
            let (mut app, _, _dir) = super::super::review_layout_tests::archived_app();
            app.open_overlay_editor();
            app.prefs.scale_percent = [zoom, zoom];
            let mut root = Node::new("canvas", "canvas", serde_json::json!({"height":160.}));
            let mut nested = Node::new("nested", "canvas", serde_json::json!({"height":100.}));
            nested.placement = Some(doc::Placement {
                position: [0., 0.],
                size: [200., 100.],
                content_size: Some([200., 100.]),
            });
            for (id, plugin, position, size) in [
                ("farm", "farm", [10., 10.], [80., 20.]),
                ("roshan", "roshan", [5., 5.], [124., 22.]),
            ] {
                let mut node = Node::new(id, plugin, serde_json::json!({}));
                node.placement = Some(doc::Placement {
                    position,
                    size,
                    content_size: Some(size),
                });
                nested.children.push(node);
            }
            root.children.push(nested);
            app.overlay_editor.draft.as_mut().unwrap().profiles[0].windows[0]
                .scenes
                .insert("match".into(), vec![root]);
            let ctx = context(Language::English);
            for expected in ["roshan", "farm"] {
                app.overlay_editor.popup = false;
                for _ in 0..4 {
                    editor_frame(&ctx, &mut app, vec![]);
                }
                let output = editor_frame(&ctx, &mut app, vec![]);
                let index = |label: &str| {
                    output.shapes.iter().position(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.job.text == label)).unwrap()
                };
                assert_eq!(
                    index("GPM 228") < index(crate::phosphor::glyph("skull")),
                    expected == "roshan"
                );
                let at = app.overlay_editor.rects["farm"].center();
                let button = |pressed| egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                };
                editor_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]);
                editor_frame(&ctx, &mut app, vec![button(true)]);
                editor_frame(&ctx, &mut app, vec![button(false)]);
                assert_eq!(
                    app.overlay_editor.selected.as_deref(),
                    Some(expected),
                    "zoom={zoom}"
                );
                assert!(app.overlay_editor.popup);
                if expected == "roshan" {
                    let mut selected = Some("roshan".into());
                    let nodes = app.overlay_editor.draft.as_mut().unwrap().profiles[0].windows[0]
                        .scenes
                        .get_mut("match")
                        .unwrap();
                    apply_operation(nodes, &mut selected, Operation::Order(isize::MIN));
                }
            }
        }
    }

    #[test]
    fn corner_drag_scales_text_and_icons_and_escape_restores_the_document() {
        for cancel in [false, true] {
            let (mut app, _, _dir) = super::super::review_layout_tests::archived_app();
            app.open_overlay_editor();
            app.prefs.scale_percent = [100, 100];
            let mut canvas = Node::new("canvas", "canvas", serde_json::json!({"height":160.}));
            let mut roshan = Node::new("roshan", "roshan", serde_json::json!({}));
            roshan.placement = Some(doc::Placement {
                position: [10., 10.],
                size: [180., 32.],
                content_size: Some([180., 32.]),
            });
            canvas.children.push(roshan);
            app.overlay_editor.draft.as_mut().unwrap().profiles[0].windows[0]
                .scenes
                .insert("match".into(), vec![canvas]);
            app.overlay_editor.selected = Some("roshan".into());
            let ctx = context(Language::English);
            for _ in 0..4 {
                editor_frame(&ctx, &mut app, vec![]);
            }
            let saved = app.overlay_editor.draft.clone().unwrap();
            let before = app.overlay_editor.rects["roshan"];
            let source = before.right_bottom();
            let target = before.min + before.size() * 0.5;
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            editor_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(source)]);
            editor_frame(&ctx, &mut app, vec![button(source, true)]);
            editor_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(target)]);
            assert!(app.overlay_editor.free_resize.is_some());
            if cancel {
                editor_frame(
                    &ctx,
                    &mut app,
                    vec![egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Default::default(),
                    }],
                );
                editor_frame(&ctx, &mut app, vec![button(target, false)]);
                assert_eq!(app.overlay_editor.draft.as_ref().unwrap(), &saved);
            } else {
                editor_frame(&ctx, &mut app, vec![button(target, false)]);
                for _ in 0..3 {
                    editor_frame(&ctx, &mut app, vec![]);
                }
                let after = app.overlay_editor.rects["roshan"];
                assert!(
                    (after.width() / before.width() - 0.5).abs() < 0.02,
                    "{before:?} -> {after:?}"
                );
                assert!((after.height() / before.height() - 0.5).abs() < 0.02);
                let output = editor_frame(&ctx, &mut app, vec![]);
                let skull = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t)
                            if t.galley.job.text == crate::phosphor::glyph("skull") =>
                        {
                            Some(t.visual_bounding_rect())
                        }
                        _ => None,
                    })
                    .unwrap();
                assert!(
                    after.expand(1.).contains_rect(skull),
                    "{after:?}, {skull:?}"
                );
                assert!(skull.height() <= 16., "Icon did not scale: {skull:?}");
                // Picking the scaled block must use its visible coordinates.
                let at = after.center();
                editor_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(at)]);
                editor_frame(&ctx, &mut app, vec![button(at, true)]);
                editor_frame(&ctx, &mut app, vec![button(at, false)]);
                assert_eq!(app.overlay_editor.selected.as_deref(), Some("roshan"));
                assert!(app.overlay_editor.popup);
                assert_eq!(app.overlay_editor.undo.last(), Some(&saved));
            }
        }
    }

    #[test]
    fn direct_canvas_drag_moves_draft_button_out_of_the_status_bar() {
        let (mut app, _commands, _dir) = super::super::review_layout_tests::archived_app();
        app.open_overlay_editor();
        let ctx = context(Language::English);
        for _ in 0..3 {
            editor_frame(&ctx, &mut app, vec![]);
        }
        let before_players = app.overlay_editor.rects["players"];
        let before_farm = app.overlay_editor.rects["farm"];
        let source = app.overlay_editor.rects["draft_button"].center();
        let target = app.overlay_editor.rects["players"].center_top() + egui::vec2(0., 2.);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        editor_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(source)]);
        editor_frame(&ctx, &mut app, vec![button(source, true)]);
        editor_frame(
            &ctx,
            &mut app,
            vec![egui::Event::PointerMoved(source + egui::vec2(0., -15.))],
        );
        editor_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(target)]);
        assert!(
            app.overlay_editor.free_drag.is_some(),
            "Drag did not begin: source={source:?}, target={target:?}, selected={:?}",
            app.overlay_editor.selected
        );
        editor_frame(&ctx, &mut app, vec![button(target, false)]);
        let nodes = &app
            .overlay_editor
            .draft
            .as_ref()
            .unwrap()
            .active_window()
            .scenes["match"];
        assert_eq!(nodes[0].plugin, "canvas");
        assert!(
            nodes[0]
                .children
                .iter()
                .any(|n| n.id == "draft_button" && n.placement.is_some())
        );
        assert!(
            !doc::find(nodes, "footer")
                .unwrap()
                .children
                .iter()
                .any(|n| n.id == "draft_button")
        );
        for _ in 0..3 {
            editor_frame(&ctx, &mut app, vec![]);
        }
        for (id, before) in [("players", before_players), ("farm", before_farm)] {
            let after = app.overlay_editor.rects[id];
            assert!(
                (before.min - after.min).length() < 1.
                    && (before.size() - after.size()).length() < 1.,
                "Free placement moved {id}: {before:?} -> {after:?}"
            );
        }
    }
    #[test]
    fn clicking_a_block_edits_in_a_popover_without_applying_or_reflowing_the_canvas() {
        let (mut app, _commands, _dir) = super::super::review_layout_tests::archived_app();
        app.open_overlay_editor();
        let ctx = context(Language::English);
        for _ in 0..3 {
            editor_frame(&ctx, &mut app, vec![]);
        }
        let canvas: Rect = ctx.data(|d| {
            d.get_temp(egui::Id::new(("editor_panel", "editor_canvas")))
                .unwrap()
        });
        let at = app.overlay_editor.rects["players"].center();
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let click = |app: &mut BuddyApp, pos| {
            editor_frame(
                &ctx,
                app,
                vec![egui::Event::PointerMoved(pos), button(pos, true)],
            );
            editor_frame(&ctx, app, vec![button(pos, false)])
        };
        click(&mut app, at);
        assert!(app.overlay_editor.popup);
        editor_frame(&ctx, &mut app, vec![]);
        let output = editor_frame(&ctx, &mut app, vec![]);
        let field = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == "Resource bars" => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap();
        click(&mut app, field);
        assert!(
            app.overlay_editor.popup,
            "Editing a checkbox must not close properties"
        );
        let draft = app.overlay_editor.draft.as_ref().unwrap();
        assert_eq!(
            doc::find(&draft.active_window().scenes["match"], "players")
                .unwrap()
                .settings["bars"],
            false
        );
        assert_eq!(
            doc::find(
                &app.prefs.layouts.active_window().scenes["match"],
                "players"
            )
            .unwrap()
            .settings["bars"],
            true
        );
        assert_eq!(
            canvas,
            ctx.data(|d| d
                .get_temp::<Rect>(egui::Id::new(("editor_panel", "editor_canvas")))
                .unwrap())
        );
    }

    #[test]
    fn compact_properties_fit_without_scrolling_and_nested_choices_keep_them_open() {
        for language in [Language::English, Language::Russian] {
            let (mut app, _commands, _dir) = super::super::review_layout_tests::archived_app();
            app.open_overlay_editor();
            app.overlay_editor.selected = Some("footer".into());
            let draft = app.overlay_editor.draft.as_mut().unwrap();
            doc::find_mut(
                draft.profiles[0].windows[0]
                    .scenes
                    .get_mut("match")
                    .unwrap(),
                "footer",
            )
            .unwrap()
            .condition = Some(Default::default());
            let ctx = context(language);
            let frame = |app: &mut BuddyApp, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640., 480.))),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| app.overlay_editor_page(ui));
                    },
                )
            };
            for _ in 0..3 {
                frame(&mut app, vec![]);
            }
            app.overlay_editor.popup = true;
            for _ in 0..3 {
                frame(&mut app, vec![]);
            }
            let output = frame(&mut app, vec![]);
            let content: Vec2 = ctx.data(|d| {
                d.get_temp(egui::Id::new("properties_content_size"))
                    .unwrap()
            });
            let view: Rect =
                ctx.data(|d| d.get_temp(egui::Id::new("properties_view_rect")).unwrap());
            assert!(
                content.y <= view.height() + 1.,
                "{language:?}: content {content:?} viewport {view:?}"
            );
            assert!(
                content.y < 260.,
                "Common settings should remain compact: {content:?}"
            );
            let position = |output: &egui::FullOutput, label: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.job.text == language.text(label) => {
                            Some(t.pos + t.galley.rect.center().to_vec2())
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("Missing {label}: {:?}", text(output)))
            };
            let button = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            let click = |app: &mut BuddyApp, pos| {
                frame(app, vec![egui::Event::PointerMoved(pos), button(pos, true)]);
                frame(app, vec![button(pos, false)])
            };
            click(&mut app, position(&output, "Dota connected"));
            let choices = frame(&mut app, vec![]);
            assert!(
                app.overlay_editor.popup,
                "Opening a dropdown must keep properties open"
            );
            click(&mut app, position(&choices, "Hero alive"));
            assert!(
                app.overlay_editor.popup,
                "Choosing a value must keep properties open"
            );
            let draft = app.overlay_editor.draft.as_ref().unwrap();
            let rule = doc::find(&draft.active_window().scenes["match"], "footer")
                .unwrap()
                .condition
                .unwrap();
            assert!(
                matches!(rule,super::super::overlay_contract::Condition::Compare{source:super::super::overlay_contract::SignalRef::Game{port},..}if port=="alive")
            );
            frame(
                &mut app,
                vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
            );
            assert!(
                !app.overlay_editor.popup,
                "Escape dismisses properties when no dropdown is open"
            );
            app.overlay_editor.popup = true;
            for _ in 0..3 {
                frame(&mut app, vec![]);
            }
            click(&mut app, Pos2::new(4., 4.));
            assert!(
                !app.overlay_editor.popup,
                "A click outside the inspector dismisses it"
            );

            let draft = app.overlay_editor.draft.as_mut().unwrap();
            doc::find_mut(
                draft.profiles[0].windows[0]
                    .scenes
                    .get_mut("match")
                    .unwrap(),
                "footer",
            )
            .unwrap()
            .condition = Some(super::super::overlay_contract::Condition::All {
                rules: vec![Default::default(); 3],
            });
            app.overlay_editor.popup = true;
            for _ in 0..4 {
                frame(&mut app, vec![]);
            }
            let content: Vec2 = ctx.data(|d| {
                d.get_temp(egui::Id::new("properties_content_size"))
                    .unwrap()
            });
            let view: Rect =
                ctx.data(|d| d.get_temp(egui::Id::new("properties_view_rect")).unwrap());
            assert!(
                content.y <= view.height() + 1.,
                "Three conditions should fit at 640×480: {content:?} in {view:?}"
            );
        }
    }

    #[test]
    fn width_controls_only_appear_for_resizable_row_children_and_legacy_values_are_cleared() {
        let (mut app, _commands, _dir) = super::super::review_layout_tests::archived_app();
        app.open_overlay_editor();
        let draft = app.overlay_editor.draft.as_mut().unwrap();
        let nodes = draft.profiles[0].windows[0]
            .scenes
            .get_mut("match")
            .unwrap();
        let players = doc::find_mut(nodes, "players").unwrap();
        players.width = Some(44.);
        players.grow = true;
        let footer = doc::find_mut(nodes, "footer").unwrap();
        let mut text_node = Node::new("custom_text", "text", serde_json::json!({"text":"Text"}));
        text_node.width = Some(48.);
        footer.children.push(text_node);
        draft.upgrade_legacy();
        let players = doc::find(&draft.active_window().scenes["match"], "players").unwrap();
        assert_eq!(players.width, None);
        assert!(!players.grow);
        assert_eq!(
            doc::find(&draft.active_window().scenes["match"], "custom_text")
                .unwrap()
                .width,
            Some(48.)
        );
        let ctx = context(Language::English);
        for id in [
            "players",
            "draft_button",
            "connection",
            "footer",
            "custom_text",
        ] {
            app.overlay_editor.selected = Some(id.into());
            app.overlay_editor.popup = true;
            for _ in 0..3 {
                editor_frame(&ctx, &mut app, vec![]);
            }
            let output = editor_frame(&ctx, &mut app, vec![]);
            let has_width = output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,egui::Shape::Text(t)if t.galley.job.text=="Width"));
            assert_eq!(
                has_width,
                matches!(id, "custom_text" | "footer"),
                "Unexpected width control for {id}; popup={}, parent={}, labels={:?}",
                app.overlay_editor.popup,
                has_row_parent(
                    &app.overlay_editor
                        .draft
                        .as_ref()
                        .unwrap()
                        .active_window()
                        .scenes["match"],
                    id
                ),
                text(&output)
            );
        }
    }

    #[test]
    fn ai_demand_comes_only_from_explicit_ai_blocks_and_is_independent_of_order() {
        use crate::model::{BuildPurpose, OverlayTask};
        let mut workspace = Workspace::default();
        assert_eq!(
            workspace.ai_tasks(),
            vec![OverlayTask::Items {
                goal: None,
                limit: 4
            }]
        );
        let nodes = workspace.profiles[0].windows[0]
            .scenes
            .get_mut("match")
            .unwrap();
        doc::remove(nodes, "recommendations");
        assert!(
            workspace.ai_tasks().is_empty(),
            "Player readiness, meters and buttons are pure telemetry"
        );
        let nodes = workspace.profiles[0].windows[0]
            .scenes
            .get_mut("match")
            .unwrap();
        nodes.push(Node::new(
            "survival1",
            "recommendations",
            serde_json::json!({"goal":"survive","count":1}),
        ));
        nodes.push(Node::new(
            "survival4",
            "recommendations",
            serde_json::json!({"goal":"survive","count":4}),
        ));
        assert_eq!(
            workspace.ai_tasks(),
            vec![OverlayTask::Items {
                goal: Some(BuildPurpose::Survive),
                limit: 4
            }]
        );
        let before = workspace.ai_tasks();
        workspace.profiles[0].windows[0]
            .scenes
            .get_mut("match")
            .unwrap()
            .reverse();
        assert_eq!(workspace.ai_tasks(), before);
    }

    #[test]
    fn default_plugins_preserve_original_hud_geometry_and_text() {
        for language in [Language::English, Language::Russian] {
            for compact in [false, true] {
                for width in [184., 350., 600.] {
                    let (mut app, _commands, _dir) =
                        super::super::review_layout_tests::archived_app();
                    app.snapshot = Some(std::sync::Arc::new(sample_snapshot()));
                    app.prefs.shop_expanded = true;
                    app.prefs.compact = compact;
                    let legacy = context(language);
                    let composed = context(language);
                    let mut expected = vec![];
                    let mut actual = vec![];
                    let mut original_height = 0.;
                    let mut actual_height = 0.;
                    let mut expanded = true;
                    for pass in 0..3 {
                        let input = egui::RawInput {
                            time: Some(pass as f64),
                            screen_rect: Some(Rect::from_min_size(
                                Pos2::ZERO,
                                Vec2::new(width + 16., 600.),
                            )),
                            ..Default::default()
                        };
                        expected = text(&legacy.run(input.clone(), |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                ui.set_width(width);
                                crate::overlay_dashboard::legacy_widget(
                                    ui,
                                    app.snapshot.as_deref(),
                                    &mut app.icons,
                                    &app.chat_text,
                                    false,
                                    compact,
                                    &mut expanded,
                                );
                                original_height = ui.min_rect().height();
                            });
                        }));
                        actual = text(&composed.run(input, |ctx| {
                            egui::CentralPanel::default().show(ctx, |ui| {
                                ui.set_width(width);
                                app.render_overlay_view(ui, None);
                                actual_height = ui.min_rect().height();
                            });
                        }));
                    }
                    expected.sort_by(|a, b| {
                        a.0.cmp(&b.0)
                            .then(a.1.x.total_cmp(&b.1.x))
                            .then(a.1.y.total_cmp(&b.1.y))
                    });
                    actual.sort_by(|a, b| {
                        a.0.cmp(&b.0)
                            .then(a.1.x.total_cmp(&b.1.x))
                            .then(a.1.y.total_cmp(&b.1.y))
                    });
                    assert_eq!(
                        expected, actual,
                        "{language:?}, compact={compact}, width={width}"
                    );
                    assert!(
                        (original_height - actual_height).abs() < 0.1,
                        "{original_height} != {actual_height}"
                    );
                }
            }
        }
    }

    #[test]
    fn editor_panels_stay_fixed_at_minimum_and_wide_sizes_in_both_languages() {
        for language in [Language::English, Language::Russian] {
            for size in [Vec2::new(624., 380.), Vec2::new(1104., 680.)] {
                let (mut app, commands, _dir) = super::super::review_layout_tests::archived_app();
                app.open_overlay_editor();
                let ctx = context(language);
                let mut first = vec![];
                for pass in 0..5 {
                    if pass == 2 {
                        app.overlay_editor.selected = Some("recommendations".into());
                    }
                    if pass == 3 {
                        app.overlay_editor.selected = None;
                    }
                    let _output = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::CentralPanel::default()
                                .show(ctx, |ui| app.overlay_editor_page(ui));
                        },
                    );
                    let rects: Vec<Rect> = ["editor_tree", "editor_canvas"]
                        .into_iter()
                        .map(|id| {
                            ctx.data(|d| d.get_temp(egui::Id::new(("editor_panel", id))).unwrap())
                        })
                        .collect();
                    for rect in &rects {
                        assert!(
                            rect.max.x <= size.x + 0.5 && rect.max.y <= size.y + 0.5,
                            "Panel {rect:?} exceeds {size:?}"
                        );
                    }
                    assert!(rects[0].right() <= rects[1].left());
                    if pass == 1 {
                        first = rects.clone();
                    }
                    if pass > 1 {
                        assert_eq!(first, rects);
                    }
                }
                assert!(
                    commands.try_iter().next().is_none(),
                    "Preview must never send game commands"
                );
            }
        }
    }

    #[test]
    fn documents_roundtrip_profiles_windows_and_nested_state_without_cycles() {
        let mut workspace = Workspace::default();
        let mut second = workspace.profiles[0].clone();
        second.id = "second".into();
        second.name = "Second".into();
        second.windows[0].scenes.get_mut("match").unwrap()[1].settings["expanded"] = true.into();
        second.windows.push(doc::Window {
            id: "future".into(),
            name: "Future".into(),
            ..second.windows[0].clone()
        });
        workspace.profiles.push(second);
        workspace.active = "second".into();
        assert!(workspace.validate().is_ok());
        let saved = serde_json::to_vec(&workspace).unwrap();
        assert_eq!(
            workspace,
            serde_json::from_slice::<Workspace>(&saved).unwrap()
        );
        let nodes = workspace.profiles[0].windows[0]
            .scenes
            .get_mut("match")
            .unwrap();
        let before = nodes.clone();
        apply_operation(
            nodes,
            &mut None,
            Operation::Move("recommendations".into(), Some("purchases".into())),
        );
        assert_eq!(
            *nodes, before,
            "Cannot move a parent inside its own subtree"
        );
        apply_operation(
            nodes,
            &mut None,
            Operation::Move("players".into(), Some("recommendations".into())),
        );
        assert!(
            doc::find(nodes, "recommendations")
                .unwrap()
                .children
                .iter()
                .any(|n| n.id == "players")
        );
        assert!(workspace.validate().is_ok());
        let mut state = workspace.initial_state();
        state.insert("default/main/recommendations".into(), false);
        assert!(!composer::recommendations_visible(
            &workspace.profiles[0].windows[0],
            "match",
            &state,
            "default/main"
        ));
        assert!(composer::recommendations_visible(
            workspace.active_window(),
            "match",
            &state,
            "second/main"
        ));
        workspace.profiles[0].windows[0]
            .scenes
            .get_mut("match")
            .unwrap()[0]
            .plugin = "missing".into();
        assert!(workspace.validate().is_err());
    }

    #[test]
    fn runtime_profile_switch_keeps_collapse_state_and_persists_selection() {
        let (mut app, commands, dir) = super::super::review_layout_tests::archived_app();
        let mut second = app.prefs.layouts.profiles[0].clone();
        second.id = "second".into();
        second.windows[0].scenes.get_mut("match").unwrap()[1].settings["expanded"] = true.into();
        second.windows[0].scenes.get_mut("match").unwrap()[0].settings["compact_numbers"] =
            true.into();
        app.prefs.layouts.profiles.push(second);
        app.prefs.block_state = app.prefs.layouts.initial_state();
        app.prefs
            .block_state
            .insert("default/main/recommendations".into(), false);
        app.activate_overlay_profile("second".into());
        assert!(app.prefs.block_state["second/main/recommendations"]);
        app.activate_overlay_profile("default".into());
        assert!(!app.prefs.block_state["default/main/recommendations"]);
        app.activate_overlay_profile("second".into());
        app.persist_prefs(true);
        let restored: OverlayPrefs =
            serde_json::from_slice(&std::fs::read(dir.path().join("ui.json")).unwrap()).unwrap();
        assert_eq!(restored.layouts.active, "second");
        assert!(!restored.block_state["default/main/recommendations"]);
        assert!(commands.try_iter().next().is_none());
    }
}
