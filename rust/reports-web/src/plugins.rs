//! Browser host composition root. The game owns its review renderer.
#[cfg(target_arch = "wasm32")]
pub fn legacy_id() -> String {
    dk2b_report_types::DOTA_GAME_ID.into()
}
pub fn supports(id: &str) -> bool {
    (cfg!(feature = "dota2") && id == dk2b_report_types::DOTA_GAME_ID)
        || (cfg!(feature = "ravenswatch") && id == "ravenswatch")
}
/// A full-view plugin owns its whole right-hand area, including its cursor and scrolling.
pub fn full_view(id: &str) -> bool {
    cfg!(feature = "ravenswatch") && id == "ravenswatch"
}
#[cfg(target_arch = "wasm32")]
mod rendering {
    use crate::{
        app::{Icons, Inbox, Lang},
        review::Review,
        view,
    };
    use serde_json::Value;
    type Render = fn(&mut egui::Ui, &mut Review, Lang, &mut Icons, &Inbox);
    type AcceptIndex = fn(&mut Review, Value) -> Result<(), String>;
    pub struct Viewer {
        pub id: &'static str,
        pub header: Render,
        pub snapshot: Render,
        pub accept_index: AcceptIndex,
    }
    #[cfg(feature = "dota2")]
    fn dota_index(r: &mut Review, data: Value) -> Result<(), String> {
        r.index = Some(serde_json::from_value(data).map_err(|e| e.to_string())?);
        Ok(())
    }
    #[cfg(feature = "ravenswatch")]
    fn raven_index(r: &mut Review, mut data: Value) -> Result<(), String> {
        if data["version"].as_u64() != Some(1) {
            return Err("Unsupported Ravenswatch review version".into());
        }
        r.raven = Some(
            ravenswatch_buddy::plugin::ReportViewer::from_index(data["run"].take())
                .map_err(|e| e.to_string())?,
        );
        Ok(())
    }
    #[cfg(feature = "ravenswatch")]
    fn raven_header(_: &mut egui::Ui, _: &mut Review, _: Lang, _: &mut Icons, _: &Inbox) {}
    #[cfg(feature = "ravenswatch")]
    fn raven_snapshot(ui: &mut egui::Ui, r: &mut Review, _: Lang, _: &mut Icons, _: &Inbox) {
        if let Some(viewer) = &mut r.raven {
            viewer.draw(ui);
        } else if let Some(error) = &r.index_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        } else {
            ui.vertical_centered(|ui| {
                ui.spinner();
                ui.label("Opening the archives.");
            });
        }
    }
    static GAMES: &[Viewer] = &[
        #[cfg(feature = "dota2")]
        Viewer {
            id: dk2b_report_types::DOTA_GAME_ID,
            header: view::header,
            snapshot: view::snapshot,
            accept_index: dota_index,
        },
        #[cfg(feature = "ravenswatch")]
        Viewer {
            id: "ravenswatch",
            header: raven_header,
            snapshot: raven_snapshot,
            accept_index: raven_index,
        },
    ];
    fn viewer(id: &str) -> Option<&'static Viewer> {
        GAMES.iter().find(|p| p.id == id)
    }
    pub fn header(ui: &mut egui::Ui, r: &mut Review, l: Lang, i: &mut Icons, b: &Inbox) {
        if let Some(p) = viewer(&r.report.game_id) {
            (p.header)(ui, r, l, i, b);
        }
    }
    pub fn snapshot(ui: &mut egui::Ui, r: &mut Review, l: Lang, i: &mut Icons, b: &Inbox) {
        if let Some(p) = viewer(&r.report.game_id) {
            (p.snapshot)(ui, r, l, i, b);
        }
    }
    pub fn accept_index(r: &mut Review, value: Value) -> Result<(), String> {
        (viewer(&r.report.game_id)
            .ok_or("Unsupported report game")?
            .accept_index)(r, value)
    }
    pub fn append_fonts(fonts: &mut egui::FontDefinitions) {
        #[cfg(feature = "ravenswatch")]
        ravenswatch_buddy::plugin::add_fonts(fonts);
        #[cfg(not(feature = "ravenswatch"))]
        let _ = fonts;
    }
}
#[cfg(target_arch = "wasm32")]
pub use rendering::{accept_index, append_fonts, header, snapshot};
