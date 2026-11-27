//! LOW's terminal interface.
//!
//! Draws only when something changed (zero CPU when idle), redraws at most ~25 times a
//! second while streaming, and restores the terminal on exit or panic.

mod app;
mod composer;
mod render;
mod style;

use crossterm::event::{Event as TermEvent, EventStream, KeyEventKind};
use futures_util::StreamExt;
use low_core::engine::EngineHandle;
use low_view::Theme;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// UI preferences LOW keeps in `<state>/ui.toml` (separate from the user's config).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UiPrefs {
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub show_thinking: bool,
}

impl UiPrefs {
    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }
}

pub struct TuiOptions {
    pub theme: Theme,
    pub themes_dir: PathBuf,
    pub prefs: UiPrefs,
    pub prefs_file: PathBuf,
    pub auto_allowed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TuiExit {
    Quit,
    SwitchToGui,
}

pub async fn run(handle: EngineHandle, opts: TuiOptions) -> anyhow::Result<TuiExit> {
    let Some((snapshot, mut rx)) = handle.attach().await else {
        anyhow::bail!("the engine is not running");
    };
    let mut terminal = ratatui::init();
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableBracketedPaste);
    let pal = style::Palette::new(opts.theme.clone());
    let mut app = app::App::new(&snapshot, pal, &opts);
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let min_frame = Duration::from_millis(40);
    let mut last_draw = Instant::now() - min_frame;
    let mut dirty = true;

    let result: anyhow::Result<TuiExit> = loop {
        if dirty && last_draw.elapsed() >= min_frame {
            if let Err(e) = terminal.draw(|f| render::draw(f, &mut app)) {
                break Err(e.into());
            }
            last_draw = Instant::now();
            dirty = false;
        }
        if let Some(exit) = app.exit {
            break Ok(exit);
        }
        tokio::select! {
            ev = events.next() => match ev {
                Some(Ok(TermEvent::Key(k))) if k.kind != KeyEventKind::Release => {
                    app.on_key(k, &handle);
                    dirty = true;
                }
                Some(Ok(TermEvent::Paste(text))) => {
                    app.on_paste(&text);
                    dirty = true;
                }
                Some(Ok(TermEvent::Resize(_, _))) => dirty = true,
                Some(Ok(_)) => {}
                Some(Err(e)) => break Err(e.into()),
                None => break Ok(TuiExit::Quit),
            },
            ev = rx.recv() => match ev {
                Some(ev) => {
                    app.state.apply(&ev);
                    // Drain whatever else is queued before drawing.
                    while let Ok(more) = rx.try_recv() {
                        app.state.apply(&more);
                    }
                    dirty = true;
                }
                None => break Ok(TuiExit::Quit),
            },
            _ = tick.tick(), if app.state.busy || dirty => {
                if app.state.busy {
                    app.spinner += 1;
                    dirty = true;
                }
            }
        }
    };

    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableBracketedPaste);
    ratatui::restore();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{
        BlockKind, ContentBlock, ContextMeter, Event, ItemId, Message, ModelRef, Origin,
        PermissionMode, Role, SessionId, SessionInfo, SessionStats, Snapshot, StopReason,
        TokenCount, ToolSummary, TranscriptItem, TurnStats,
    };
    use ratatui::{Terminal, backend::TestBackend};

    fn snapshot() -> Snapshot {
        Snapshot {
            session: SessionInfo {
                id: SessionId("t".into()),
                cwd: "/work/app".into(),
                title: None,
                created: "now".into(),
            },
            items: Vec::new(),
            live: None,
            pending: Vec::new(),
            meter: ContextMeter {
                window: 65_536,
                used: 18_200,
                cached_prefix: 17_900,
                warn_at: 40_000,
                compact_at: 50_000,
                ..Default::default()
            },
            todos: Vec::new(),
            mode: PermissionMode::Ask,
            model: ModelRef::new("local", "bonsai"),
            reasoning: None,
            stats: SessionStats::default(),
            server: None,
            busy: false,
        }
    }

    fn screen(term: &Terminal<TestBackend>) -> String {
        let buf = term.backend().buffer();
        let mut out = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                out.push_str(buf[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn draws_a_conversation() {
        let opts = TuiOptions {
            theme: low_view::theme::low_dark(),
            themes_dir: std::env::temp_dir(),
            prefs: UiPrefs::default(),
            prefs_file: std::env::temp_dir().join("low-ui-test.toml"),
            auto_allowed: false,
        };
        let mut app = app::App::new(&snapshot(), style::Palette::new(opts.theme.clone()), &opts);
        let item = |origin, m| TranscriptItem {
            id: ItemId(1),
            epoch: 0,
            turn: 1,
            origin,
            message: m,
            tokens: TokenCount::default(),
        };
        app.state.apply(&Event::ItemCommitted(item(
            Origin::User,
            Message::user_text("list the rust files"),
        )));
        app.state.apply(&Event::TurnStarted { turn: 1 });
        app.state.apply(&Event::ToolStarted {
            call: "c1".into(),
            name: "glob".into(),
            title: "glob *.rs".into(),
        });
        app.state.apply(&Event::ToolFinished {
            call: "c1".into(),
            summary: ToolSummary {
                ok: true,
                title: "glob *.rs".into(),
                detail: Some("3 files".into()),
                tokens: 18,
                ..Default::default()
            },
        });
        app.state.apply(&Event::BlockStart {
            index: 0,
            kind: BlockKind::Text,
        });
        app.state.apply(&Event::TextDelta {
            index: 0,
            text: "Found **3** files:\n\n- main.rs\n- lib.rs".into(),
        });
        app.state.apply(&Event::ItemCommitted(item(
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![ContentBlock::Text {
                    text: "Found **3** files:\n\n- main.rs\n- lib.rs".into(),
                }],
            ),
        )));
        app.state.apply(&Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats::default(),
        });

        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| render::draw(f, &mut app)).unwrap();
        let s = screen(&term);
        assert!(s.contains(" LOW "), "{s}");
        assert!(s.contains("local/bonsai"), "{s}");
        assert!(s.contains(" ask "), "{s}");
        assert!(s.contains("› list the rust files"), "{s}");
        assert!(s.contains("▸ glob *.rs"), "{s}");
        assert!(s.contains("✓ 3 files · 18 tok"), "{s}");
        assert!(s.contains("● Found 3 files:"), "{s}");
        assert!(s.contains("• main.rs"), "{s}");
        assert!(s.contains("18.2K/65.5K"), "{s}");
        assert!(s.contains("cached 17.9K"), "{s}");
    }
}
