//! The `low` command as a user runs it: the built binary, a temporary `LOW_HOME`, no
//! keychain, no network and no API keys from the environment. Each test checks what the
//! command prints and that it leaves the user's real files alone.

use low_core::config::Paths;
use low_core::session::{Record, SessionLog};
use low_types::SessionId;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The provider keys `low` reads from the environment; a developer's own must not leak in.
const KEY_VARS: [&str; 3] = ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "OPENROUTER_API_KEY"];

/// A temporary `LOW_HOME` with an empty project folder in it, removed when dropped.
struct Home {
    root: PathBuf,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Home {
    fn new(tag: &str) -> Home {
        // Short: `low app` may look for a Unix socket in here, whose path has a length limit.
        let root = std::env::temp_dir().join(format!("low-cli-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("project")).unwrap();
        Home { root }
    }

    fn paths(&self) -> Paths {
        let root = self.root.clone();
        Paths::from_env(move |k| (k == "LOW_HOME").then(|| root.clone()), None)
    }

    /// The project folder, as the operating system names it (macOS's temporary folder is
    /// behind a link, and `low` keys sessions by the real path).
    fn project(&self) -> PathBuf {
        low_types::fs::canonicalize(self.root.join("project")).unwrap()
    }

    /// `low ARGS` in the project folder.
    fn low(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_low"));
        cmd.args(args)
            .current_dir(self.project())
            .env("LOW_HOME", &self.root)
            .env("LOW_KEYCHAIN", "off")
            .env("NO_COLOR", "1")
            // Nothing found on the search path: no `low-app`, no `llama-server`.
            .env("PATH", self.root.join("nothing"));
        for var in KEY_VARS {
            cmd.env_remove(var);
        }
        cmd
    }
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// Every file under `dir`, relative to it.
fn files_under(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p.strip_prefix(dir).unwrap().display().to_string());
            }
        }
    }
    out.sort();
    out
}

#[test]
fn version_names_the_program_and_the_workspace_version() {
    let h = Home::new("ver");
    for flag in ["--version", "-V"] {
        let out = h.low(&[flag]);
        assert!(out.status.success(), "{}", stderr(&out));
        assert_eq!(
            stdout(&out).trim(),
            format!("low {}", env!("CARGO_PKG_VERSION"))
        );
    }
    assert!(files_under(&h.root).is_empty(), "nothing written");
}

#[test]
fn an_unknown_profile_is_refused_with_the_ones_there_are() {
    let h = Home::new("profile");
    let dir = h.root.join("config").join("profiles");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("writer.toml"), "name = \"Writer\"\n").unwrap();
    // A server that is not there: the profile is checked before anything is sent.
    let o = h.low(&[
        "--base-url",
        "http://127.0.0.1:9",
        "--model",
        "x",
        "--profile",
        "nope",
        "-p",
        "hi",
    ]);
    assert!(!o.status.success());
    assert!(
        stderr(&o).contains("there is no profile `nope`; the profiles are low, writer"),
        "{}",
        stderr(&o)
    );
    // The built-ins of earlier versions are the one built-in, without a word.
    for id in ["code", "general", "research"] {
        let o = h.low(&[
            "--base-url",
            "http://127.0.0.1:9",
            "--model",
            "x",
            "--profile",
            id,
            "-p",
            "hi",
        ]);
        assert!(!stderr(&o).contains("profile"), "{id}: {}", stderr(&o));
    }
}

#[test]
fn local_catalog_lists_suggested_models_offline() {
    let h = Home::new("cat");
    let out = h.low(&["local", "catalog"]);
    let text = stdout(&out);
    assert!(out.status.success(), "{text}{}", stderr(&out));
    assert!(text.starts_with("Suggested models"), "{text}");
    assert!(
        text.contains("this machine:"),
        "the fit is for this machine: {text}"
    );
    // One line per model: an id, its smallest download and whether it fits here.
    let rows: Vec<&str> = text
        .lines()
        .filter(|l| l.contains(" GB ") && (l.contains("fits") || l.contains("too big")))
        .collect();
    assert!(rows.len() >= 3, "{text}");
    assert!(
        text.contains("low local pull <id>"),
        "says how to get one: {text}"
    );
    // Nothing is downloaded.
    assert!(!h.paths().models_dir().exists());
}

#[test]
fn sessions_lists_the_saved_sessions_of_this_folder_only() {
    let h = Home::new("ses");
    let out = h.low(&["sessions"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out).trim(), "no sessions in this folder yet");

    // A session saved for the project folder, as the engine writes it.
    let key = low_core::engine::project_key(&h.project());
    let id = "20261128-0930-abc123";
    let path = h
        .paths()
        .sessions_dir()
        .join(&key)
        .join(format!("{id}.jsonl"));
    let mut log = SessionLog::open(&path).unwrap();
    log.append(&Record::Session {
        shell: None,
        forked_from: None,
        profile: None,
        v: 1,
        id: SessionId(id.into()),
        cwd: h.project().display().to_string(),
        created: "2026-11-28T09:30:00Z".into(),
        model: "mock/scripted".into(),
        low: env!("CARGO_PKG_VERSION").into(),
    })
    .unwrap();
    // A command the user ran: something was said (a log with nothing said is not listed).
    log.append(&Record::Shell {
        command: "cargo test".into(),
    })
    .unwrap();
    log.append(&Record::Title {
        title: "Fix the flaky test".into(),
    })
    .unwrap();
    drop(log);

    let out = h.low(&["sessions"]);
    let text = stdout(&out);
    assert!(out.status.success(), "{text}{}", stderr(&out));
    let line = text
        .lines()
        .find(|l| l.starts_with(id))
        .unwrap_or_else(|| panic!("no line for the session: {text}"));
    assert!(line.contains("Fix the flaky test"), "{line}");
    assert!(line.contains("0 turns"), "{line}");

    // Another folder has none of them.
    let other = h.root.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let out = h
        .command(&["sessions"])
        .current_dir(&other)
        .output()
        .unwrap();
    assert_eq!(stdout(&out).trim(), "no sessions in this folder yet");
}

#[test]
fn app_dry_run_prints_the_plan_and_starts_nothing() {
    let h = Home::new("app");
    let out = h.low(&["app", "--dry-run"]);
    let text = stdout(&out);
    // `low-app` may sit next to this `low` in the build folder; nothing else is found,
    // since the search path is empty.
    let beside = Path::new(env!("CARGO_BIN_EXE_low"))
        .with_file_name(format!("low-app{}", std::env::consts::EXE_SUFFIX));
    if beside.is_file() {
        assert!(out.status.success(), "{text}{}", stderr(&out));
        assert!(
            text.starts_with(&format!("low app: would start {}", beside.display())),
            "{text}"
        );
    } else {
        assert_eq!(out.status.code(), Some(1), "{text}");
        assert!(
            // No folder given: a running app would come to the front (tests/app.rs).
            text.starts_with("low app: found no LOW app to come to the front"),
            "{text}"
        );
    }
    // A dry run writes nothing: no socket, no state.
    assert_eq!(files_under(&h.root), Vec::<String>::new());
    // `gui` is the same command.
    let gui = h.low(&["gui", "--dry-run"]);
    assert_eq!(stdout(&gui), text);
}

#[test]
fn auth_status_shows_every_provider_without_keys_or_secrets() {
    let h = Home::new("auth");
    let out = h.low(&["auth", "status"]);
    let text = stdout(&out);
    assert!(out.status.success(), "{text}{}", stderr(&out));
    for provider in ["anthropic", "openai", "openrouter"] {
        let line = text
            .lines()
            .find(|l| l.trim_start().starts_with(provider))
            .unwrap_or_else(|| panic!("no {provider} line: {text}"));
        assert!(line.contains("no key"), "{line}");
    }
    assert!(
        text.lines()
            .any(|l| l.trim_start().starts_with("chatgpt") && l.contains("not signed in")),
        "{text}"
    );
    // Saved keys would go into this LOW_HOME, not the user's config.
    let credentials = h.paths().config.join("credentials.toml");
    assert!(text.contains(&credentials.display().to_string()), "{text}");
    assert!(!credentials.exists(), "status writes nothing");

    // A key in the environment is reported by its variable, never printed.
    let secret = "sk-ant-test-0123456789abcdef";
    let out = h
        .command(&["auth", "status"])
        .env("ANTHROPIC_API_KEY", secret)
        .output()
        .unwrap();
    let text = stdout(&out);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("key from $ANTHROPIC_API_KEY"), "{text}");
    assert!(!text.contains(secret) && !stderr(&out).contains(secret));
}

/// A one-page PDF with a line of text, written here with correct offsets.
fn one_page_pdf() -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_string(),
        {
            // Over 200 characters: a page with a text layer.
            let lines: String = (0..8)
                .map(|i| {
                    format!(
                        "BT /F1 12 Tf 72 {} Td (Finding {i}: the parser recovers from a missing \
                         semicolon.) Tj ET\n",
                        700 - 20 * i
                    )
                })
                .collect();
            let stream = lines.trim_end();
            format!(
                "<< /Length {} >>\nstream\n{stream}\nendstream",
                stream.len()
            )
        },
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .bytes(),
    );
    out
}

impl Home {
    /// `low -p PROMPT ARGS` against the scripted model, which answers `answer`.
    fn print_with_mock(&self, prompt: &str, args: &[&str], answer: &str) -> Output {
        let script = self.root.join("script.txt");
        std::fs::write(&script, answer).unwrap();
        let mut all = vec!["-p", prompt];
        all.extend_from_slice(args);
        self.command(&all)
            .env("LOW_MOCK_SCRIPT", &script)
            .env("LOW_MOCK_PACE_MS", "0")
            .output()
            .unwrap()
    }
}

#[test]
fn an_attached_file_that_cannot_go_stops_the_run_with_exit_code_2() {
    let h = Home::new("attno");
    std::fs::create_dir_all(h.project().join("folder")).unwrap();

    let out = h.print_with_mock("Summarise", &["--attach", "missing.pdf"], "never");
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert_eq!(stderr(&out).trim(), "missing.pdf was not found.");
    assert!(stdout(&out).is_empty(), "no answer: nothing was sent");

    let out = h.print_with_mock("Summarise", &["--attach", "folder"], "never");
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert_eq!(
        stderr(&out).trim(),
        "LOW attaches files. Mention a folder with @ instead."
    );

    // Without -p there is nothing to attach to.
    let out = h.low(&["--attach", "missing.pdf"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        stderr(&out).contains("--attach goes with -p"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn print_sends_one_attached_pdf_to_the_mock() {
    let h = Home::new("attpdf");
    std::fs::write(h.project().join("one-page.pdf"), one_page_pdf()).unwrap();
    let out = h.print_with_mock(
        "Summarise the findings",
        &["--attach", "one-page.pdf", "--output-format", "json"],
        "The parser recovers.",
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let files = v["files"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{v}");
    assert_eq!(files[0]["name"], "one-page.pdf");
    assert_eq!(files[0]["kind"], "pdf");
    assert!(files[0]["sent"].is_string() && files[0]["tokens"].as_u64() > Some(0));
    assert_eq!(v["result"], "The parser recovers.");
}

/// A small RGB PNG, written without a compressor (a stored deflate block).
fn small_png(w: u32, h: u32) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut c = !0u32;
        for b in data {
            c ^= u32::from(*b);
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend(crc32(&body).to_be_bytes());
    }
    let mut raw = Vec::new();
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            raw.extend([(x * 8) as u8, (y * 8) as u8, 128]);
        }
    }
    let (mut a, mut b) = (1u32, 0u32);
    for v in &raw {
        a = (a + u32::from(*v)) % 65521;
        b = (b + a) % 65521;
    }
    let len = raw.len() as u16;
    let mut z = vec![0x78, 0x01, 0x01];
    z.extend(len.to_le_bytes());
    z.extend((!len).to_le_bytes());
    z.extend_from_slice(&raw);
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[test]
fn print_sends_a_pdf_and_a_picture_to_a_model_that_reads_them() {
    let h = Home::new("attboth");
    std::fs::write(h.project().join("file.pdf"), one_page_pdf()).unwrap();
    std::fs::write(h.project().join("img.png"), small_png(32, 24)).unwrap();
    let script = h.root.join("script.txt");
    std::fs::write(&script, "A report and a gradient.").unwrap();
    let out = h
        .command(&[
            "-p",
            "describe",
            "--attach",
            "file.pdf",
            "--attach",
            "img.png",
            "--output-format",
            "json",
        ])
        .env("LOW_MOCK_SCRIPT", &script)
        .env("LOW_MOCK_PACE_MS", "0")
        .env("LOW_MOCK_VISION", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let files = v["files"].as_array().unwrap();
    let names: Vec<&str> = files.iter().filter_map(|f| f["name"].as_str()).collect();
    assert_eq!(names, ["file.pdf", "img.png"], "{v}");
    assert_eq!(files[1]["kind"], "image");
    assert!(files.iter().all(|f| f["tokens"].as_u64() > Some(0)), "{v}");
    assert_eq!(v["result"], "A report and a gradient.");
}

#[test]
fn export_copies_the_attached_files_by_turn_and_number() {
    use low_types::{
        BlobId, ContentBlock, FileBlock, FileKind, ItemId, Message, Origin, Role, TokenCount,
        TranscriptItem,
    };
    let h = Home::new("expf");
    let key = low_core::engine::project_key(&h.project());
    let id = "20261130-1015-k3f9aq";
    let paths = h.paths();
    let mut log =
        SessionLog::open(&paths.sessions_dir().join(&key).join(format!("{id}.jsonl"))).unwrap();
    log.append(&Record::Session {
        shell: None,
        forked_from: None,
        profile: None,
        v: 1,
        id: SessionId(id.into()),
        cwd: h.project().display().to_string(),
        created: "2026-11-30T10:15:00Z".into(),
        model: "mock/scripted".into(),
        low: env!("CARGO_PKG_VERSION").into(),
    })
    .unwrap();
    let pdf = one_page_pdf();
    let blob = BlobId("9f2c".repeat(16));
    log.append(&Record::Item {
        item: TranscriptItem {
            id: ItemId(1),
            epoch: 0,
            turn: 1,
            origin: Origin::User,
            message: Message::new(
                Role::User,
                vec![
                    ContentBlock::File(FileBlock {
                        blob: blob.clone(),
                        name: "report.pdf".into(),
                        media_type: "application/pdf".into(),
                        kind: FileKind::Pdf,
                        bytes: pdf.len() as u64,
                        facts: Default::default(),
                        n: 1,
                        form: Default::default(),
                        part: None,
                        edge: None,
                    }),
                    ContentBlock::Text {
                        text: "Summarise the findings.".into(),
                    },
                ],
            ),
            tokens: TokenCount::default(),
            shown: Default::default(),
        },
    })
    .unwrap();
    drop(log);
    // The store's copy, where the store keeps it (plan-attachments 4.3).
    let stored = paths
        .files_dir()
        .join("blobs")
        .join("9f")
        .join(blob.as_str());
    std::fs::create_dir_all(stored.parent().unwrap()).unwrap();
    std::fs::write(&stored, &pdf).unwrap();

    let dir = h.root.join("exported");
    let out = h.low(&["sessions", "export", id, "--files", dir.to_str().unwrap()]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).contains("Summarise the findings."),
        "{}",
        stdout(&out)
    );
    assert_eq!(std::fs::read(dir.join("1-1-report.pdf")).unwrap(), pdf);
    assert!(
        stderr(&out).contains("copied 1 attached file"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn print_in_the_home_folder_goes_on_and_says_so_once() {
    let h = Home::new("broadp");
    // The project folder stands in for the home folder: `HOME` points at it, and
    // `USERPROFILE`, where Windows looks for the home folder.
    let script = h.root.join("script.txt");
    std::fs::write(&script, "Hello.").unwrap();
    let run = |home: &Path| {
        h.command(&["-p", "what is this"])
            .env("HOME", home)
            .env("USERPROFILE", home)
            .env("LOW_MOCK_SCRIPT", &script)
            .env("LOW_MOCK_PACE_MS", "0")
            .output()
            .unwrap()
    };
    let out = run(&h.project());
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out).trim(), "Hello.", "the run goes on");
    let said: Vec<String> = stderr(&out)
        .lines()
        .filter(|l| l.contains("home folder"))
        .map(str::to_string)
        .collect();
    assert_eq!(said.len(), 1, "{}", stderr(&out));
    assert!(
        said[0].starts_with("low: working in your home folder (")
            && said[0].ends_with("); LOW can read everything in it"),
        "{}",
        said[0]
    );
    // Somewhere else is home: nothing said.
    let out = run(&h.root.join("elsewhere"));
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!stderr(&out).contains("home folder"), "{}", stderr(&out));
}
