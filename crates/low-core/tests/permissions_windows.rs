//! How rules match in the cmd and PowerShell dialects, and the credential stores on
//! Windows. Deny and ask rules meet each part as the shell reads it, with `.exe` and the
//! program's folder off and PowerShell's aliases as the cmdlets they name; allow rules
//! meet the text as written and that reading too; all of it ignoring case. Every test
//! runs on every OS: the dialects classify strings.
//!
//! Commands are classified, not run.

use low_core::config::PermissionsConfig;
use low_core::permissions::{
    AutoBasis, Dialect, Permissions, SENSITIVE, Verdict, classify_with, sensitive_dirs,
};
use low_core::tools::Bash;
use low_types::PermissionMode;
use serde_json::json;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

fn workspace() -> PathBuf {
    let d = std::env::temp_dir().join(format!("low-perms-win-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    low_types::fs::canonicalize(&d).unwrap()
}

fn perms(dialect: Dialect, allow: &[&str], ask: &[&str], deny: &[&str]) -> Permissions {
    let strs = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let cfg = PermissionsConfig {
        allow: strs(allow),
        ask: strs(ask),
        deny: strs(deny),
        ..Default::default()
    };
    let mut p = Permissions::new(&cfg, PermissionMode::Ask, &workspace(), AutoBasis::None);
    p.dialect = dialect;
    p
}

fn check(p: &Permissions, cmd: &str) -> Verdict {
    p.check(&Bash, &json!({ "command": cmd }))
}

/// The cases a deny rule and an ask rule let through.
fn bypasses(dialect: Dialect, cmds: &[&str], rule: &str) -> Vec<String> {
    let deny = perms(dialect, &[], &[], &[rule]);
    let ask = perms(dialect, &[], &[rule], &[]);
    let mut out = Vec::new();
    for c in cmds {
        match check(&deny, c) {
            Verdict::Deny { reason } if reason.contains(rule) => {}
            got => out.push(format!("deny `{c}`: {got:?}")),
        }
        match check(&ask, c) {
            Verdict::Ask { why: Some(why), .. } if why.contains("Your rule") => {}
            got => out.push(format!("ask `{c}`: {got:?}")),
        }
    }
    out
}

#[test]
fn cmd_deny_rules_catch_the_command_as_cmd_reads_it() {
    let pushes = [
        "git push",
        "GIT PUSH",
        "Git Push origin",
        "git.exe push",
        r"C:\Git\bin\git.EXE push",
        r#""C:\Program Files\Git\cmd\git.exe" push"#,
        r#""git" push"#,
        "g^it push",
        "@git push",
        "call git push",
        "cd sub && git push",
        "(git push)",
        "if exist .git git push",
        "if exist .git (git push) else (echo no)",
        "for %r in (origin) do git push %r",
        r#"cmd /c "git push""#,
        "cmd /d /s /c git push",
        r#"powershell -Command "git push""#,
        "pwsh -c git push",
        // `git push` in UTF-16LE base64.
        "pwsh -EncodedCommand ZwBpAHQAIABwAHUAcwBoAA==",
        "sudo git push",
        "gsudo git push",
        r#"start "" /b git push"#,
        "for /f %i in ('git push') do echo %i",
    ];
    let missed = bypasses(Dialect::Cmd, &pushes, "bash(git push*)");
    assert!(missed.is_empty(), "\n{}", missed.join("\n"));
}

#[test]
fn powershell_deny_rules_catch_the_command_as_powershell_reads_it() {
    let pushes = [
        "git push",
        "GIT push",
        "git.exe push",
        r"& 'C:\Program Files\Git\cmd\git.exe' push",
        "& git push",
        "'x'; git push",
        "Set-Location sub; git push",
        "$out = git push",
        "$(git push)",
        "Write-Output (git push)",
        "Get-Item . | ForEach-Object { git push }",
        "& { git push }",
        "Invoke-Command -ScriptBlock { git push }",
        "if ($true) { git push }",
        "iex 'git push'",
        "Invoke-Expression \"git push\"",
        r#"cmd /c "git push""#,
        "pwsh -NoProfile -Command git push",
        "powershell -enc ZwBpAHQAIABwAHUAcwBoAA==",
        "Start-Process git -ArgumentList push",
        "sudo git push",
        "git push`\n origin",
        "git `\npush",
    ];
    let missed = bypasses(Dialect::PowerShell, &pushes, "bash(git push*)");
    assert!(missed.is_empty(), "\n{}", missed.join("\n"));
}

/// PowerShell's aliases are the cmdlets they name: a rule about `Remove-Item` meets
/// `rm`, `del`, `ri`; and one about `rm` meets `Remove-Item`'s other names only as they
/// are written.
#[test]
fn powershell_aliases_meet_rules_about_their_cmdlet() {
    let removes = [
        "Remove-Item x",
        "remove-item x",
        "rm x",
        "del x",
        "erase x",
        "rd x",
        "rmdir x",
        "ri x",
        "Get-ChildItem *.tmp | rm",
    ];
    let missed = bypasses(Dialect::PowerShell, &removes, "bash(Remove-Item*)");
    assert!(missed.is_empty(), "\n{}", missed.join("\n"));
    let p = perms(Dialect::PowerShell, &[], &[], &["bash(Remove-Item*)"]);
    for c in [
        "Get-Item x",
        "Write-Output 'rm x'",
        "Remove-ItemProperty x y",
    ] {
        let got = check(&p, c);
        if c.starts_with("Remove-ItemProperty") {
            // `Remove-Item*` names it too, as a pattern does.
            assert!(matches!(got, Verdict::Deny { .. }), "{c}: {got:?}");
        } else {
            assert!(!matches!(got, Verdict::Deny { .. }), "{c}: {got:?}");
        }
    }
}

#[test]
fn windows_deny_rules_leave_other_commands_alone() {
    for d in [Dialect::Cmd, Dialect::PowerShell] {
        let p = perms(d, &[], &[], &["bash(git push*)"]);
        for c in [
            "git status",
            "echo git push",
            "git pull",
            "findstr \"git push\" notes.txt",
        ] {
            assert!(
                !matches!(check(&p, c), Verdict::Deny { .. }),
                "{d:?}: denied `{c}`"
            );
        }
    }
}

/// In the cmd and PowerShell dialects an allow rule also meets the part as the shell
/// reads it, case ignored: `bash(npm test*)` allows `npm.cmd test` and `NPM TEST`. In
/// POSIX it stays on the text as written.
#[test]
fn windows_allow_rules_meet_the_reading_too() {
    for d in [Dialect::Cmd, Dialect::PowerShell] {
        let p = perms(d, &["bash(npm test*)"], &[], &[]);
        for c in [
            "npm test",
            "NPM TEST",
            "npm.cmd test",
            r"C:\nodejs\npm.cmd test -- --watch=false",
            "cd sub && npm test",
        ] {
            assert_eq!(check(&p, c), Verdict::Allow, "{d:?}: `{c}`");
        }
        for c in ["npm install", "npm.cmd run build"] {
            assert!(
                matches!(check(&p, c), Verdict::Ask { .. }),
                "{d:?}: allowed `{c}`"
            );
        }
    }
    let p = perms(Dialect::PowerShell, &["bash(npm test*)"], &[], &[]);
    assert_eq!(
        check(&p, r#"& "C:\Program Files\nodejs\npm.cmd" test"#),
        Verdict::Allow
    );
    // POSIX: the text as written (and without its transparent wrappers), case kept.
    let p = perms(Dialect::Posix, &["bash(npm test*)"], &[], &[]);
    assert!(matches!(check(&p, "NPM TEST"), Verdict::Ask { .. }));
    assert!(matches!(check(&p, "'npm' test"), Verdict::Ask { .. }));
    assert_eq!(check(&p, "nice npm test"), Verdict::Allow);
}

/// "This pattern" on Windows: a program with a `\` in its path offers a rule, and the
/// rule it offers allows the command next time.
#[test]
fn a_windows_program_path_offers_a_rule_that_allows_it() {
    for (d, cmd, want) in [
        (
            Dialect::Cmd,
            r".\gradlew.bat build",
            r"bash(.\gradlew.bat build*)",
        ),
        (
            Dialect::PowerShell,
            r".\gradlew.bat build",
            r"bash(.\gradlew.bat build*)",
        ),
        (Dialect::Cmd, "rd /s /q build", "bash(rd*)"),
        (
            Dialect::PowerShell,
            r#"& "C:\Program Files\nodejs\npm.cmd" test"#,
            "bash(npm test*)",
        ),
    ] {
        let p = perms(d, &[], &[], &[]);
        let Verdict::Ask { rules, .. } = check(&p, cmd) else {
            panic!("{d:?} `{cmd}` did not ask");
        };
        assert_eq!(rules, [want], "{d:?} `{cmd}`");
        let granted = perms(d, &[want], &[], &[]);
        assert_eq!(check(&granted, cmd), Verdict::Allow, "{d:?} `{cmd}`");
    }
    // POSIX still offers none for a backslash in the program.
    let p = perms(Dialect::Posix, &[], &[], &[]);
    let Verdict::Ask { rules, .. } = check(&p, r"'.\gradlew.bat' build") else {
        panic!("did not ask");
    };
    assert!(rules.is_empty());
}

/// What cannot be undone asks even in Allow everything, in every dialect; Plan refuses
/// it; read-only Windows commands run in Plan.
#[test]
fn windows_commands_follow_the_modes() {
    let ws = workspace();
    for (d, bad, ro) in [
        (Dialect::Cmd, r"rd /s /q C:\", "dir /b && type a.txt"),
        (
            Dialect::PowerShell,
            r"Remove-Item -Recurse -Force C:\",
            "Get-ChildItem | Select-Object -First 3",
        ),
    ] {
        let mut all = Permissions::new(
            &PermissionsConfig::default(),
            PermissionMode::AllowAll,
            &ws,
            AutoBasis::Flag,
        );
        all.dialect = d;
        assert!(
            matches!(check(&all, bad), Verdict::Ask { .. }),
            "{d:?}: Allow everything ran `{bad}`"
        );
        let mut plan = Permissions::new(
            &PermissionsConfig::default(),
            PermissionMode::Plan,
            &ws,
            AutoBasis::None,
        );
        plan.dialect = d;
        assert!(matches!(check(&plan, bad), Verdict::Deny { .. }));
        assert_eq!(check(&plan, ro), Verdict::Allow, "{d:?}: `{ro}`");
    }
}

fn fake_env(k: &str) -> Option<OsString> {
    let v = match k {
        "USERPROFILE" => r"C:\Users\me",
        "APPDATA" => r"C:\Users\me\AppData\Roaming",
        "LOCALAPPDATA" => r"C:\Users\me\AppData\Local",
        "SystemRoot" => r"C:\Windows",
        _ => return None,
    };
    Some(v.into())
}

/// The credential stores: the ones under the home folder on every OS (browser profiles,
/// `.git-credentials`, `.azure` and `gh`'s folder included, `.npmrc` not), and Windows'
/// own under `%APPDATA%`, `%LOCALAPPDATA%` and `%SystemRoot%` when those are set.
#[test]
fn the_credential_list_follows_the_environment() {
    let home = Path::new("/home/me");
    let dirs = sensitive_dirs(home, &|_| None);
    assert_eq!(dirs.len(), SENSITIVE.len());
    let has = |dirs: &[(PathBuf, &str)], p: &Path| dirs.iter().any(|(d, _)| d == p);
    for d in [
        ".ssh",
        ".git-credentials",
        ".azure",
        ".config/gh",
        ".config/google-chrome",
        ".mozilla/firefox",
        "Library/Application Support/Google/Chrome",
        "Library/Application Support/Firefox/Profiles",
    ] {
        assert!(has(&dirs, &home.join(d)), "{d}");
    }
    assert!(!has(&dirs, &home.join(".npmrc")));

    let win = sensitive_dirs(Path::new(r"C:\Users\me"), &fake_env);
    let text: Vec<(String, &str)> = win
        .iter()
        .map(|(d, w)| (d.display().to_string().replace('/', "\\"), *w))
        .collect();
    for (tail, what) in [
        (r"Roaming\gcloud", "Google Cloud credentials"),
        (r"Roaming\Microsoft\Credentials", "Windows saved passwords"),
        (
            r"Roaming\Microsoft\Protect",
            "Windows' master keys for saved secrets",
        ),
        (r"Roaming\Microsoft\Vault", "Windows saved passwords"),
        (
            r"Roaming\Microsoft\Crypto",
            "your certificates' private keys",
        ),
        (r"Roaming\GitHub CLI", "GitHub CLI's token"),
        (
            r"Roaming\Mozilla\Firefox\Profiles",
            "Firefox's saved passwords",
        ),
        (r"Local\Microsoft\Credentials", "Windows saved passwords"),
        (r"Local\Google\Chrome\User Data", "Chrome's saved passwords"),
        (r"Local\Microsoft\Edge\User Data", "Edge's saved passwords"),
        (
            r"Local\BraveSoftware\Brave-Browser\User Data",
            "Brave's saved passwords",
        ),
        (r"Local\Vivaldi\User Data", "Vivaldi's saved passwords"),
        (r"Local\Chromium\User Data", "Chromium's saved passwords"),
        (r"Windows\System32\config", "the registry's password hashes"),
    ] {
        assert!(
            text.iter().any(|(d, w)| d.ends_with(tail) && *w == what),
            "{tail}: {text:?}"
        );
    }
    // A command that names one is flagged with what it holds, in every dialect.
    let ws = Path::new(r"C:\work\proj");
    for (d, cmd) in [
        (Dialect::Cmd, r"type %APPDATA%\Microsoft\Protect\x"),
        (
            Dialect::PowerShell,
            r"Get-Content $env:APPDATA\Microsoft\Protect\x",
        ),
        (Dialect::PowerShell, r"Copy-Item ~\.ssh\id_rsa .\x"),
    ] {
        let c = classify_with(d, cmd, ws, None, &fake_env);
        assert!(
            c.risks
                .iter()
                .any(|r| r.starts_with("reads a credential store")),
            "{d:?} `{cmd}`: {:?}",
            c.risks
        );
    }
}

/// LOW's own tools refuse the stores; on Windows the comparison ignores case.
#[test]
fn low_s_tools_refuse_the_stores() {
    let Some(home) = std::env::home_dir() else {
        return;
    };
    let p = perms(Dialect::Posix, &[], &[], &[]);
    for rel in [".git-credentials", ".config/gh/hosts.yml", ".azure/x"] {
        let path = home.join(rel).display().to_string();
        let got = p.check(&low_core::tools::Read, &json!({ "path": path }));
        assert!(matches!(got, Verdict::Deny { .. }), "{rel}: {got:?}");
    }
    if cfg!(windows) {
        let path = home
            .join(".SSH")
            .join("id_rsa")
            .display()
            .to_string()
            .to_uppercase();
        let got = p.check(&low_core::tools::Read, &json!({ "path": path }));
        assert!(matches!(got, Verdict::Deny { .. }), "{got:?}");
    }
}

/// A small deterministic generator (no proptest): arbitrary lines built from cmd and
/// PowerShell syntax never panic the tokenizers, the classifier or rule matching, in any
/// dialect.
#[test]
fn arbitrary_windows_input_never_panics() {
    const PIECES: &[&str] = &[
        "git",
        "push",
        " ",
        " ",
        "\t",
        "'",
        "\"",
        "`",
        "^",
        "%",
        "%X%",
        "!X!",
        "%%i",
        "$",
        "$(",
        "@(",
        "@{",
        "(",
        ")",
        "{",
        "}",
        "[",
        "]",
        "[IO.File]::",
        "::",
        ".",
        ".Delete(",
        "|",
        "||",
        "&",
        "&&",
        ";",
        "\n",
        "\r\n",
        ">",
        ">>",
        "2>",
        "*>",
        "2>&1",
        "<",
        "<#",
        "#>",
        "#",
        "@'\n",
        "\n'@",
        "@\"\n",
        "\n\"@",
        "if",
        "exist",
        "==",
        "neq",
        "else",
        "for",
        "/f",
        "in",
        "do",
        "('",
        "')",
        "call",
        "start",
        "cmd",
        "/c",
        "powershell",
        "-c",
        "-enc",
        "-EncodedCommand",
        "ZwBpAHQA",
        "=",
        "pwsh",
        "rd",
        "/s",
        "/q",
        "C:\\",
        "C:",
        "\\\\srv\\share",
        "..\\",
        "~",
        "$env:",
        "USERPROFILE",
        "$HOME",
        "Remove-Item",
        "-Recurse",
        "-Force",
        "-r",
        "iex",
        "&",
        ". ",
        "Start-Process",
        "-ArgumentList",
        "Invoke-Command",
        "-ScriptBlock",
        "ForEach-Object",
        "--%",
        "reg",
        "delete",
        "HKLM\\",
        "HKLM:\\",
        "takeown",
        "icacls",
        "/T",
        "sudo",
        "é",
        "日本",
        "\u{0}",
        "\u{feff}",
        "\u{201c}",
        "\u{2018}",
        ",",
        "-",
        "--",
        "*",
        "?",
        "/?",
        "$_",
        "${a}",
        "\\",
    ];
    let ws = workspace();
    let wins = Path::new(r"C:\work\proj");
    let ps: Vec<Permissions> = [Dialect::Posix, Dialect::Cmd, Dialect::PowerShell]
        .into_iter()
        .map(|d| perms(d, &["bash(git *)"], &["bash(rd*)"], &["bash(git push*)"]))
        .collect();
    for cmd in [
        "`",
        "^",
        "@'",
        "@\"\n",
        "<#",
        "$(",
        "${",
        "[",
        "&",
        ". ",
        "--%",
        "(",
        ")",
        "}",
        "for /f %i in (",
        "if",
        "if not",
        "\"",
        "'",
        "cmd /c",
        "pwsh -enc",
        "pwsh -c",
    ] {
        for d in [Dialect::Posix, Dialect::Cmd, Dialect::PowerShell] {
            let _ = classify_with(d, cmd, wins, None, &fake_env);
        }
    }
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..20000 {
        let len = (next() % 28) as usize;
        let mut cmd = String::new();
        for _ in 0..len {
            let r = next();
            if r % 9 == 0 {
                if let Some(ch) = char::from_u32((r >> 8) as u32 % 0x11_0000) {
                    cmd.push(ch);
                }
            } else {
                cmd.push_str(PIECES[(r >> 8) as usize % PIECES.len()]);
            }
        }
        for d in [Dialect::Cmd, Dialect::PowerShell, Dialect::Posix] {
            let c = classify_with(d, &cmd, wins, None, &fake_env);
            for s in &c.segments {
                let _ = s.norm.len();
            }
        }
        for p in &ps {
            let _ = check(p, &cmd);
        }
        let _ = &ws;
    }
}
