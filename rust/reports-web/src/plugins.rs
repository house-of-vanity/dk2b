//! Browser host composition root. The game owns its review renderer.
#[cfg(target_arch="wasm32")]
pub fn legacy_id()->String {dk2b_report_types::DOTA_GAME_ID.into()}
pub fn supports(id:&str)->bool {cfg!(feature="dota2") && id==dk2b_report_types::DOTA_GAME_ID}
#[cfg(target_arch="wasm32")]
mod rendering {
    use crate::{app::{Icons,Inbox,Lang},review::Review,view};
    type Render=fn(&mut egui::Ui,&mut Review,Lang,&mut Icons,&Inbox);
    pub struct Viewer {pub id:&'static str,pub header:Render,pub snapshot:Render}
    static GAMES:&[Viewer]=&[
        #[cfg(feature="dota2")]
        Viewer{id:dk2b_report_types::DOTA_GAME_ID,header:view::header,snapshot:view::snapshot},
    ];
    fn viewer(id:&str)->Option<&'static Viewer>{GAMES.iter().find(|p|p.id==id)}
    pub fn header(ui:&mut egui::Ui,r:&mut Review,l:Lang,i:&mut Icons,b:&Inbox){if let Some(p)=viewer(&r.report.game_id){(p.header)(ui,r,l,i,b);}}
    pub fn snapshot(ui:&mut egui::Ui,r:&mut Review,l:Lang,i:&mut Icons,b:&Inbox){if let Some(p)=viewer(&r.report.game_id){(p.snapshot)(ui,r,l,i,b);}}
}
#[cfg(target_arch="wasm32")]
pub use rendering::{header,snapshot};
