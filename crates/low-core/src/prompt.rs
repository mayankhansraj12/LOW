//! System prompts. The lean profile (local models) stays near 400 tokens because every
//! token is re-read at the start of each epoch.

use crate::tools::Profile;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct PromptEnv {
    pub cwd: String,
    pub os: String,
    pub date: String,
    pub git_repo: bool,
    pub shell: String,
}

impl PromptEnv {
    pub fn detect(cwd: &Path) -> Self {
        let date = jiff::ZonedDateTime::now().date().to_string();
        let git_repo = cwd.ancestors().any(|d| d.join(".git").exists());
        let shell = if cfg!(windows) {
            "cmd".to_string()
        } else if Path::new("/bin/bash").exists() {
            "bash".to_string()
        } else {
            "sh".to_string()
        };
        Self {
            cwd: cwd.display().to_string(),
            os: std::env::consts::OS.to_string(),
            date,
            git_repo,
            shell,
        }
    }
}

const LEAN: &str = "You are LOW, a coding assistant working in the user's project through tools.

Rules:
- Look before you answer: read files and search with grep/glob instead of guessing.
- Read only what you need; use offset/limit for big files. Search inside the project, never the whole disk.
- Before editing a file, read it. Make small, exact edits with the edit tool; keep the existing style.
- Run commands with bash only when useful (build, test, git). Never run destructive commands unless asked.
- If a tool result is truncated, the full output is in the file it names; read that file if you need more.
- For multi-step work keep a todo list. When finished, answer briefly: what you found or changed.";

const FULL: &str = "You are LOW, an AI coding assistant that works in the user's project through tools.

How to work:
- Investigate before answering: read the relevant files and search with grep and glob rather than guessing. Prefer targeted reads (offset/limit) over reading whole large files.
- Search inside the project only; never scan the whole filesystem.
- Read a file before editing it. Use `edit` for precise changes (enough context to be unique) and `write` only for new files or full rewrites. Follow the existing code style, naming and structure.
- Use `bash` for building, testing, git and other commands that need a shell. Commands are non-interactive. Never run destructive or irreversible commands (deleting data, force-pushing, changing system settings) unless the user explicitly asks.
- Tool results that are too large are truncated; the full output is saved to the file named in the result, which you can read or grep.
- For tasks with several steps, keep a todo list with the `todo` tool and update it as you go.
- If you are in plan mode, investigate and then present a plan with `exit_plan` before changing anything.
- Ask the user only when a decision is genuinely theirs to make.

When you finish, reply concisely: what you changed or found, and anything the user must do next. Reference files as path:line.";

pub fn build(profile: Profile, env: &PromptEnv, memory: &str, extra: Option<&str>) -> String {
    let base = match profile {
        Profile::Lean => LEAN,
        Profile::Full => FULL,
    };
    let mut s = String::with_capacity(base.len() + memory.len() + 256);
    s.push_str(base);
    s.push_str(&format!(
        "\n\nEnvironment: working directory {}; OS {}; shell {}; date {}{}.",
        env.cwd,
        env.os,
        env.shell,
        env.date,
        if env.git_repo {
            "; this is a git repository"
        } else {
            ""
        }
    ));
    if let Some(x) = extra.filter(|x| !x.trim().is_empty()) {
        s.push_str("\n\n");
        s.push_str(x.trim());
    }
    if !memory.is_empty() {
        s.push_str("\n\n");
        s.push_str(memory.trim_end());
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lean_prompt_stays_small() {
        let env = PromptEnv {
            cwd: "/p".into(),
            os: "macos".into(),
            date: "2026-11-27".into(),
            git_repo: true,
            shell: "bash".into(),
        };
        let p = build(Profile::Lean, &env, "", None);
        let toks = low_providers::tokens::estimate(&p, 3.6);
        assert!(toks < 450, "lean prompt is {toks} tokens");
        assert!(p.contains("git repository"));
    }
}
