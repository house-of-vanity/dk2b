use crate::i18n::Language;
use tray_icon::{
    TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuId, MenuItem, PredefinedMenuItem},
};

pub(super) struct Tray {
    pub(super) show: MenuId,
    pub(super) overlay: MenuId,
    pub(super) interactive: MenuId,
    pub(super) quit: MenuId,
    #[cfg(not(target_os = "linux"))]
    native: NativeTray,
    #[cfg(target_os = "linux")]
    commands: std::sync::mpsc::Sender<Language>,
}

struct NativeTray {
    icon: TrayIcon,
    items: [MenuItem; 4],
}

fn labels(language: Language) -> [&'static str; 4] {
    [
        language.pick("Open dk2b", "Открыть dk2b"),
        language.pick(
            "Toggle in-game overlay (Alt+D)",
            "Вкл. / выкл. оверлей в Dota (Alt+D)",
        ),
        language.pick(
            "Switch mouse between game and overlay (Alt+I)",
            "Переключить мышь между игрой и оверлеем (Alt+I)",
        ),
        language.pick("Quit agent", "Завершить работу агента"),
    ]
}

fn tooltip(language: Language) -> &'static str {
    language.pick("dk2b — recording agent", "dk2b — запись матчей")
}

impl NativeTray {
    fn new(language: Language) -> Result<Self, Box<dyn std::error::Error>> {
        let menu = Menu::new();
        let items = labels(language).map(|label| MenuItem::new(label, true, None));
        menu.append_items(&[
            &items[0],
            &items[1],
            &items[2],
            &PredefinedMenuItem::separator(),
            &items[3],
        ])?;

        let mut rgba = Vec::with_capacity(32 * 32 * 4);
        for y in 0..32 {
            for x in 0..32 {
                let mark = (8..12).contains(&x) && (7..25).contains(&y)
                    || (12..21).contains(&x) && ((7..11).contains(&y) || (21..25).contains(&y))
                    || (21..25).contains(&x) && (11..21).contains(&y);
                rgba.extend_from_slice(if mark {
                    &[104, 221, 170, 255]
                } else {
                    &[18, 24, 33, 255]
                });
            }
        }
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(tooltip(language))
            .with_icon(tray_icon::Icon::from_rgba(rgba, 32, 32)?)
            .build()?;
        Ok(Self { icon, items })
    }

    fn set_language(&self, language: Language) {
        for (item, text) in self.items.iter().zip(labels(language)) {
            item.set_text(text);
        }
        let _ = self.icon.set_tooltip(Some(tooltip(language)));
    }

    fn ids(&self) -> [MenuId; 4] {
        std::array::from_fn(|i| self.items[i].id().clone())
    }
}

impl Tray {
    pub(super) fn set_language(&self, language: Language) {
        #[cfg(target_os = "linux")]
        let _ = self.commands.send(language);
        #[cfg(not(target_os = "linux"))]
        self.native.set_language(language);
    }
}

#[cfg(not(target_os = "linux"))]
pub(super) fn create_tray(language: Language) -> Result<Tray, Box<dyn std::error::Error>> {
    let native = NativeTray::new(language)?;
    let [show, overlay, interactive, quit] = native.ids();
    Ok(Tray {
        show,
        overlay,
        interactive,
        quit,
        native,
    })
}

#[cfg(target_os = "linux")]
pub(super) fn create_tray(language: Language) -> Result<Tray, Box<dyn std::error::Error>> {
    use std::{sync::mpsc, time::Duration};
    let (ready_tx, ready_rx) = mpsc::channel();
    let (commands, updates) = mpsc::channel();
    // GTK creates, updates and drops its own native menu on the same thread.
    std::thread::spawn(move || {
        let native = gtk::init()
            .map_err(|e| e.to_string())
            .and_then(|()| NativeTray::new(language).map_err(|e| e.to_string()));
        let native = match native {
            Ok(tray) => tray,
            Err(error) => {
                let _ = ready_tx.send(Err(error));
                return;
            }
        };
        if ready_tx.send(Ok(native.ids())).is_err() {
            return;
        }
        gtk::glib::timeout_add_local(Duration::from_millis(100), move || {
            loop {
                match updates.try_recv() {
                    Ok(language) => native.set_language(language),
                    Err(mpsc::TryRecvError::Empty) => return gtk::glib::ControlFlow::Continue,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        gtk::main_quit();
                        return gtk::glib::ControlFlow::Break;
                    }
                }
            }
        });
        gtk::main();
    });
    let [show, overlay, interactive, quit] = ready_rx.recv_timeout(Duration::from_secs(5))??;
    Ok(Tray {
        show,
        overlay,
        interactive,
        quit,
        commands,
    })
}
