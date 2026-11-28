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

const CHILD_LEAN: &str = "You are a LOW sub-agent: you do one task for another agent, in the user's project, through tools.

Rules:
- Work only on the task you are given. You cannot ask anyone anything and cannot edit files.
- Look before you answer: read files and search with grep/glob instead of guessing. Search inside the project only.
- Run commands with bash only to read or check (build, test, git log); never change anything.
- End with a short report: what you found, naming files as path:line. The report is all the other agent sees.";

const CHILD_FULL: &str = "You are a LOW sub-agent: another agent gave you one self-contained task in the user's project, and you work on it through tools.

How to work:
- Do only the task you were given; everything you need is in it. You cannot ask the user or the other agent anything, so decide for yourself.
- You cannot edit or write files. Investigate: read the relevant files, search with grep and glob, and prefer targeted reads (offset/limit) of large files. Search inside the project only.
- Use `bash` only for commands that read or check (building, testing, git log, listing). Never run commands that change files, data or settings.
- Tool results that are too large are truncated; the full output is saved to the file named in the result.
- Be economical: you have a limited number of steps, time and tokens.

When you are done, answer with a report: what you found or concluded, with every file you rely on named as path:line. The other agent sees only that report, not your tool calls.";

pub fn build(profile: Profile, env: &PromptEnv, memory: &str, extra: Option<&str>) -> String {
    let base = match profile {
        Profile::Lean => LEAN,
        Profile::Full => FULL,
    };
    compose(base, env, memory, extra)
}

/// A sub-agent's system prompt (`task`): one job, no user, no edits, a report at the end.
pub fn build_child(profile: Profile, env: &PromptEnv, memory: &str) -> String {
    let base = match profile {
        Profile::Lean => CHILD_LEAN,
        Profile::Full => CHILD_FULL,
    };
    compose(base, env, memory, None)
}

fn compose(base: &str, env: &PromptEnv, memory: &str, extra: Option<&str>) -> String {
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

    #[test]
    fn a_sub_agents_prompt_is_its_own_and_stays_small_when_lean() {
        let env = PromptEnv {
            cwd: "/p".into(),
            os: "macos".into(),
            date: "2026-11-27".into(),
            git_repo: false,
            shell: "bash".into(),
        };
        let lean = build_child(Profile::Lean, &env, "# Memory\nuse tabs");
        let toks = low_providers::tokens::estimate(&lean, 3.6);
        assert!(toks < 300, "lean child prompt is {toks} tokens");
        assert!(lean.contains("sub-agent") && lean.contains("cannot edit"));
        assert!(lean.ends_with("use tabs"));
        let full = build_child(Profile::Full, &env, "");
        assert!(full.contains("path:line") && !full.contains("todo"));
        assert!(full.contains("working directory /p"));
    }
}
