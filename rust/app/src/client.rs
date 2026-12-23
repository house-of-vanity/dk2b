use crate::{config::Config, model::*};
use anyhow::{Context, Result};
use std::{
    net::TcpStream,
    path::Path,
    sync::{Arc, Mutex, OnceLock, mpsc::Receiver},
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, client::IntoClientRequest};

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum FastUpdate {
    TeamUpdate(TeamUpdate),
    LiveUpdate(Box<LiveUpdate>),
}

pub fn connect(config: &Config) -> Result<tungstenite::WebSocket<TcpStream>> {
    let stream = TcpStream::connect_timeout(
        &format!("127.0.0.1:{}", config.port).parse()?,
        Duration::from_secs(1),
    )?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut request = format!("ws://127.0.0.1:{}/api/ws", config.port).into_client_request()?;
    request
        .headers_mut()
        .insert("authorization", format!("Bearer {}", config.token).parse()?);
    let (mut ws, _) =
        tungstenite::client(request, stream).context("Daemon websocket handshake failed")?;
    ws.get_mut()
        .set_read_timeout(Some(Duration::from_millis(100)))?;
    Ok(ws)
}

pub fn start(
    config: Config,
    commands: Receiver<ClientCommand>,
    updates: UiInbox,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut selected: Option<MatchSelection> = None;
        let mut replay: Option<ClientCommand> = None;
        let mut overlay_tasks: Option<ClientCommand> = None;
        let mut pending = std::collections::VecDeque::new();
        loop {
            let mut socket = match connect(&config) {
                Ok(ws) => ws,
                Err(e) => {
                    let message = format!("Daemon disconnected: {e}");
                    updates.publish(UiSnapshot {
                        error: Some(message.clone()),
                        health: Health {
                            message,
                            ..Default::default()
                        },
                        ..Default::default()
                    });
                    match commands.recv_timeout(Duration::from_secs(1)) {
                        Ok(ClientCommand::Shutdown)
                        | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                        Ok(ClientCommand::Refresh) => continue,
                        Ok(command) => {
                            pending.push_back(command);
                            continue;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    }
                }
            };
            if send(&mut socket, &ClientCommand::SubscribeTeamUpdates).is_err() {
                continue;
            }
            if let Some(tasks) = &overlay_tasks {
                if send(&mut socket, tasks).is_err() {
                    continue;
                }
            }
            if let Some(selection) = selected {
                let _ = send(&mut socket, &selection.command());
            }
            if let Some(command) = &replay {
                let _ = send(&mut socket, command);
            }
            let mut refresh = Instant::now() - Duration::from_secs(2);
            'connected: loop {
                loop {
                    let next = pending
                        .pop_front()
                        .map(Ok)
                        .unwrap_or_else(|| commands.try_recv());
                    match next {
                        Ok(command) => {
                            if matches!(command, ClientCommand::SetOverlayTasks(_)) {
                                overlay_tasks = Some(command.clone());
                            }
                            if matches!(command, ClientCommand::SimulateOverlay { .. }) {
                                replay = Some(command.clone());
                            }
                            match command {
                                ClientCommand::SelectMatch(id) => {
                                    selected = Some(MatchSelection { id, clock: None })
                                }
                                ClientCommand::SeekMatch {
                                    match_id,
                                    clock_seconds,
                                } => {
                                    selected = Some(MatchSelection {
                                        id: match_id,
                                        clock: Some(clock_seconds),
                                    })
                                }
                                _ => {}
                            }
                            let exit = matches!(command, ClientCommand::Shutdown);
                            if send(&mut socket, &command).is_err() {
                                pending.push_front(command);
                                break 'connected;
                            }
                            if exit {
                                return;
                            }
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                    }
                }
                if refresh.elapsed() > Duration::from_secs(1) {
                    if send(&mut socket, &ClientCommand::Refresh).is_err() {
                        break;
                    }
                    refresh = Instant::now();
                }
                match socket.read() {
                    Ok(Message::Text(text)) => match serde_json::from_str::<FastUpdate>(&text) {
                        Ok(FastUpdate::TeamUpdate(update)) => updates.team(update),
                        Ok(FastUpdate::LiveUpdate(update)) => updates.live(*update),
                        Err(_) => {
                            if let Ok(snapshot) = serde_json::from_str(&text) {
                                updates.publish(snapshot);
                            }
                        }
                    },
                    Ok(Message::Close(_)) => break,
                    Ok(_) => {}
                    Err(tungstenite::Error::Io(e))
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {}
                    Err(_) => break,
                }
            }
        }
    })
}

#[derive(Default)]
pub struct PendingUi {
    pub snapshot: Option<UiSnapshot>,
    pub team: Option<TeamUpdate>,
    pub live: Option<LiveUpdate>,
}

/// A hidden or busy window only needs the newest state. Commands and their errors
/// are handled separately from coalescible party updates.
#[derive(Clone, Default)]
pub struct UiInbox {
    pending: Arc<Mutex<PendingUi>>,
    context: Arc<OnceLock<eframe::egui::Context>>,
}

impl UiInbox {
    pub fn attach(&self, ctx: &eframe::egui::Context) {
        let _ = self.context.set(ctx.clone());
    }

    fn wake(&self) {
        if let Some(ctx) = self.context.get() {
            ctx.request_repaint_of(eframe::egui::ViewportId::ROOT);
            #[cfg(windows)]
            crate::native_overlay::root_wake::wake_for_hud();
        }
    }

    fn publish(&self, mut snapshot: UiSnapshot) {
        let mut pending = self.pending.lock().unwrap();
        snapshot.ai_settings_saved |= pending
            .snapshot
            .as_ref()
            .is_some_and(|s| s.ai_settings_saved);
        if snapshot.error.is_none() {
            snapshot.error = pending.snapshot.as_mut().and_then(|s| s.error.take());
        }
        pending.snapshot = Some(snapshot);
        pending.team = None;
        pending.live = None;
        drop(pending);
        self.wake();
    }

    fn team(&self, update: TeamUpdate) {
        self.pending.lock().unwrap().team = Some(update);
        self.wake();
    }

    fn live(&self, update: LiveUpdate) {
        self.pending.lock().unwrap().live = Some(update);
        self.wake();
    }

    pub fn take(&self) -> PendingUi {
        std::mem::take(&mut *self.pending.lock().unwrap())
    }
}

fn send(socket: &mut tungstenite::WebSocket<TcpStream>, command: &ClientCommand) -> Result<()> {
    socket.send(Message::Text(serde_json::to_string(command)?.into()))?;
    Ok(())
}

pub fn ensure_daemon(dir: &Path, config: &Config) -> Result<()> {
    if connect(config).is_ok() {
        return Ok(());
    }
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command.arg("--daemon").arg("--data-dir").arg(dir);
    // Opening another game only needs the shared profile, contacts and AI.
    if std::env::args()
        .skip(1)
        .collect::<Vec<_>>()
        .windows(2)
        .any(|p| p[0] == "--game" && p[1] != "dota2")
    {
        command.arg("--defer-dota");
    }
    command.stdin(std::process::Stdio::null());
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("daemon.log"))?;
    command.stdout(log.try_clone()?).stderr(log);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().context("Cannot start daemon process")?;
    for _ in 0..80 {
        if connect(config).is_ok() {
            return Ok(());
        }
        if let Some(code) = child.try_wait()? {
            anyhow::bail!(
                "Daemon exited with {code}; see {}",
                dir.join("daemon.log").display()
            );
        }
        thread::sleep(Duration::from_millis(100));
    }
    anyhow::bail!(
        "Daemon startup timed out; see {}",
        dir.join("daemon.log").display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn busy_gui_keeps_latest_team_push_and_full_snapshot_in_wire_order() {
        let inbox = UiInbox::default();
        inbox.publish(UiSnapshot::default());
        for id in 1..100 {
            inbox.team(TeamUpdate {
                match_id: Some(id),
                teammates: Vec::new(),
            });
        }
        let batch = inbox.take();
        assert!(batch.snapshot.is_some());
        assert_eq!(batch.team.unwrap().match_id, Some(99));
        inbox.team(TeamUpdate::default());
        inbox.publish(UiSnapshot::default());
        assert!(inbox.take().team.is_none());
    }
}
