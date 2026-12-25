//! Personal devices use a private allowlist and an endpoint distinct from
//! public party contacts. No service starts before pairing or opening the panel.
mod archives;
use anyhow::{Result, ensure};
use buddy_net::{Transport, canonical_id, device_identity, invites};
use eframe::egui::*;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    sync::mpsc,
    time::Duration,
};
use tokio::sync::mpsc as channel;

pub use buddy_net::recordings::{Library, Live};

#[derive(Default, Clone)]
struct Status {
    id: String,
    name: String,
    peer_names: BTreeMap<String, String>,
    peers: BTreeSet<String>,
    reachable: BTreeSet<String>,
    last_sync: Option<std::time::Instant>,
    message: String,
    invite: Option<invites::Published>,
    invite_pending: bool,
    invite_error: Option<String>,
}
enum Action {
    Open,
    PublishInvite,
    Add(String),
    Remove(String),
    Sync,
    Rename(String),
}

enum InviteResult {
    Published(Result<invites::Published>),
    Resolved(Result<String>),
}

pub struct Devices {
    started: bool,
    input: String,
    name_draft: Option<String>,
    status: Status,
    send: channel::UnboundedSender<Action>,
    receive: mpsc::Receiver<Status>,
}

impl Devices {
    #[cfg(test)]
    pub fn fixture() -> Self {
        let (send, _) = channel::unbounded_channel();
        let (_, receive) = mpsc::channel();
        Self {
            started: false,
            input: String::new(),
            name_draft: None,
            status: Status {
                id: "a".repeat(64),
                name: "Test PC".into(),
                peer_names: BTreeMap::from([("b".repeat(64), "Test Mac".into())]),
                peers: ["b".repeat(64), "c".repeat(64)].into_iter().collect(),
                ..Default::default()
            },
            send,
            receive,
        }
    }

    pub fn new(library: fn() -> Result<Library>) -> Self {
        let (send, commands) = channel::unbounded_channel();
        let (events, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let result = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(anyhow::Error::from)
                .and_then(|rt| rt.block_on(service(library, commands, &events)));
            if let Err(e) = result {
                let _ = events.send(Status {
                    message: e.to_string(),
                    ..Default::default()
                });
            }
        });
        Self {
            started: false,
            input: String::new(),
            name_draft: None,
            status: Status {
                name: device_dir()
                    .map(|dir| load_device_name(&dir))
                    .unwrap_or_else(|_| device_identity::default_name()),
                ..Default::default()
            },
            send,
            receive,
        }
    }

    fn action(&mut self, action: Action) {
        self.status.message = if self.send.send(action).is_ok() {
            "Connecting…".into()
        } else {
            self.status.invite_pending = false;
            "Service unavailable".into()
        };
    }

    pub fn poll(&mut self) {
        while let Ok(status) = self.receive.try_recv() {
            self.status = status;
            if self
                .name_draft
                .as_ref()
                .is_some_and(|n| n.trim() == self.status.name)
            {
                self.name_draft = None;
            }
        }
    }

    pub fn open(&mut self) {
        if !self.started && self.status.id.is_empty() {
            self.started = true;
            self.action(Action::Open);
        }
    }

    pub fn identity_names(&self) -> (&str, &BTreeMap<String, String>) {
        (&self.status.name, &self.status.peer_names)
    }

    fn counts(&self) -> (usize, usize) {
        let total = self.status.peers.len();
        let fresh = self
            .status
            .last_sync
            .is_some_and(|t| t.elapsed() < Duration::from_secs(130));
        (
            if fresh {
                self.status.reachable.len()
            } else {
                0
            },
            total,
        )
    }

    pub fn badge(&self, ui: &mut Ui, expanded: bool, ru: bool) -> Response {
        let (online, total) = self.counts();
        let color = Color32::from_rgb(235, 193, 118);
        let title = if ru {
            "Мои устройства"
        } else {
            "My devices"
        };
        let width = if expanded {
            ui.available_width()
        } else if ru {
            169.
        } else {
            143.
        };
        let (rect, reply) = ui.allocate_exact_size(
            vec2(width, if expanded { 31. } else { 24. }),
            Sense::click(),
        );
        let p = ui.painter();
        if expanded || reply.hovered() {
            p.rect_filled(
                rect,
                5.,
                color.gamma_multiply(if reply.hovered() { 0.16 } else { 0.06 }),
            );
        }
        let center = rect.left_center() + vec2(12., -1.);
        p.rect_stroke(
            Rect::from_center_size(center, vec2(14., 10.)),
            2.,
            Stroke::new(1.4_f32, color),
            StrokeKind::Inside,
        );
        p.hline(
            center.x - 4. ..=center.x + 4.,
            center.y + 7.,
            Stroke::new(1.3_f32, color),
        );
        p.text(
            rect.left_center() + vec2(25., 0.),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(13.),
            color,
        );
        let summary = if expanded {
            if ru {
                format!("{online} в сети  ·  {total} всего")
            } else {
                format!("{online} online  ·  {total} paired")
            }
        } else {
            format!("{online}/{total}")
        };
        let stats = p.text(
            rect.right_center() - vec2(6., 0.),
            Align2::RIGHT_CENTER,
            &summary,
            FontId::proportional(if expanded { 12. } else { 13. }),
            if online > 0 {
                Color32::from_rgb(115, 222, 178)
            } else {
                Color32::from_gray(181)
            },
        );
        if expanded {
            p.circle_filled(
                stats.left_center() - vec2(7., 0.),
                3.,
                if online > 0 {
                    Color32::from_rgb(115, 222, 178)
                } else {
                    Color32::GRAY
                },
            );
        }
        reply.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, true, format!("{title} {summary}"))
        });
        #[cfg(test)]
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                Id::new(if expanded {
                    "device-summary"
                } else {
                    "devices-rect"
                }),
                rect,
            )
        });
        reply.on_hover_text(if ru {
            "Другие устройства в сети / привязано. По последней синхронизации."
        } else {
            "Other devices online / paired, based on the last sync."
        })
    }

    pub fn panel(&mut self, ui: &mut Ui, ru: bool) -> bool {
        let tr = |en, rus| if ru { rus } else { en };
        let (online, total) = self.counts();
        let mut added = false;
        let mint = Color32::from_rgb(113, 222, 181);
        use buddy_widgets::settings::{ACCENT, ACTION, ROW, icon_action, notice};
        ui.horizontal(|ui| {
            ui.colored_label(ACCENT, dk2b::plugin::glyph("desktop"));
            ui.strong(tr("My devices", "Мои устройства"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_action(
                    ui,
                    dk2b::plugin::glyph("arrow-clockwise"),
                    tr("Sync", "Синхронизация"),
                    total > 0,
                )
                .clicked()
                {
                    self.action(Action::Sync);
                }
                ui.label(
                    RichText::new(format!("{online}/{total}"))
                        .color(mint)
                        .monospace(),
                )
                .on_hover_text(tr(
                    "Other devices online / paired",
                    "Устройств в сети / сопряжено",
                ));
            });
        });
        ui.push_id("device-actions", |ui| {
            ui.horizontal(|ui| {
                let name_width =
                    (ui.available_width() - 3. * (ACTION + ui.spacing().item_spacing.x)).max(25.);
                ui.add_sized([name_width, ROW], Label::new(&self.status.name).truncate())
                    .on_hover_text(tr("Device name", "Имя устройства"));
                let rename = icon_action(
                    ui,
                    dk2b::plugin::glyph("gear"),
                    tr("Device name", "Имя устройства"),
                    true,
                );
                Popup::from_toggle_button_response(&rename)
                    .width(252.)
                    .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        ui.set_width(252.);
                        ui.strong(tr("Device name", "Имя устройства"));
                        ui.separator();
                        ui.horizontal(|ui| {
                            let mut draft = self
                                .name_draft
                                .clone()
                                .unwrap_or_else(|| self.status.name.clone());
                            let response = ui.add_sized(
                                [
                                    (ui.available_width() - ACTION - ui.spacing().item_spacing.x)
                                        .max(24.),
                                    ROW,
                                ],
                                TextEdit::singleline(&mut draft)
                                    .id_salt("device-name")
                                    .char_limit(48)
                                    .desired_width(f32::INFINITY),
                            );
                            if response.changed() {
                                self.name_draft = Some(draft.clone());
                            }
                            let valid = device_identity::normalize(&draft)
                                .ok()
                                .filter(|name| name != &self.status.name);
                            if icon_action(
                                ui,
                                dk2b::plugin::glyph("check"),
                                tr("Save device name", "Сохранить имя устройства"),
                                valid.is_some(),
                            )
                            .clicked()
                                || (valid.is_some()
                                    && response.lost_focus()
                                    && ui.input(|i| i.key_pressed(Key::Enter)))
                            {
                                if let Some(name) = valid {
                                    self.action(Action::Rename(name));
                                }
                            }
                        });
                    });
                let invite = icon_action(
                    ui,
                    dk2b::plugin::glyph("copy"),
                    tr("Device code", "Код устройства"),
                    !self.status.id.is_empty(),
                );
                Popup::from_toggle_button_response(&invite)
                    .width(252.)
                    .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        ui.set_width(252.);
                        ui.strong(tr("Device code", "Код устройства"));
                        ui.separator();
                        ui.small(tr(
                            "Pair only your own devices",
                            "Связывайте только свои устройства",
                        ));
                        ui.horizontal(|ui| {
                            let code = self
                                .status
                                .invite
                                .as_ref()
                                .filter(|invite| invite.valid())
                                .map(|invite| invite.code.as_str());
                            match dk2b::plugin::compact_invite_code(
                                ui,
                                code,
                                self.status.invite_pending,
                                &self.status.id,
                            ) {
                                dk2b::plugin::InviteAction::Generate => {
                                    self.status.invite_pending = true;
                                    self.status.invite_error = None;
                                    self.action(Action::PublishInvite);
                                }
                                dk2b::plugin::InviteAction::Copied => crate::platform::toast(
                                    ui.ctx(),
                                    tr("Device ID copied", "ID устройства скопирован"),
                                    false,
                                ),
                                dk2b::plugin::InviteAction::None => {}
                            }
                        });
                    });
                let pair = icon_action(
                    ui,
                    dk2b::plugin::glyph("plug"),
                    tr("Pair device", "Связать устройство"),
                    total < 16 && !self.status.id.is_empty(),
                );
                Popup::from_toggle_button_response(&pair)
                    .width(252.)
                    .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        ui.set_width(252.);
                        ui.strong(tr("Pair device", "Связать устройство"));
                        ui.separator();
                        ui.small(tr(
                            "Pair only your own devices",
                            "Связывайте только свои устройства",
                        ));
                        ui.horizontal(|ui| {
                            let field = ui.add_sized(
                                [
                                    (ui.available_width() - ACTION - ui.spacing().item_spacing.x)
                                        .max(24.),
                                    ROW,
                                ],
                                TextEdit::singleline(&mut self.input)
                                    .id_salt("device-pair-code")
                                    .hint_text("ABCD-EFGH")
                                    .font(TextStyle::Monospace)
                                    .desired_width(f32::INFINITY)
                                    .char_limit(128),
                            );
                            let valid = total < 16
                                && !self.status.id.is_empty()
                                && !self.status.invite_pending
                                && invites::valid_input(&self.input)
                                && canonical_id(&self.input).map_or(true, |id| {
                                    id != self.status.id && !self.status.peers.contains(&id)
                                })
                                && !self.status.invite.as_ref().is_some_and(|invite| {
                                    invites::normalize(&self.input)
                                        .as_ref()
                                        .is_ok_and(|code| code == &invite.code)
                                });
                            if icon_action(
                                ui,
                                dk2b::plugin::glyph("plug"),
                                tr(
                                    "Pair only your own devices",
                                    "Связать только свои устройства",
                                ),
                                valid,
                            )
                            .clicked()
                                || (valid
                                    && field.lost_focus()
                                    && ui.input(|i| i.key_pressed(Key::Enter)))
                            {
                                let input = std::mem::take(&mut self.input);
                                if invites::normalize(&input).is_ok() {
                                    self.status.invite_pending = true;
                                }
                                self.status.invite_error = None;
                                self.action(Action::Add(input));
                                added = true;
                                ui.close();
                            }
                        });
                        if !self.input.is_empty() && !invites::valid_input(&self.input) {
                            ui.small(tr("Enter 8 characters", "Введите 8 символов"));
                        }
                    });
            });
        });
        if total > 0 {
            // At most four rows on General. More paired devices remain available
            // by page without introducing another vertical scroll region.
            const PAGE: usize = 4;
            let pages = total.div_ceil(PAGE);
            let key = ui.id().with("own-peer-page");
            let mut page = ui
                .data(|d| d.get_temp::<usize>(key))
                .unwrap_or(0)
                .min(pages - 1);
            if pages > 1 {
                ui.horizontal(|ui| {
                    if ui.add_enabled(page > 0, Button::new("‹")).clicked() {
                        page -= 1;
                    }
                    ui.weak(format!("{}/{}", page + 1, pages));
                    if ui.add_enabled(page + 1 < pages, Button::new("›")).clicked() {
                        page += 1;
                    }
                });
            }
            ui.data_mut(|d| d.insert_temp(key, page));
            for peer in self
                .status
                .peers
                .iter()
                .skip(page * PAGE)
                .take(PAGE)
                .cloned()
                .collect::<Vec<_>>()
            {
                let available = online > 0 && self.status.reachable.contains(&peer);
                let name = self
                    .status
                    .peer_names
                    .get(&peer)
                    .cloned()
                    .unwrap_or_else(|| {
                        format!("{} · {}", tr("Unnamed device", "Без имени"), &peer[..6])
                    });
                Frame::new()
                    .fill(Color32::from_rgb(28, 26, 27))
                    .corner_radius(4)
                    .inner_margin(3)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                if available { mint } else { Color32::GRAY },
                                dk2b::plugin::glyph("desktop"),
                            );
                            let (dot, _) = ui.allocate_exact_size(vec2(7., ROW), Sense::hover());
                            ui.painter().circle_filled(
                                dot.center(),
                                2.5,
                                if available { mint } else { Color32::GRAY },
                            );
                            let width =
                                (ui.available_width() - ACTION - ui.spacing().item_spacing.x)
                                    .max(25.);
                            ui.allocate_ui_with_layout(
                                vec2(width, ROW),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.add(Label::new(&name).truncate())
                                        .on_hover_text(format!("{name}\n{peer}"));
                                },
                            );
                            if icon_action(
                                ui,
                                dk2b::plugin::glyph("sign-out"),
                                tr(
                                    "Unpair · downloaded copies stay here",
                                    "Отвязать · скачанные копии сохранятся",
                                ),
                                true,
                            )
                            .clicked()
                            {
                                self.action(Action::Remove(peer));
                            }
                        });
                    });
            }
        }
        let note = if let Some(error) = &self.status.invite_error {
            error
        } else if self.status.invite_pending {
            tr("Looking up invite code...", "Получение кода...")
        } else if matches!(
            self.status.message.as_str(),
            "Ready" | "0 new · 0 unavailable"
        ) {
            ""
        } else {
            &self.status.message
        };
        if !note.is_empty() {
            notice(ui, dk2b::plugin::glyph("warning-circle"), note, mint);
        }
        added
    }
}

fn device_dir() -> Result<std::path::PathBuf> {
    Ok(directories::ProjectDirs::from("io", "Buddy", "Buddy")
        .ok_or_else(|| anyhow::anyhow!("No local data directory"))?
        .data_local_dir()
        .join("devices-v1"))
}
fn load_device_name(dir: &std::path::Path) -> String {
    fs::read(dir.join("device-name.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<String>(&b).ok())
        .and_then(|s| device_identity::normalize(&s).ok())
        .unwrap_or_else(device_identity::default_name)
}
fn write_json<T: serde::Serialize>(file: &std::path::Path, value: &T) -> Result<()> {
    let dir = file
        .parent()
        .ok_or_else(|| anyhow::anyhow!("No settings directory"))?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp, value)?;
    tmp.as_file().sync_all()?;
    tmp.persist(file)?;
    Ok(())
}
fn remember_name(status: &mut Status, file: &std::path::Path, peer: &str, name: String) {
    if !status.peers.contains(peer) || status.peer_names.get(peer) == Some(&name) {
        return;
    }
    if status.peer_names.len() >= 256 && !status.peer_names.contains_key(peer) {
        if let Some(old) = status
            .peer_names
            .keys()
            .find(|id| !status.peers.contains(*id))
            .cloned()
        {
            status.peer_names.remove(&old);
        }
    }
    status.peer_names.insert(peer.to_owned(), name);
    if let Err(error) = write_json(file, &status.peer_names) {
        eprintln!("Cannot persist device names: {error}");
    }
}
async fn service(
    library: fn() -> Result<Library>,
    mut commands: channel::UnboundedReceiver<Action>,
    events: &mpsc::Sender<Status>,
) -> Result<()> {
    let dir = device_dir()?;
    let lib = library()?;
    let suffix = blake3::hash(lib.protocol).to_hex();
    let file = dir.join(format!("trusted-{suffix}.json"));
    let names_file = dir.join(format!("device-names-{suffix}.json"));
    let names = fs::read(&names_file)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<BTreeMap<String, String>>(&bytes).ok())
        .unwrap_or_default();
    let mut status = Status {
        name: load_device_name(&dir),
        peer_names: names
            .into_iter()
            .filter_map(|(id, name)| {
                let canonical = canonical_id(&id).ok()?;
                let normalized = device_identity::normalize(&name).ok()?;
                (canonical == id).then_some((id, normalized))
            })
            .take(256)
            .collect(),
        ..Default::default()
    };
    if file.exists() {
        let saved: BTreeSet<String> = serde_json::from_slice(&fs::read(&file)?)?;
        for id in saved {
            status.peers.insert(canonical_id(&id)?);
        }
    }
    if status.peers.is_empty() && commands.recv().await.is_none() {
        return Ok(());
    }
    fs::create_dir_all(&dir)?;
    let (net, mut incoming) = Transport::open_protocol(&dir, lib.protocol, "buddy-runs").await?;
    status.id = net.local_id();
    status.message = "Ready".into();
    let _ = events.send(status.clone());
    let mut interval = tokio::time::interval(Duration::from_secs(3));
    let mut last_history = HashMap::<String, std::time::Instant>::new();
    let mut live_backoff = HashMap::<String, std::time::Instant>::new();
    let mut in_flight = BTreeSet::<String>::new();
    let mut sync = tokio::task::JoinSet::<(String, Result<usize>, bool, bool)>::new();
    let mut invite_tasks = tokio::task::JoinSet::<InviteResult>::new();
    let mut name_tasks = tokio::task::JoinSet::<(String, Result<String>)>::new();
    let mut name_in_flight = BTreeSet::<String>::new();
    let mut last_name = HashMap::<String, std::time::Instant>::new();
    let mut completed = 0;
    let mut failed = 0;
    loop {
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else {break};
                let mut peers = status.peers.clone();
                match command {
                    Action::PublishInvite => {
                        status.invite_error = None;
                        if invite_tasks.is_empty() && !status.invite.as_ref().is_some_and(|invite| invite.valid()) {
                            let endpoint = net.endpoint();
                            invite_tasks.spawn(async move {
                                InviteResult::Published(invites::publish(invites::Scope::Device, endpoint.secret_key()).await)
                            });
                        }
                    }
                    Action::Add(raw) => {
                        status.invite_error = None;
                        match canonical_id(&raw) {
                            Ok(id) if id != status.id => { peers.insert(id); }
                            Ok(_) => status.invite_error = Some("Cannot pair this device with itself".into()),
                            Err(_) if invite_tasks.is_empty() => {
                                invite_tasks.spawn(async move {
                                    InviteResult::Resolved(invites::resolve(invites::Scope::Device, &raw).await)
                                });
                            }
                            Err(_) => status.invite_error = Some("Invite operation already in progress".into()),
                        }
                    }
                    Action::Remove(id) => { peers.remove(&id); }
                    Action::Sync => { last_history.clear(); live_backoff.clear(); interval.reset_immediately(); },
                    Action::Rename(name) => {
                        match device_identity::normalize(&name).and_then(|name| {
                            write_json(&dir.join("device-name.json"),&name)?;
                            Ok(name)
                        }) {
                            Ok(name) => {
                                status.name=name; status.invite_error=None; status.message="Device name saved".into();
                                name_tasks.abort_all();name_tasks.detach_all();name_in_flight.clear();last_name.clear();
                                interval.reset_immediately();
                            }
                            Err(error)=>status.invite_error=Some(error.to_string()),
                        }
                    }
                    Action::Open => {}
                }
                match save_peers(&dir, &file, &mut status, peers) {
                    Ok(true) => { last_history.clear(); live_backoff.clear(); in_flight.clear(); sync.abort_all(); sync.detach_all(); name_tasks.abort_all(); name_tasks.detach_all(); name_in_flight.clear(); last_name.clear(); interval.reset_immediately(); }
                    Ok(false) => {}
                    Err(error) => status.invite_error = Some(error.to_string()),
                }
            }
            Some(done) = invite_tasks.join_next(), if !invite_tasks.is_empty() => {
                let result = match done {
                    Ok(InviteResult::Published(Ok(invite))) => { status.invite = Some(invite); Ok(false) }
                    Ok(InviteResult::Published(Err(error))) | Ok(InviteResult::Resolved(Err(error))) => Err(error),
                    Ok(InviteResult::Resolved(Ok(id))) if id != status.id => {
                        let mut peers = status.peers.clone(); peers.insert(id);
                        save_peers(&dir, &file, &mut status, peers)
                    }
                    Ok(InviteResult::Resolved(Ok(_))) => Err(anyhow::anyhow!("Cannot pair this device with itself")),
                    Err(error) => Err(error.into()),
                };
                match result {
                    Ok(true) => { last_history.clear(); live_backoff.clear(); in_flight.clear(); sync.abort_all(); sync.detach_all(); name_tasks.abort_all(); name_tasks.detach_all(); name_in_flight.clear(); last_name.clear(); interval.reset_immediately(); }
                    Ok(false) => {}
                    Err(error) => status.invite_error = Some(error.to_string()),
                }
            }
            Some(request) = incoming.recv() => {
                if !status.peers.contains(&request.peer) {continue}
                if let Some(profile)=device_identity::decode(&request.bytes) {
                    if let Ok(name)=profile {
                        remember_name(&mut status,&names_file,&request.peer,name);
                        if let Ok(response)=device_identity::encode(&status.name) {let _=request.reply.send(response);}
                        let _=events.send(status.clone());
                    }
                    continue;
                }
                let lib = lib.clone();
                let peers = status.peers.clone();
                let bytes = tokio::task::spawn_blocking(move || archives::reply_authorized(&lib,&request.peer,&peers,&request.bytes)).await?;
                if let Ok(bytes) = bytes { let _ = request.reply.send(bytes); }
                continue;
            }
            _ = interval.tick() => {
                if status.peers.is_empty() {continue}
                if sync.is_empty() { completed=0; failed=0; }
                for peer in &status.peers {
                    if !name_in_flight.contains(peer) && last_name.get(peer).is_none_or(|t|t.elapsed()>=Duration::from_secs(30)) {
                        last_name.insert(peer.clone(),std::time::Instant::now());
                        name_in_flight.insert(peer.clone());
                        let (net,peer,name)=(net.clone(),peer.clone(),status.name.clone());
                        name_tasks.spawn(async move {let result=device_identity::exchange(&net,&peer,&name).await;(peer,result)});
                    }
                    if in_flight.contains(peer) { continue; }
                    let history = last_history.get(peer).is_none_or(|last| last.elapsed() >= Duration::from_secs(60));
                    if !history && live_backoff.get(peer).is_some_and(|last| last.elapsed()<Duration::from_secs(15)) { continue; }
                    if history { last_history.insert(peer.clone(), std::time::Instant::now()); }
                    in_flight.insert(peer.clone());
                    status.message = "Syncing.".into();
                    let (lib,peer,net) = (lib.clone(),peer.clone(),net.clone());
                    sync.spawn(async move {
                        let live_result=archives::pull_live(&net,&peer,&lib).await;
                        let live_failed=live_result.is_err();
                        let result = if history {
                            let history_result = archives::pull(&net,&peer,&lib).await;
                            match (history_result,live_result) {
                                (Ok(n), Ok(m)) => Ok(n+m),
                                (Ok(n), Err(_)) => Ok(n),
                                (Err(_), Ok(n)) => Ok(n),
                                (Err(e), Err(_)) => Err(e),
                            }
                        } else { live_result };
                        (peer,result,history,live_failed)
                    });
                }
            }
            Some(result)=name_tasks.join_next(),if !name_tasks.is_empty()=> {
                match result {
                    Ok((peer,result))=>{name_in_flight.remove(&peer);if let Ok(name)=result {remember_name(&mut status,&names_file,&peer,name);}},
                    Err(_)=>{name_in_flight.clear();}
                }
            }
            Some(result) = sync.join_next(), if !sync.is_empty() => {
                match result {
                    Ok((peer,result,history,live_failed)) => {
                        in_flight.remove(&peer);
                        if live_failed {live_backoff.insert(peer.clone(),std::time::Instant::now());}
                        else {live_backoff.remove(&peer);}
                        match result {
                            Ok(count) => {status.reachable.insert(peer);completed+=count;status.last_sync=Some(std::time::Instant::now());}
                            Err(_) if history => {status.reachable.remove(&peer);failed+=1;}
                            // A legacy peer has no LiveList RPC. Its regular
                            // history sync remains authoritative for presence.
                            Err(_) => {},
                        }
                    }
                    Err(_) => { in_flight.clear(); failed+=1; }
                }
                status.message = format!("{completed} new · {failed} unavailable");
            }
        }
        status.invite_pending = !invite_tasks.is_empty();
        let _ = events.send(status.clone());
    }
    invite_tasks.abort_all();
    name_tasks.abort_all();
    net.close().await;
    Ok(())
}

fn save_peers(
    dir: &std::path::Path,
    file: &std::path::Path,
    status: &mut Status,
    peers: BTreeSet<String>,
) -> Result<bool> {
    if peers == status.peers {
        return Ok(false);
    }
    ensure!(peers.len() <= 16, "Device limit reached");
    ensure!(
        peers
            .iter()
            .all(|id| id != &status.id && canonical_id(id).is_ok_and(|canonical| canonical == *id)),
        "Only resolved endpoint IDs can be paired"
    );
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp, &peers)?;
    tmp.as_file().sync_all()?;
    tmp.persist(file)?;
    status.peers = peers;
    status.reachable.retain(|p| status.peers.contains(p));
    status.message = "Devices updated".into();
    Ok(true)
}

#[cfg(test)]
mod tests;
