//! Fonts from the pack on this page's own origin, with `?fonts=/fonts/`. Without it, nothing changes.
//! Latin stays embedded so the interface appears at once. The first character no font has fetches
//! its script's faces; until they come, and if they never do, the tool draws as it would without a
//! pack. A font arriving changes how text looks and nothing about the document.
use std::sync::Arc;

use craft_font_pack::{Face, web};
use egui::{FallbackRequest, FontData, FontInsert, FontPriority, InsertFontFamily};

/// Start reading the pack, if the page was given one. `barred` names families this tool doesn't use.
pub fn start(ctx: &egui::Context, given: Option<String>, barred: fn(&str) -> bool) {
    let Some(path) = given.as_deref().and_then(web::checked_path) else { return };
    let wake = ctx.clone();
    web::start(path, barred, move || wake.request_repaint());
    ctx.add_font_provider(Arc::new(|request: &FallbackRequest<'_>| -> Option<FontInsert> {
        let c = request.cluster.chars().next()?;
        // The pack has no colour face; the browser's canvas draws emoji.
        if web::script_of(c) == Some(web::EMOJI) {
            return None;
        }
        if let Some(face) = web::loaded_for(c) {
            return Some(insert(face, Vec::new()));
        }
        web::want(c);
        None
    }));
}

/// Once a frame: adds what arrived to the interface's fonts and returns it, with the scripts that
/// turned out to be unavailable.
pub fn poll(ctx: &egui::Context) -> (Vec<&'static Face>, Vec<String>) {
    let arrived = web::take_arrived();
    for face in &arrived {
        let families = ctx.fonts(|f| f.definitions().families.keys().cloned().collect::<Vec<_>>());
        let families = families.into_iter().map(|family| InsertFontFamily { family, priority: FontPriority::Lowest }).collect();
        ctx.add_font(insert(face, families));
        ctx.request_repaint();
    }
    (arrived, web::take_missing())
}

fn insert(face: &'static Face, families: Vec<InsertFontFamily>) -> FontInsert {
    FontInsert::new(&format!("pack-{}-{}", face.family, face.style), FontData::from_static(face.bytes), families)
}
