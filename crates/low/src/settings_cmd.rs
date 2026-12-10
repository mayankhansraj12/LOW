//! `low settings` (plan-tui-settings 5.6): the settings area on its own, with no session,
//! and `list`, `get`, `set` and `unset`, which do the same without a full screen.
//!
//! The screen runs on a host (`low_core::host::Host`) that starts with its first effect,
//! through `low_fx::Executor`. `list` reads the same pages the screen draws; `set` and
//! `unset` go through `low_core::settings::set_in` and `unset_in`, so they are checked as
//! the screen's own writes are. A project's shared `.low/settings.toml` is never written
//! (owner decision Q5): `--local` writes this project's file for this computer,
//! `.low/settings.local.toml`.
//!
//! Exit codes: 0 done; 1 the setting could not be read or written (an unknown key, a
//! value the schema refuses, a file that does not parse, a project's file outside a
//! project, the shared project file); 2 the command line is wrong (an unknown section).

use crate::interactive::prefs_file;
use crate::settings_host::{TerminalHost, TerminalRequests, project_folder};
use clap::{Args, Subcommand};
use low_core::config::{self, Paths};
use low_core::host::{Host, HostConfig};
use low_tui::{Target, TuiOptions};
use low_view::UiPrefs;
use low_view::app::settings::{Layers, Row, Scope, SettingsAction, Store};
use low_view::app::terminal::{self, Item, Kind, Page, Source, TerminalState};
use low_view::app::{AppAction, AppModel, Effect, Outcome, TerminalEffect, UiAction};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct SettingsArgs {
    #[command(subcommand)]
    pub cmd: Option<SettingsCmd>,
    /// The section to open (`providers`, `mcp`, `keys`, …), or words to search for.
    pub section: Option<String>,
    /// Draw every page at four sizes against a host in a temporary folder, and print a
    /// JSON report (for checking a build).
    #[arg(long, hide = true)]
    pub self_test: bool,
}

#[derive(Clone, Debug, Subcommand)]
pub enum SettingsCmd {
    /// Every setting as one line: "Context › Warn at = 70 %  (default)  [context.warn_pct]".
    List {
        /// Only the settings changed from LOW's defaults.
        #[arg(long)]
        changed: bool,
        /// Only the settings of one section.
        #[arg(long, value_name = "SECTION")]
        section: Option<String>,
        /// As JSON.
        #[arg(long)]
        json: bool,
    },
    /// The value of one setting in effect here, by its key of config.toml.
    Get {
        /// The setting's key, as `low settings list` shows it (e.g. `context.warn_pct`).
        key: String,
    },
    /// Set one setting in config.toml, keeping its comments.
    Set {
        /// The setting's key, as `low settings list` shows it (e.g. `context.warn_pct`).
        key: String,
        /// The new value: read as JSON (`60`, `true`, `["a", "b"]`), otherwise as text.
        value: String,
        /// In this project's own file for this computer (`.low/settings.local.toml`).
        #[arg(long)]
        local: bool,
        /// The project's shared file: refused, LOW never writes it.
        #[arg(long, conflicts_with = "local", hide = true)]
        project: bool,
    },
    /// Take a setting out of config.toml, so its default applies again.
    Unset {
        /// The setting's key, as `low settings list` shows it (e.g. `context.warn_pct`).
        key: String,
        /// In this project's own file for this computer.
        #[arg(long)]
        local: bool,
        /// The project's shared file: refused, LOW never writes it.
        #[arg(long, conflicts_with = "local", hide = true)]
        project: bool,
    },
}

/// Say why, and exit with `code`.
fn fail(code: u8, why: impl std::fmt::Display) -> anyhow::Result<ExitCode> {
    eprintln!("low settings: {why}");
    Ok(ExitCode::from(code))
}

pub fn run(
    rt: &tokio::runtime::Runtime,
    args: SettingsArgs,
    paths: Paths,
) -> anyhow::Result<ExitCode> {
    if args.self_test {
        return crate::settings_selftest::run(rt);
    }
    let cwd = std::env::current_dir()?;
    let folder = project_folder(&paths, &cwd);
    match args.cmd {
        None => screen(rt, paths, args.section.as_deref(), folder),
        Some(SettingsCmd::List {
            changed,
            section,
            json,
        }) => list(rt, &paths, folder, &cwd, changed, section.as_deref(), json),
        Some(SettingsCmd::Get { key }) => get(&paths, folder.as_deref(), &key),
        Some(SettingsCmd::Set {
            key,
            value,
            local,
            project,
        }) => set(
            &paths,
            folder.as_deref(),
            &key,
            Some(&value),
            scope(local, project),
        ),
        Some(SettingsCmd::Unset {
            key,
            local,
            project,
        }) => set(&paths, folder.as_deref(), &key, None, scope(local, project)),
    }
}

fn scope(local: bool, project: bool) -> Scope {
    match (local, project) {
        (_, true) => Scope::Project,
        (true, _) => Scope::ProjectLocal,
        _ => Scope::User,
    }
}

/// The screen, until it is closed.
fn screen(
    rt: &tokio::runtime::Runtime,
    paths: Paths,
    section: Option<&str>,
    folder: Option<PathBuf>,
) -> anyhow::Result<ExitCode> {
    let cfg = config::load_user(&paths).unwrap_or_default();
    let prefs_path = prefs_file(&paths);
    let prefs = UiPrefs::load(&prefs_path);
    let name = prefs.theme.clone().unwrap_or_else(|| cfg.ui.theme.clone());
    let theme = low_view::theme::load(&paths.themes_dir(), &name)
        .unwrap_or_else(|_| low_view::theme::low_dark());
    let opts = TuiOptions {
        theme,
        themes_dir: paths.themes_dir(),
        prefs,
        prefs_file: prefs_path,
        auto_allowed: false,
        gui_available: false,
        intro: false,
    };
    let target = Target::from_words(section.unwrap_or(""));
    let start_paths = paths.clone();
    let (host, events) = TerminalHost::new(
        move || {
            let mut hc = HostConfig::new(start_paths.clone());
            hc.program = None;
            let (host, events) = Host::start(hc);
            (host, Some(events))
        },
        rt.handle().clone(),
        folder,
        Vec::new(),
    );
    let host = Arc::new(host);
    let requests = TerminalRequests {
        paths,
        host: host.clone(),
    };
    // An update it gets ready goes in place when this process ends.
    low_core::update::set_frontend(low_core::update::Frontend::Terminal);
    let exit = rt.block_on(async {
        let result =
            low_tui::run_settings(host.clone(), events, opts, target, Some(Box::new(requests)))
                .await;
        if let Some(h) = host.started() {
            h.shutdown().await;
        }
        result
    })?;
    let restart = exit == low_tui::TuiExit::Restart;
    Ok(crate::interactive::finish_update(restart, None).unwrap_or(ExitCode::SUCCESS))
}

// ---------------------------------------------------------------------------------------
// list
// ---------------------------------------------------------------------------------------

/// Settings as the screen reads them: config.toml, the keys, the layers, and the terminal's
/// own reads (storage, confirmations, memory files), from a host started for the purpose.
fn read_model(
    rt: &tokio::runtime::Runtime,
    paths: &Paths,
    folder: Option<PathBuf>,
    cwd: &Path,
) -> (AppModel, TerminalState) {
    let _rt = rt.enter();
    let mut hc = HostConfig::new(paths.clone());
    hc.program = None;
    let (host, _events) = Host::start(hc);
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    let fx = low_fx::Executor::new(host.clone(), rt.handle().clone(), move |a| {
        let _ = tx.lock().unwrap().send(a);
    })
    .with_project(folder, Vec::new());
    let mut m = AppModel::new(true);
    let _ = m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Open(
        None,
    ))));
    let mut t = TerminalState {
        cwd: Some(cwd.to_path_buf()),
        env: TerminalState::read_env(),
        ..TerminalState::default()
    };
    let apply = |o: Outcome, m: &mut AppModel, t: &mut TerminalState| {
        if let Outcome::Terminal(to) = &o {
            terminal::done(t, to);
        }
        let _ = m.apply(AppAction::Done(o));
    };
    let mut waiting = 0;
    for e in [
        Effect::Settings(low_view::app::settings::SettingsEffect::Load),
        Effect::Terminal(TerminalEffect::Storage),
        Effect::Terminal(TerminalEffect::Acks),
        Effect::Terminal(TerminalEffect::MemoryFiles(cwd.to_path_buf())),
        Effect::LoadSkills(None),
    ] {
        match fx.run(e) {
            Some(o) => apply(o, &mut m, &mut t),
            None => waiting += 1,
        }
    }
    while waiting > 0 {
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(AppAction::Done(o)) => {
                apply(o, &mut m, &mut t);
                waiting -= 1;
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    drop(fx);
    rt.block_on(host.shutdown());
    (m, t)
}

/// Who set a value, in words.
fn source_words(s: &Source) -> String {
    use low_view::words;
    match s {
        Source::Default => "default".into(),
        Source::User => words::SCOPE_USER.into(),
        Source::Project => words::THIS_PROJECT.into(),
        Source::ProjectLocal => words::SCOPE_LOCAL.into(),
        Source::Flag(f) | Source::Env(f) => f.clone(),
        Source::Prefs => "ui.toml".into(),
    }
}

/// A row's value in words, from the items the screen draws for it.
fn value_words(items: &[Item]) -> String {
    let Some(first) = items.first() else {
        return String::new();
    };
    match first.kind {
        Kind::Radio(_) => items
            .iter()
            .find(|i| matches!(i.kind, Kind::Radio(true)))
            .map(|i| i.label.clone())
            .unwrap_or_default(),
        Kind::Entry | Kind::AddEntry => {
            let entries: Vec<&str> = items
                .iter()
                .filter(|i| i.kind == Kind::Entry)
                .map(|i| i.label.as_str())
                .collect();
            if entries.is_empty() {
                low_view::words::NONE.into()
            } else {
                entries.join(", ")
            }
        }
        _ => first.value.clone(),
    }
}

/// One setting as `list` prints it.
struct Line {
    page: Page,
    row: &'static Row,
    value: String,
    source: Option<String>,
    changed: bool,
}

impl Line {
    fn text(&self) -> String {
        let mut s = format!("{} › {}", self.page.title(), self.row.label);
        if !self.value.is_empty() {
            s.push_str(&format!(" = {}", self.value));
        }
        if let Some(src) = &self.source {
            s.push_str(&format!("  ({src})"));
        }
        if let Some(key) = self.row.key() {
            s.push_str(&format!("  [{key}]"));
        }
        s
    }

    fn json(&self) -> Value {
        json!({
            "section": self.page.slug(),
            "page": self.page.title(),
            "id": self.row.id,
            "key": self.row.key(),
            "label": self.row.label,
            "value": self.value,
            "source": self.source,
            "changed": self.changed,
            "applies": self.row.applies.tag(),
        })
    }
}

/// Every row of `pages`, as the screen shows it now.
fn lines(m: &AppModel, t: &TerminalState, pages: &[Page]) -> Vec<Line> {
    let mut out = Vec::new();
    for &page in pages {
        for group in terminal::layout(page) {
            for slot in group.slots {
                if slot.starts_with('+') {
                    continue;
                }
                let Some(row) = terminal::row(slot) else {
                    continue;
                };
                let items = terminal::row_items(m, t, row);
                let stored = !matches!(row.store, Store::None | Store::Unavailable(_));
                let marks = items.first().map(|i| i.marks.clone()).unwrap_or_default();
                out.push(Line {
                    page,
                    row,
                    value: value_words(&items),
                    source: stored.then(|| source_words(&marks.source)),
                    changed: marks.changed,
                });
            }
        }
    }
    out
}

fn list(
    rt: &tokio::runtime::Runtime,
    paths: &Paths,
    folder: Option<PathBuf>,
    cwd: &Path,
    changed: bool,
    section: Option<&str>,
    as_json: bool,
) -> anyhow::Result<ExitCode> {
    let pages: Vec<Page> = match section {
        Some(word) => match Page::find(word).filter(|p| !p.is_screen()) {
            Some(p) => vec![p],
            None => {
                let names: Vec<&str> = terminal::NAV
                    .iter()
                    .filter(|p| !p.is_screen())
                    .map(|p| p.slug())
                    .collect();
                return fail(
                    2,
                    format!(
                        "no section is named {word}. The sections: {}.",
                        names.join(", ")
                    ),
                );
            }
        },
        None => terminal::NAV
            .iter()
            .copied()
            .filter(|p| !p.is_screen())
            .collect(),
    };
    let (m, t) = read_model(rt, paths, folder, cwd);
    let lines: Vec<Line> = lines(&m, &t, &pages)
        .into_iter()
        .filter(|l| !changed || l.changed)
        .collect();
    if as_json {
        let rows: Vec<Value> = lines.iter().map(Line::json).collect();
        println!("{}", serde_json::to_string_pretty(&rows)?);
    } else {
        for l in &lines {
            println!("{}", l.text());
        }
    }
    Ok(ExitCode::SUCCESS)
}

// ---------------------------------------------------------------------------------------
// get, set, unset
// ---------------------------------------------------------------------------------------

/// The JSON at a dotted key.
fn at<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.')
        .try_fold(v, |v, part| v.get(part))
        .filter(|v| !v.is_null())
}

/// The value in effect for `key`: a trusted project's files (this computer's first), then
/// config.toml, then LOW's default.
fn effective<'a>(layers: &'a Layers, key: &str) -> Option<(&'a Value, Source)> {
    for scope in [Scope::ProjectLocal, Scope::Project] {
        if let Some(l) = layers.layer(scope)
            && l.trusted
            && l.error.is_none()
            && let Some(v) = at(&l.values, key)
        {
            let source = match scope {
                Scope::ProjectLocal => Source::ProjectLocal,
                _ => Source::Project,
            };
            return Some((v, source));
        }
    }
    if let Some(v) = at(&layers.user, key) {
        return Some((v, Source::User));
    }
    at(&layers.defaults, key).map(|v| (v, Source::Default))
}

/// A value as a script reads it: a string as it is, anything else as JSON.
fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn get(paths: &Paths, folder: Option<&Path>, key: &str) -> anyhow::Result<ExitCode> {
    if let Err(e) = low_core::settings::locate(key) {
        return fail(1, e);
    }
    let layers = low_core::settings::layers(paths, folder);
    match effective(&layers, key) {
        Some((v, _)) => {
            println!("{}", plain(v));
            Ok(ExitCode::SUCCESS)
        }
        None => fail(1, format!("{key} is not set.")),
    }
}

/// `VALUE` as JSON when it reads as JSON (`70`, `true`, `["a", "b"]`), else as text; text
/// too where the setting is text (`default_model = "123"`).
fn parse_value(text: &str, default: Option<&Value>) -> Value {
    let parsed = serde_json::from_str::<Value>(text).ok();
    match (parsed, default) {
        (_, Some(Value::String(_))) => Value::String(text.to_string()),
        (Some(v), _) => v,
        (None, _) => Value::String(text.to_string()),
    }
}

/// The file of `scope`, as `set` and `unset` say it.
fn file_words(paths: &Paths, scope: Scope, folder: Option<&Path>) -> String {
    low_core::settings::file_of(paths, scope, folder)
        .map(|f| Paths::pretty(&f))
        .unwrap_or_default()
}

/// `set` (with a value) and `unset` (without).
fn set(
    paths: &Paths,
    folder: Option<&Path>,
    key: &str,
    value: Option<&str>,
    scope: Scope,
) -> anyhow::Result<ExitCode> {
    use low_core::settings;
    let result = match value {
        Some(text) => {
            let defaults = serde_json::to_value(config::Config::default()).unwrap_or_default();
            let json = parse_value(text, at(&defaults, key));
            match settings::toml_value(&json, false) {
                Some(v) => settings::set_in(paths, scope, folder, key, v),
                None => {
                    return fail(
                        1,
                        format!("{text} is not a value for {key}; use `low settings unset {key}`."),
                    );
                }
            }
        }
        None => settings::unset_in(paths, scope, folder, key),
    };
    if let Err(e) = result {
        return fail(1, e);
    }
    let file = file_words(paths, scope, folder);
    match value {
        Some(text) => println!("{key} = {text}  ({file})"),
        None => println!("{key} taken out of {file}"),
    }
    if let Some(row) = terminal::row(key) {
        println!("It applies {}.", row.applies.words());
    }
    if scope == Scope::ProjectLocal
        && let Some(f) = folder
        && !low_core::trust::is_trusted(paths, f)
    {
        println!("LOW reads this project's files once you trust it (docs/trust.md).");
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_json_unless_the_setting_is_text() {
        assert_eq!(parse_value("70", Some(&json!(70))), json!(70));
        assert_eq!(parse_value("true", Some(&json!(false))), json!(true));
        assert_eq!(parse_value("[\"a\"]", None), json!(["a"]));
        assert_eq!(
            parse_value("low-light", Some(&json!("x"))),
            json!("low-light")
        );
        assert_eq!(parse_value("123", Some(&json!("x"))), json!("123"));
        assert_eq!(parse_value("anthropic/x", None), json!("anthropic/x"));
    }
}
