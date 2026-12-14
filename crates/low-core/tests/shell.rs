//! The session's shell on every OS (plan-windows-shell 2.1): which shell `[shell]` picks on
//! a made-up computer (Windows' rules are tested here on macOS and Linux too), how each is
//! started, the sentence the model is told, and, on unix, a command run the way `bash`
//! runs it. Windows' own runs are in `shell_windows.rs`.

use low_core::config::ShellConfig;
use low_core::shell::detect::FakeEnv;
use low_core::shell::invoke::{self, POWERSHELL_FLAGS, msvc_quote, msys_quote};
use low_core::shell::{SHELL_NOTE_LIVE, ShellSpec};
use low_types::{ShellChoice, ShellKind};
use std::path::PathBuf;

fn cfg(windows: ShellChoice) -> ShellConfig {
    ShellConfig {
        windows,
        ..ShellConfig::default()
    }
}

fn found(c: &ShellConfig, env: &FakeEnv) -> (ShellKind, String, Option<ShellChoice>) {
    let s = ShellSpec::resolve_in(c, env);
    (s.kind, s.program.display().to_string(), s.missing)
}

const GIT: &str = r"C:\Program Files\Git\bin\bash.exe";
const PWSH: &str = r"C:\Program Files\PowerShell\7\pwsh.exe";
const PS51: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
const CMD: &str = r"C:\Windows\System32\cmd.exe";

/// A Windows computer with everything installed where the installers put it.
fn full_windows() -> FakeEnv {
    FakeEnv::windows()
        .var("ProgramFiles", r"C:\Program Files")
        .var(
            "PATH",
            r"C:\Windows\System32;C:\Program Files\Git\cmd;C:\Program Files\PowerShell\7",
        )
        .file(r"C:\Windows\System32\bash.exe")
        .file(r"C:\Program Files\Git\cmd\git.exe")
        .file(GIT)
        .file(PWSH)
        .file(PS51)
        .file(CMD)
}

#[test]
fn macos_and_linux_run_bash_else_sh_whatever_windows_says() {
    for choice in ShellChoice::ALL {
        let c = cfg(choice);
        assert_eq!(
            found(&c, &FakeEnv::unix().file("/bin/bash")),
            (ShellKind::Bash, "/bin/bash".into(), None)
        );
        assert_eq!(
            found(&c, &FakeEnv::unix()),
            (ShellKind::Sh, "/bin/sh".into(), None)
        );
    }
}

#[test]
fn auto_takes_git_bash_then_pwsh_then_powershell_and_cmd_last() {
    let auto = cfg(ShellChoice::Auto);
    assert_eq!(
        found(&auto, &full_windows()),
        (ShellKind::GitBash, GIT.into(), None)
    );
    // No Git: PowerShell 7 on PATH.
    let no_git = FakeEnv::windows()
        .var("PATH", r"C:\Windows\System32;C:\tools\pwsh")
        .file(r"C:\tools\pwsh\pwsh.exe")
        .file(PS51);
    assert_eq!(
        found(&auto, &no_git),
        (ShellKind::Pwsh, r"C:\tools\pwsh\pwsh.exe".into(), None)
    );
    // PowerShell 7 not on PATH: where its installer puts it.
    let installed = FakeEnv::windows()
        .var("ProgramW6432", r"C:\Program Files")
        .file(PWSH)
        .file(PS51);
    assert_eq!(
        found(&auto, &installed),
        (ShellKind::Pwsh, PWSH.into(), None)
    );
    // Windows PowerShell 5.1, under SystemRoot.
    let ps = FakeEnv::windows()
        .var("SystemRoot", r"D:\Win")
        .file(r"D:\Win\System32\WindowsPowerShell\v1.0\powershell.exe");
    assert_eq!(
        found(&auto, &ps),
        (
            ShellKind::Powershell,
            r"D:\Win\System32\WindowsPowerShell\v1.0\powershell.exe".into(),
            None
        )
    );
    // Nothing: cmd, by its full path when it is there.
    assert_eq!(
        found(&auto, &FakeEnv::windows().file(CMD)),
        (ShellKind::Cmd, CMD.into(), None)
    );
    assert_eq!(
        found(&auto, &FakeEnv::windows()),
        (ShellKind::Cmd, "cmd.exe".into(), None)
    );
}

#[test]
fn git_bash_is_found_from_git_on_path_in_each_layout_and_never_wsl() {
    let auto = cfg(ShellChoice::Auto);
    for git in [
        r"D:\Git\cmd\git.exe",
        r"D:\Git\bin\git.exe",
        r"D:\Git\mingw64\bin\git.exe",
    ] {
        let dir = &git[..git.rfind('\\').unwrap()];
        let env = FakeEnv::windows()
            .var("PATH", &format!(r"C:\Windows\System32;{dir}"))
            .file(git)
            .file(r"D:\Git\bin\bash.exe")
            .file(r"D:\Git\usr\bin\bash.exe");
        assert_eq!(
            found(&auto, &env),
            (ShellKind::GitBash, r"D:\Git\bin\bash.exe".into(), None),
            "{git}"
        );
    }
    // A user install, and Scoop's.
    let local = FakeEnv::windows()
        .var("LocalAppData", r"C:\Users\me\AppData\Local")
        .file(r"C:\Users\me\AppData\Local\Programs\Git\bin\bash.exe");
    assert_eq!(found(&auto, &local).0, ShellKind::GitBash);
    let scoop = FakeEnv::windows()
        .var("USERPROFILE", r"C:\Users\me")
        .file(r"C:\Users\me\scoop\apps\git\current\bin\bash.exe");
    assert_eq!(
        found(&auto, &scoop).1,
        r"C:\Users\me\scoop\apps\git\current\bin\bash.exe"
    );
    // WSL's bash.exe: in System32, and the Store alias. A git.exe beside them does not
    // make them Git's.
    let wsl = FakeEnv::windows()
        .var(
            "PATH",
            r"C:\Windows\System32;C:\Users\me\AppData\Local\Microsoft\WindowsApps",
        )
        .file(r"C:\Windows\System32\bash.exe")
        .file(r"C:\Windows\System32\git.exe")
        .file(r"C:\Windows\bin\bash.exe")
        .file(r"C:\Users\me\AppData\Local\Microsoft\WindowsApps\git.exe")
        .file(r"C:\Users\me\AppData\Local\Microsoft\WindowsApps\bin\bash.exe")
        .file(PS51);
    assert_eq!(found(&auto, &wsl).0, ShellKind::Powershell);
}

#[test]
fn a_chosen_shell_wins_and_one_not_found_falls_back_and_says_so() {
    let env = full_windows();
    assert_eq!(
        found(&cfg(ShellChoice::Cmd), &env),
        (ShellKind::Cmd, CMD.into(), None)
    );
    assert_eq!(
        found(&cfg(ShellChoice::Pwsh), &env),
        (ShellKind::Pwsh, PWSH.into(), None)
    );
    assert_eq!(
        found(&cfg(ShellChoice::Powershell), &env),
        (ShellKind::Powershell, PS51.into(), None)
    );
    // pwsh chosen, not installed: auto's order, and the spec says which was missing.
    let no_pwsh = FakeEnv::windows().file(PS51);
    assert_eq!(
        found(&cfg(ShellChoice::Pwsh), &no_pwsh),
        (ShellKind::Powershell, PS51.into(), Some(ShellChoice::Pwsh))
    );
    // `[shell] path` for the chosen shell, when it is there.
    let mut c = cfg(ShellChoice::GitBash);
    c.path = Some(PathBuf::from(r"E:\PortableGit\bin\bash.exe"));
    let portable = env.clone().file(r"E:\PortableGit\bin\bash.exe");
    assert_eq!(
        found(&c, &portable),
        (
            ShellKind::GitBash,
            r"E:\PortableGit\bin\bash.exe".into(),
            None
        )
    );
    // Not there: where LOW looks for that shell.
    assert_eq!(found(&c, &env), (ShellKind::GitBash, GIT.into(), None));
    // With `auto`, a path is taken by its file name.
    let mut a = cfg(ShellChoice::Auto);
    a.path = Some(PathBuf::from(r"E:\pwsh\pwsh.exe"));
    assert_eq!(
        found(&a, &env.clone().file(r"E:\pwsh\pwsh.exe")),
        (ShellKind::Pwsh, r"E:\pwsh\pwsh.exe".into(), None)
    );
}

fn args(spec: &ShellSpec, command: &str) -> Vec<String> {
    spec.command_line(command)
        .args()
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn each_shell_is_started_as_the_plan_says() {
    let bash = ShellSpec::new(ShellKind::Bash, "/bin/bash");
    assert_eq!(args(&bash, "echo hi"), ["-c", "echo hi"]);
    assert_eq!(
        bash.command_line("echo hi").windows_args(),
        r#"-c "echo hi""#
    );

    let git = ShellSpec::new(ShellKind::GitBash, GIT);
    assert_eq!(
        args(&git, "echo hi"),
        ["--noprofile", "--norc", "-c", "echo hi"]
    );
    assert_eq!(
        git.command_line(r#"echo "a\b" 'c'"#).windows_args(),
        r#"--noprofile --norc -c "echo \"a\\b\" 'c'""#
    );

    for kind in [ShellKind::Pwsh, ShellKind::Powershell] {
        let ps = ShellSpec::new(kind, PWSH);
        let a = args(&ps, "Get-Date");
        assert_eq!(a[..a.len() - 1], *POWERSHELL_FLAGS);
        assert_eq!(a.last().unwrap(), &invoke::powershell_script("Get-Date"));
        let w = ps.command_line("Get-Date").windows_args();
        assert!(
            w.starts_with("-NoLogo -NoProfile -NonInteractive -OutputFormat Text -Command \""),
            "{w}"
        );
        // No cache folder given: no module cache variable.
        assert!(ps.command_line("Get-Date").env().is_empty());
    }

    let cmd = ShellSpec::new(ShellKind::Cmd, CMD);
    assert_eq!(
        args(&cmd, r#"echo "a b" & dir"#),
        ["/D", "/S", "/C", r#"chcp 65001 >NUL & echo "a b" & dir"#]
    );
    assert_eq!(
        cmd.command_line(r#"echo "a b""#).windows_args(),
        r#"/D /S /C "chcp 65001 >NUL & echo "a b"""#
    );
    assert_eq!(cmd.command_line("x").text(), "x");
}

#[test]
fn the_powershell_wrapper_is_pinned() {
    assert_eq!(
        invoke::powershell_script("cargo test"),
        "$ProgressPreference = 'SilentlyContinue'\n\
         try { [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false) } catch {}\n\
         $OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n\
         $LowErrors = $Error.Count\n\
         cargo test\n\
         if ($? -and $Error.Count -le $LowErrors) { exit 0 }\n\
         if ($LASTEXITCODE) { exit $LASTEXITCODE }\n\
         exit 1\n"
    );
}

/// The C runtime's rule, as Rust's own `Command` quotes on Windows.
#[test]
fn msvc_quoting_round_trips_the_c_runtime_rules() {
    let q = |a: &str| {
        let mut s = String::new();
        msvc_quote(a, &mut s);
        s
    };
    assert_eq!(q("plain"), "plain");
    assert_eq!(q(""), r#""""#);
    assert_eq!(q("a b"), r#""a b""#);
    assert_eq!(q(r#"say "hi""#), r#""say \"hi\"""#);
    assert_eq!(q(r"C:\dir\"), r"C:\dir\");
    assert_eq!(q(r"C:\my dir\"), r#""C:\my dir\\""#);
    assert_eq!(q(r#"a\"b"#), r#""a\\\"b""#);
    assert_eq!(q("line1\nline2"), "\"line1\nline2\"");
}

/// The MSYS runtime unquotes and globs each word: anything but a plain word is quoted
/// with `\` and `"` escaped, and a drive at the start is kept off its path rule.
#[test]
fn msys_quoting_escapes_backslashes_and_quotes() {
    let q = |a: &str| {
        let mut s = String::new();
        msys_quote(a, &mut s);
        s
    };
    assert_eq!(q("--norc"), "--norc");
    assert_eq!(q("C:/x/y.sh"), "C:/x/y.sh");
    assert_eq!(q("ls *.rs"), r#""ls *.rs""#);
    assert_eq!(q("*"), r#""*""#);
    assert_eq!(q("@file"), r#""@file""#);
    assert_eq!(q(r"printf '%s\n' a\\b"), r#""printf '%s\\n' a\\\\b""#);
    assert_eq!(q(r#"echo "x""#), r#""echo \"x\"""#);
    assert_eq!(q(r"C:\tools\x.exe --v"), r#"" C:\\tools\\x.exe --v""#);
    // A path with `/` needs no space: nothing in it is read differently.
    assert_eq!(q("C:/Users/RUNNER~1/x.sh"), r#""C:/Users/RUNNER~1/x.sh""#);
    assert_eq!(q("héllo ✓"), "\"héllo ✓\"");
    assert_eq!(q(""), r#""""#);
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "low-shell-{name}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Past the command-line limit, the command goes to a file the shell reads and removes.
#[test]
fn long_commands_go_through_a_file_in_the_cache_folder() {
    let cache = temp("long");
    let long = "echo 0123456789\n".repeat(2500); // 40,000 characters
    assert!(long.len() >= 40_000);

    let git = ShellSpec::new(ShellKind::GitBash, GIT).with_cache(&cache);
    let a = args(&git, &long);
    assert_eq!(
        a[..4],
        [
            "--noprofile",
            "--norc",
            "-c",
            r#"eval "$(cat -- "$0"; rm -f -- "$0")""#
        ]
    );
    let file = PathBuf::from(&a[4]);
    assert!(a[4].ends_with(".sh") && !a[4].contains('\\'), "{}", a[4]);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), long);

    let ps = ShellSpec::new(ShellKind::Pwsh, PWSH).with_cache(&cache);
    let line = ps.command_line(&long);
    let a = args(&ps, &long);
    let boot = a.last().unwrap();
    assert!(boot.len() < 1000, "{boot}");
    assert!(boot.starts_with("$p = '") && boot.ends_with("& ([scriptblock]::Create($s))"));
    let path = boot["$p = '".len()..boot.find("';").unwrap()].to_string();
    assert!(path.ends_with(".ps1"));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        invoke::powershell_script(&long)
    );
    // PowerShell's module cache goes under LOW's cache folder.
    let (k, v) = &line.env()[0];
    assert_eq!(k, "PSModuleAnalysisCachePath");
    assert_eq!(
        PathBuf::from(v),
        cache.join("powershell").join("ModuleAnalysisCache")
    );
    assert!(cache.join("powershell").is_dir());

    // A short command stays on the command line.
    assert_eq!(args(&ps, "Get-Date").len(), POWERSHELL_FLAGS.len() + 1);
    let _ = std::fs::remove_dir_all(&cache);
}

/// `cmd /C` runs only a command's first line, and takes at most 8,191 characters: a
/// longer or multi-line one goes to a batch file that turns UTF-8 on first.
#[test]
fn cmd_runs_multi_line_and_long_commands_from_a_batch_file() {
    let cache = temp("cmd");
    let cmd = ShellSpec::new(ShellKind::Cmd, CMD).with_cache(&cache);
    for command in ["echo one\necho two".to_string(), "echo x & ".repeat(1000)] {
        let a = args(&cmd, &command);
        assert_eq!(a[..3], ["/D", "/S", "/C"]);
        let quoted = &a[3];
        assert!(
            quoted.starts_with('"') && quoted.ends_with(".cmd\""),
            "{quoted}"
        );
        let text = std::fs::read_to_string(&quoted[1..quoted.len() - 1]).unwrap();
        assert_eq!(
            text,
            format!(
                "@echo off\r\nchcp 65001 >NUL\r\n{}\r\n",
                command.replace('\n', "\r\n")
            )
        );
        assert!(
            cmd.command_line(&command)
                .windows_args()
                .starts_with("/D /S /C \"\"")
        );
    }
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn the_note_is_fixed_per_shell_and_held_back_until_the_prompt_changes() {
    let note = |k| ShellSpec::new(k, "x").note_text();
    assert_eq!(note(ShellKind::Bash), "");
    assert_eq!(note(ShellKind::Sh), "");
    assert_eq!(
        note(ShellKind::GitBash),
        r"Commands run in Git Bash on Windows: POSIX commands work, and Windows programs take C:\ paths."
    );
    assert_eq!(
        note(ShellKind::Pwsh),
        "Commands run in PowerShell 7: use PowerShell syntax; && and || work."
    );
    assert_eq!(
        note(ShellKind::Powershell),
        "Commands run in Windows PowerShell 5.1: use PowerShell syntax; there is no &&, so join with ; and if ($?) { … }. Write files with the write tool, not > or Set-Content."
    );
    assert_eq!(
        note(ShellKind::Cmd),
        "Commands run in cmd.exe: use cmd syntax (dir, type, findstr); & and && join commands."
    );
    // Not in the prompt until lane FLIP: the request's prefix is unchanged.
    for k in [
        ShellKind::GitBash,
        ShellKind::Pwsh,
        ShellKind::Powershell,
        ShellKind::Cmd,
    ] {
        let s = ShellSpec::new(k, "x");
        assert_eq!(s.note(), if SHELL_NOTE_LIVE { s.note_text() } else { "" });
    }
    let names: Vec<_> = [
        ShellKind::Bash,
        ShellKind::GitBash,
        ShellKind::Pwsh,
        ShellKind::Powershell,
        ShellKind::Cmd,
    ]
    .map(|k| ShellSpec::new(k, "x").name())
    .to_vec();
    assert_eq!(
        names,
        [
            "bash",
            "Git Bash",
            "PowerShell 7",
            "Windows PowerShell 5.1",
            "cmd"
        ]
    );
}

#[test]
fn a_shell_change_on_resume_is_told_once_in_these_words() {
    let pwsh = ShellSpec::new(ShellKind::Pwsh, PWSH);
    assert_eq!(
        pwsh.change_reminder("cmd").as_deref(),
        Some("Commands now run in PowerShell 7; earlier in this conversation they ran in cmd.")
    );
    assert_eq!(pwsh.change_reminder("PowerShell 7"), None);
}

#[test]
fn an_execution_policy_refusal_ends_with_the_cmd_that_runs_the_same() {
    let ps = ShellSpec::new(ShellKind::Powershell, PS51);
    let out = "npm : File C:\\Program Files\\nodejs\\npm.ps1 cannot be loaded because running scripts is disabled on this system. For more information, see about_Execution_Policies.";
    assert_eq!(
        ps.result_hint("npm test", out).as_deref(),
        Some(
            "[shell] PowerShell's execution policy stopped a script. \"npm.cmd test\" runs the same thing."
        )
    );
    assert_eq!(ps.result_hint("npm test", "ok"), None);
    let git = ShellSpec::new(ShellKind::GitBash, GIT);
    assert_eq!(git.result_hint("npm test", out), None);
}

/// On unix the spec runs as `bash` runs it: through `proc::spawn`, the command's quotes,
/// non-ASCII text and exit code intact.
#[cfg(unix)]
#[tokio::test]
async fn a_command_runs_in_the_resolved_shell_with_its_text_and_exit_code() {
    let dir = temp("run");
    let spec = ShellSpec::default();
    let run = |command: &str| {
        let mut c = spec.command_line(command).command(&dir);
        c.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let (child, tree) = low_core::proc::spawn(&mut c).unwrap();
        async move {
            let out = child.wait_with_output().await.unwrap();
            tree.release();
            (String::from_utf8(out.stdout).unwrap(), out.status.code())
        }
    };
    assert_eq!(
        run(r#"echo "héllo ✓ 'q'" && echo two"#).await,
        ("héllo ✓ 'q'\ntwo\n".to_string(), Some(0))
    );
    assert_eq!(run("exit 3").await.1, Some(3));
    let _ = std::fs::remove_dir_all(&dir);
}
