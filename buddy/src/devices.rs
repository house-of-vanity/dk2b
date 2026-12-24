//! Personal devices use a private allowlist and an endpoint distinct from
//! public party contacts. No service starts before pairing or opening the panel.
mod archives;
use anyhow::{Result, ensure};
use buddy_net::{Transport, canonical_id, invites};
use eframe::egui::*;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    sync::mpsc,
    time::Duration,
};
use tokio::sync::mpsc as channel;

pub use buddy_net::recordings::{Library, Live};

#[derive(Default, Clone)]
struct Status {
    id: String,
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
}

enum InviteResult {
    Published(Result<invites::Published>),
    Resolved(Result<String>),
}

pub struct Devices {
    started: bool,
    input: String,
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
            status: Status {
                id: "a".repeat(64),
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
            status: Status::default(),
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
        }
    }

    pub fn open(&mut self) {
        if !self.started && self.status.id.is_empty() {
            self.started = true;
            self.action(Action::Open);
        }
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
        ui.horizontal(|ui| {
            ui.strong(tr("My devices", "Мои устройства"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(total > 0, Button::new(tr("Sync", "Обновить")))
                    .clicked()
                {
                    self.action(Action::Sync);
                }
            });
        });
        ui.horizontal(|ui| {
            for (count, label, tint) in [
                (online, tr("online", "в сети"), mint),
                (
                    total,
                    tr("paired", "привязано"),
                    Color32::from_rgb(235, 193, 118),
                ),
            ] {
                ui.label(
                    RichText::new(count.to_string())
                        .size(21.)
                        .strong()
                        .color(tint),
                );
                ui.weak(label);
                ui.add_space(5.);
            }
        })
        .response
        .on_hover_text(tr(
            "Other computers at last sync",
            "Другие компьютеры при последнем обмене",
        ));
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(tr("This PC", "Этот ПК"));
            let invite = self.status.invite.as_ref().filter(|invite| invite.valid());
            let label = invite
                .map(|invite| invite.code.as_str())
                .unwrap_or(tr("Show my ID", "Показать ID"));
            let code = invite.map(|invite| invite.code.clone());
            let button = ui.add_enabled(
                !self.status.id.is_empty() && !self.status.invite_pending,
                Button::new(RichText::new(label).monospace()),
            );
            let button = button.on_hover_text(tr(
                "Copy my ID (valid for 5 minutes)",
                "Скопировать ID (5 минут)",
            ));
            if button.clicked() {
                if let Some(code) = code {
                    ui.ctx().copy_text(code);
                    crate::platform::toast(
                        ui.ctx(),
                        tr("Device ID copied", "ID устройства скопирован"),
                        false,
                    );
                } else {
                    self.status.invite_pending = true;
                    self.status.invite_error = None;
                    self.action(Action::PublishInvite);
                }
            }
            if self.status.invite_pending {
                ui.spinner();
            }
            if !self.status.id.is_empty() {
                button.context_menu(|ui| {
                    if ui.button(tr("Copy full ID", "Полный ID")).clicked() {
                        ui.ctx().copy_text(self.status.id.clone());
                        ui.close();
                    }
                });
            }
        });
        ui.horizontal(|ui| {
            let field = ui.add(
                TextEdit::singleline(&mut self.input)
                    .hint_text("ABCD-EFGH")
                    .font(TextStyle::Monospace)
                    .desired_width((ui.available_width() - 94.).clamp(40., 110.))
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
            if ui
                .add_enabled(valid, Button::new(tr("Pair", "Привязать")))
                .on_hover_text(tr(
                    "Pair only your own devices. Shares completed runs and player names.",
                    "Только свои устройства. Будут доступны записи забегов с именами игроков.",
                ))
                .clicked()
                || (valid && field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
            {
                let input = std::mem::take(&mut self.input);
                if invites::normalize(&input).is_ok() {
                    self.status.invite_pending = true;
                }
                self.status.invite_error = None;
                self.action(Action::Add(input));
                added = true;
            }
        });
        ui.small(tr(
            "Exchange codes on both devices. Codes expire in 5 minutes.",
            "Обменяйтесь кодами на обоих устройствах. Срок 5 минут.",
        ));
        if total > 0 {
            ScrollArea::vertical()
                .id_salt("own-peer-list")
                .max_height(90.)
                .show(ui, |ui| {
                    for peer in self.status.peers.clone() {
                        let available = online > 0 && self.status.reachable.contains(&peer);
                        ui.horizontal(|ui| {
                            ui.colored_label(if available { mint } else { Color32::GRAY }, "●");
                            ui.monospace(format!("{}…{}", &peer[..8], &peer[peer.len() - 4..]))
                                .on_hover_text(&peer);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .small_button(tr("Unpair", "Отвязать"))
                                    .on_hover_text(tr(
                                        "Downloaded copies stay here",
                                        "Скачанные записи сохранятся",
                                    ))
                                    .clicked()
                                {
                                    self.action(Action::Remove(peer));
                                }
                            });
                        });
                    }
                });
        }
        let note = if !self.input.is_empty() && !invites::valid_input(&self.input) {
            tr("Enter 8 characters", "Введите 8 символов")
        } else if let Some(error) = &self.status.invite_error {
            error
        } else if self.status.invite_pending {
            tr("Looking up invite code...", "Получение кода...")
        } else if self.status.message == "Ready" {
            ""
        } else {
            &self.status.message
        };
        ui.add_sized(
            [ui.available_width(), 17.],
            Label::new(RichText::new(note).small().color(mint)).truncate(),
        )
        .on_hover_text(note);
        added
    }
}

async fn service(
    library: fn() -> Result<Library>,
    mut commands: channel::UnboundedReceiver<Action>,
    events: &mpsc::Sender<Status>,
) -> Result<()> {
    let dir = directories::ProjectDirs::from("io", "Buddy", "Buddy")
        .ok_or_else(|| anyhow::anyhow!("No local data directory"))?
        .data_local_dir()
        .join("devices-v1");
    let lib = library()?;
    let file = dir.join(format!(
        "trusted-{}.json",
        blake3::hash(lib.protocol).to_hex()
    ));
    let mut status = Status::default();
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
                    Action::Open => {}
                }
                match save_peers(&dir, &file, &mut status, peers) {
                    Ok(true) => { last_history.clear(); live_backoff.clear(); in_flight.clear(); sync.abort_all(); sync.detach_all(); interval.reset_immediately(); }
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
                    Ok(true) => { last_history.clear(); live_backoff.clear(); in_flight.clear(); sync.abort_all(); sync.detach_all(); interval.reset_immediately(); }
                    Ok(false) => {}
                    Err(error) => status.invite_error = Some(error.to_string()),
                }
            }
            Some(request) = incoming.recv() => {
                if !status.peers.contains(&request.peer) {continue}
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
