//! Settings › MCP servers (wave 5 plan 1.10): the servers the host lists. The seam shows
//! the intro, each server's name and target, and the empty state; the cards, Refresh, the
//! Enabled toggle and keys come with the MCP lane.

use super::Page;
use crate::ui::theme::{Type, look};
use crate::ui::widgets::Card;
use egui::Ui;

/// The lines under the page's title.
pub const INTRO: &str = "Tools from Model Context Protocol servers. LOW starts a server only \
     when one of its tools is needed.";
/// The page with no server.
pub const EMPTY: &str = "No MCP servers yet. Add or change servers in config.toml, as \
     [mcp.servers.<name>].";

pub fn show(ui: &mut Ui, p: &mut Page) {
    let look = look(ui);
    let c = look.colors();
    let w = ui.available_width();
    super::text(ui, INTRO, Type::Ui, c.text_muted, w);
    ui.add_space(look.tokens().space.sp16);
    let servers = &p.model.mcp.servers;
    if servers.is_empty() {
        super::text(ui, EMPTY, Type::Ui, c.text_muted, w);
        return;
    }
    for server in servers {
        Card::new().show(ui, |ui| {
            let w = ui.available_width();
            super::text(ui, &server.name, Type::Ui, c.text_strong, w);
            super::text(ui, &server.target, Type::Ui, c.text_muted, w);
        });
        ui.add_space(look.tokens().space.sp8);
    }
}
