//! What the terminal's settings area runs on in `low` (plan-tui-settings 5.6): a host that
//! starts the first time Settings needs it, and the requests that need the terminal put
//! aside (the editor, `low setup`).
//!
//! [`TerminalHost`] is the screen's `AppHost`. Its first effect starts the host (in `low`,
//! the embedded one that shares the session's hub, MCP servers and file store) and a
//! `low_fx::Executor` on it, whose outcomes and the host's events go to the receiver the
//! TUI was given. A run that never opens Settings never starts it.
//!
//! [`TerminalRequests`] opens a file in the editor at a line, reads the configuration again
//! after, and runs `low setup`'s questions.

use low_core::config::{Paths, project};
use low_core::host::Host;
use low_tui::{AppHost, Request, Requests};
use low_types::{AppEvent, ProjectId};
use low_view::app::settings::SettingsEffect;
use low_view::app::{AppAction, Effect, Outcome, TerminalEffect};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::mpsc;

/// Starts the host: the host and its events (`None` when someone else took them).
type Start = Box<dyn Fn() -> (Host, Option<mpsc::UnboundedReceiver<AppEvent>>) + Send + Sync>;

/// The settings area's host in the terminal, started on first use.
pub struct TerminalHost {
    start: Start,
    rt: tokio::runtime::Handle,
    /// Where outcomes and events go: the receiver of the interface running now.
    out: Arc<Mutex<mpsc::UnboundedSender<AppAction>>>,
    /// The folder Settings is open in, for a project's layers and "this project, only for
    /// you"; `None` outside a project.
    folder: Option<PathBuf>,
    /// Values the command line set for this run (`default_model` by `--model`).
    flags: Vec<(String, String)>,
    fx: OnceLock<low_fx::Executor>,
}

impl TerminalHost {
    /// A host `start` makes when first needed, and the receiver of what comes of its
    /// effects and its events.
    pub fn new(
        start: impl Fn() -> (Host, Option<mpsc::UnboundedReceiver<AppEvent>>) + Send + Sync + 'static,
        rt: tokio::runtime::Handle,
        folder: Option<PathBuf>,
        flags: Vec<(String, String)>,
    ) -> (Self, mpsc::UnboundedReceiver<AppAction>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let host = TerminalHost {
            start: Box::new(start),
            rt,
            out: Arc::new(Mutex::new(tx)),
            folder,
            flags,
            fx: OnceLock::new(),
        };
        (host, rx)
    }

    /// A new receiver for the next interface (the last one's ended with it).
    pub fn receiver(&self) -> mpsc::UnboundedReceiver<AppAction> {
        let (tx, rx) = mpsc::unbounded_channel();
        *self.out.lock().unwrap() = tx;
        rx
    }

    fn send(&self, a: AppAction) {
        let _ = self.out.lock().unwrap().send(a);
    }

    /// The executor, started now when it has not been.
    fn executor(&self) -> &low_fx::Executor {
        self.fx.get_or_init(|| {
            let _rt = self.rt.enter();
            let (host, events) = (self.start)();
            let out = self.out.clone();
            let fx = low_fx::Executor::new(host, self.rt.clone(), move |a| {
                let _ = out.lock().unwrap().send(a);
            })
            .with_project(self.folder.clone(), self.flags.clone());
            if let Some(events) = events {
                fx.forward(events);
            }
            fx
        })
    }

    /// The host, when it has started.
    pub fn started(&self) -> Option<Host> {
        self.fx.get().map(|fx| fx.host().clone())
    }

    /// Read the configuration again after the editor or setup changed it, and read
    /// Settings again so the screen shows what the files say now.
    pub fn reread(&self) {
        let Some(fx) = self.fx.get() else {
            return;
        };
        let _ = fx.host().reload_config();
        for e in [
            Effect::Settings(SettingsEffect::Load),
            Effect::Terminal(TerminalEffect::Layers(None)),
        ] {
            if let Some(o) = fx.run(e) {
                self.send(AppAction::Done(o));
            }
        }
    }
}

impl AppHost for TerminalHost {
    fn run(&self, effect: Effect) -> Option<Outcome> {
        self.executor().run(effect)
    }

    fn project(&self) -> Option<ProjectId> {
        let folder = self.folder.as_ref()?;
        let real = low_types::fs::canonicalize(folder).unwrap_or_else(|_| folder.clone());
        self.executor()
            .host()
            .projects()
            .into_iter()
            .find(|p| {
                low_types::fs::canonicalize(&p.path).unwrap_or_else(|_| p.path.clone()) == real
            })
            .map(|p| p.id)
    }
}

/// The folder `low` runs in, when it is a project: it has LOW's settings folder, or LOW
/// knows it as a project.
pub fn project_folder(paths: &Paths, cwd: &Path) -> Option<PathBuf> {
    if project::settings_file(cwd)
        .parent()
        .is_some_and(Path::is_dir)
    {
        return Some(cwd.to_path_buf());
    }
    let real = low_types::fs::canonicalize(cwd).ok()?;
    low_core::project::Projects::load(paths)
        .list()
        .into_iter()
        .any(|p| low_types::fs::canonicalize(&p.path).is_ok_and(|q| q == real))
        .then(|| cwd.to_path_buf())
}

// ---------------------------------------------------------------------------------------
// The editor and setup
// ---------------------------------------------------------------------------------------

/// The editor to run: `$VISUAL`, else `$EDITOR`, else `[app] editor`, else `vi`
/// (`notepad` on Windows).
pub fn editor(env: impl Fn(&str) -> Option<String>, app_editor: Option<&str>) -> String {
    ["VISUAL", "EDITOR"]
        .into_iter()
        .filter_map(|k| env(k).filter(|v| !v.trim().is_empty()))
        .next()
        .or_else(|| {
            app_editor
                .filter(|v| !v.trim().is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| if cfg!(windows) { "notepad" } else { "vi" }.into())
}

/// The command line that opens `file` at `line` in `editor` (a program and its
/// arguments, split at spaces): `+N file` for vi, vim, nvim, nano, emacs, hx, micro and
/// kak; `-g file:N` for VS Code; `file:N` for Zed and Sublime Text; the file alone for any
/// other. A template with `{path}` (`[app] editor`) is filled in instead. The editors
/// that would return at once are asked to wait.
pub fn editor_command(editor: &str, file: &Path, line: Option<u32>) -> Vec<OsString> {
    let mut words: Vec<String> = editor.split_whitespace().map(str::to_string).collect();
    if words.is_empty() {
        words.push("vi".into());
    }
    let path = file.display().to_string();
    if words.iter().any(|w| w.contains("{path}")) {
        let n = line.unwrap_or(1).to_string();
        return words
            .iter()
            .map(|w| w.replace("{path}", &path).replace("{line}", &n).into())
            .collect();
    }
    let name = Path::new(&words[0])
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let has = |flags: &[&str]| words.iter().any(|w| flags.contains(&w.as_str()));
    let mut args: Vec<String> = Vec::new();
    match (name.as_str(), line) {
        ("vi" | "vim" | "nvim" | "nano" | "emacs" | "hx" | "micro" | "kak", Some(n)) => {
            args.push(format!("+{n}"));
            args.push(path);
        }
        ("code" | "code-insiders" | "codium", _) => {
            if !has(&["--wait", "-w"]) {
                args.push("--wait".into());
            }
            match line {
                Some(n) => args.extend(["-g".into(), format!("{path}:{n}")]),
                None => args.push(path),
            }
        }
        ("zed" | "subl", _) => {
            if !has(&["--wait", "-w"]) {
                args.push("--wait".into());
            }
            args.push(match line {
                Some(n) => format!("{path}:{n}"),
                None => path,
            });
        }
        _ => args.push(path),
    }
    words.into_iter().chain(args).map(OsString::from).collect()
}

/// Run `command` with the terminal's own input and output, and wait for it.
fn run_editor(command: &[OsString]) -> Result<(), String> {
    let (program, args) = command.split_first().ok_or("no editor")?;
    let status = std::process::Command::new(program)
        .args(args)
        .status()
        .map_err(|e| format!("Could not run {}: {e}", program.to_string_lossy()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "{} ended with {status}.",
            Path::new(program).display()
        ))
    }
}

/// The requests `low`'s settings area makes with the terminal put aside.
pub struct TerminalRequests {
    pub paths: Paths,
    pub host: Arc<TerminalHost>,
}

impl Requests for TerminalRequests {
    fn handle(&mut self, request: Request) -> Option<String> {
        let said = match request {
            Request::Edit { file, line } => {
                let app_editor = low_core::config::load_user(&self.paths)
                    .ok()
                    .and_then(|c| c.app.editor);
                let editor = editor(|k| std::env::var(k).ok(), app_editor.as_deref());
                run_editor(&editor_command(&editor, &file, line)).err()
            }
            Request::Setup => {
                let paths = self.paths.clone();
                tokio::task::block_in_place(|| {
                    tokio::runtime::Handle::current().block_on(crate::setup::run(&paths))
                })
                .err()
                .map(|e| format!("{e:#}"))
            }
            // The TUI does these itself.
            Request::Copy(_) | Request::Open(_) | Request::Reveal(_) | Request::Link(_) => None,
        };
        // Whatever the editor did: read the files again, and say a file that does not
        // parse (the screen's banner shows it with its line).
        self.host.reread();
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(editor: &str, line: Option<u32>) -> Vec<String> {
        editor_command(editor, Path::new("/home/a/config.toml"), line)
            .into_iter()
            .map(|s| s.into_string().unwrap())
            .collect()
    }

    #[test]
    fn each_editor_is_opened_at_the_line_its_own_way() {
        for vi in ["vi", "vim", "nvim", "nano", "emacs", "hx", "micro", "kak"] {
            assert_eq!(cmd(vi, Some(12)), [vi, "+12", "/home/a/config.toml"]);
            assert_eq!(cmd(vi, None), [vi, "/home/a/config.toml"]);
        }
        assert_eq!(
            cmd("/usr/bin/nvim", Some(3)),
            ["/usr/bin/nvim", "+3", "/home/a/config.toml"]
        );
        assert_eq!(
            cmd("code", Some(7)),
            ["code", "--wait", "-g", "/home/a/config.toml:7"]
        );
        assert_eq!(
            cmd("code --wait", Some(7)),
            ["code", "--wait", "-g", "/home/a/config.toml:7"]
        );
        assert_eq!(
            cmd("zed", Some(2)),
            ["zed", "--wait", "/home/a/config.toml:2"]
        );
        assert_eq!(
            cmd("subl -w", Some(2)),
            ["subl", "-w", "/home/a/config.toml:2"]
        );
        assert_eq!(cmd("ed", Some(2)), ["ed", "/home/a/config.toml"]);
        assert_eq!(
            cmd("mate {path} --line {line}", Some(9)),
            ["mate", "/home/a/config.toml", "--line", "9"]
        );
    }

    #[test]
    fn the_editor_is_visual_then_editor_then_the_apps_then_vi() {
        let env = |vars: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                vars.iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(
            editor(env(&[("VISUAL", "nvim"), ("EDITOR", "nano")]), Some("zed")),
            "nvim"
        );
        assert_eq!(editor(env(&[("EDITOR", "nano")]), Some("zed")), "nano");
        assert_eq!(
            editor(env(&[("EDITOR", " ")]), Some("zed {path}")),
            "zed {path}"
        );
        let fallback = if cfg!(windows) { "notepad" } else { "vi" };
        assert_eq!(editor(env(&[]), None), fallback);
    }
}
