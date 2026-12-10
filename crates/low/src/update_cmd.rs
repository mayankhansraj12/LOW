//! `low update`: install the latest release in place of this one (docs/install.md);
//! `low update --check` only says whether there is one. Nothing runs on its own: only
//! when the command is typed.
//!
//! An update asks the releases API for the latest release (`low_core::update::latest`),
//! gets it ready beside this installation (`low_core::update::stage`: the release's file
//! for it, checked against `SHA256SUMS`) and puts it in place at once
//! (`low_core::update::apply`), since `low update` is the only LOW running. A `low` from a
//! release archive gets `low-lite-<tag>-<target>.tar.gz` (`.zip` on Windows), or the full
//! archive when `low-app` is beside it; the Windows installer's folder the same; an
//! AppImage the new AppImage. For LOW's .deb it downloads and checks the package and
//! prints the `sudo apt install` command that installs it.
//!
//! A `low` that something else manages is left alone, with what to do instead: LOW.app's
//! (updated in the app), Homebrew's, a system package's, cargo's and a build from source.
//!
//! `LOW_API_BASE` and `LOW_RELEASES_BASE` point it at another releases API and download
//! address (tests and mirrors), as they do install.sh.

use anyhow::{Result, anyhow};
use low_core::config::Paths;
use low_core::update::{self, Progress, Release, Source, StageError};
use low_types::InstallUpdate;
use std::io::Write;
use std::process::ExitCode;

pub async fn run(check_only: bool) -> Result<ExitCode> {
    let source = Source::from_process();
    let exe =
        update::install::this_exe().ok_or_else(|| anyhow!("cannot tell where this `low` is"))?;
    update::tidy(&exe);
    let how = update::install::detect(
        &exe,
        |k| std::env::var(k).ok(),
        Some(update::Frontend::Terminal),
        update::target(),
    );
    let current = update::current();
    let client = update::fetch::check_client().map_err(|e| anyhow!(e))?;
    let api = Some(source.api.as_str()).filter(|a| !a.is_empty());
    let checked = update::latest(&client, api, current)
        .await
        .map_err(|e| anyhow!("could not check for updates: {e}"))?;
    let info = checked.info;
    let latest = info.latest.unwrap_or_else(|| current.to_string());
    if !update::newer(&latest, current) {
        println!("LOW {current} is the latest version.");
        return Ok(ExitCode::SUCCESS);
    }
    if check_only {
        println!("LOW {latest} is available (this is {current}).");
        if let Some(url) = &info.url {
            println!("  {url}");
        }
        match &how {
            Err(InstallUpdate::Other { why, .. }) => println!("{why}"),
            _ => println!("Run `low update` to install it."),
        }
        return Ok(ExitCode::SUCCESS);
    }
    let install = match how {
        Ok(i) => i,
        Err(InstallUpdate::Other { why, .. }) => {
            eprintln!("low: `low update` leaves {} alone. {why}", exe.display());
            return Ok(ExitCode::from(1));
        }
        Err(InstallUpdate::Own { .. }) => unreachable!("detect refuses only with Other"),
    };
    eprintln!("Updating LOW {current} to {latest}…");
    let release = Release {
        version: latest.clone(),
        tag: checked.tag,
        source,
    };
    let paths = Paths::resolve();
    let cancel = low_providers::CancellationToken::new();
    let mut shown: Option<String> = None;
    let mut progress = |p: Progress| {
        if let Progress::Download { file, .. } = p
            && shown.as_deref() != Some(file.as_str())
        {
            eprintln!("Downloading {file}…");
            let _ = std::io::stderr().flush();
            shown = Some(file);
        }
    };
    let runner = update::State::global().runner();
    let staged = match update::stage(
        &install,
        &release,
        &paths.cache,
        runner.clone(),
        &mut progress,
        &cancel,
    )
    .await
    {
        Ok(s) => s,
        Err(StageError::Cancelled) => return Err(anyhow!("cancelled: nothing was changed")),
        Err(StageError::Failed(e)) => return Err(anyhow!(e)),
    };
    if let Some(command) = &staged.command {
        println!("LOW {latest} is downloaded and checked. To install it, run:\n  {command}");
        return Ok(ExitCode::SUCCESS);
    }
    let done = update::apply(&staged, runner.as_ref()).map_err(|e| anyhow!(e))?;
    let done: Vec<String> = done.iter().map(|p| p.display().to_string()).collect();
    println!("LOW {latest} is installed: {}", done.join(", "));
    Ok(ExitCode::SUCCESS)
}

/// `low update` against a releases page on 127.0.0.1: the new `low` replaces the old one
/// in a temporary folder, a wrong checksum or a missing entry changes nothing.
#[cfg(all(test, unix))]
mod install_tests {
    use low_core::update::archive::testing::{gz, tar};
    use low_core::update::asset::{archive_name, hex};
    use low_core::update::{Install, Release, Source, stage};
    use low_types::InstallKind;
    use sha2::{Digest, Sha256};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A releases page serving `files` by path; anything else is a 404.
    async fn serve(files: HashMap<String, Vec<u8>>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let files = Arc::new(files);
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let files = files.clone();
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut buf = [0u8; 1024];
                    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                        match sock.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => head.extend_from_slice(&buf[..n]),
                        }
                    }
                    let head = String::from_utf8_lossy(&head);
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let (status, body) = match files.get(&path) {
                        Some(b) => ("200 OK", b.clone()),
                        None => ("404 Not Found", b"Not Found".to_vec()),
                    };
                    let reply = format!(
                        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(reply.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        base
    }

    const TARGET: &str = "x86_64-unknown-linux-gnu";

    fn release(program: &[u8], app: bool, sum: Option<String>) -> HashMap<String, Vec<u8>> {
        let name = archive_name("v9.9.9", TARGET, app);
        let stage = name.trim_end_matches(".tar.gz");
        let low_path = format!("{stage}/low");
        let app_path = format!("{stage}/low-app");
        let mut entries: Vec<(&str, &[u8])> = vec![(low_path.as_str(), program)];
        if app {
            entries.push((app_path.as_str(), b"new app"));
        }
        let archive = gz(&tar(&entries));
        let sum = sum.unwrap_or_else(|| hex(&Sha256::digest(&archive)));
        let mut files = HashMap::new();
        files.insert(
            "/r/download/v9.9.9/SHA256SUMS".to_string(),
            format!("{sum}  {name}\n").into_bytes(),
        );
        files.insert(format!("/r/download/v9.9.9/{name}"), archive);
        files
    }

    fn folder(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "low-update-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const NEW: &[u8] = b"#!/bin/sh\necho 'low 9.9.9'\n";

    /// Stage and apply, as `low update` does.
    async fn install(base: &str, tag: &str, exe: &Path) -> Result<Vec<String>, String> {
        let dir = exe.parent().unwrap().to_path_buf();
        let cache = dir.join(".cache-for-test");
        let install = Install {
            kind: InstallKind::Archive,
            exe: exe.to_path_buf(),
            place: dir,
            target: TARGET,
        };
        let release = Release {
            version: tag.trim_start_matches('v').into(),
            tag: tag.into(),
            source: Source {
                api: String::new(),
                releases: format!("{base}/r"),
            },
        };
        let runner = low_core::update::tools::system();
        let cancel = low_providers::CancellationToken::new();
        let r = stage(
            &install,
            &release,
            &cache,
            runner.clone(),
            &mut |_| {},
            &cancel,
        )
        .await;
        let _ = std::fs::remove_dir_all(&cache);
        let staged = r.map_err(|e| e.to_string())?;
        let done = low_core::update::apply(&staged, runner.as_ref())?;
        Ok(done.iter().map(|p| p.display().to_string()).collect())
    }

    #[tokio::test]
    async fn an_update_replaces_low_and_leaves_nothing_behind() {
        let base = serve(release(NEW, false, None)).await;
        let dir = folder("ok");
        let exe = dir.join("low");
        std::fs::write(&exe, "old").unwrap();
        let done = install(&base, "v9.9.9", &exe).await.unwrap();
        assert_eq!(done, [exe.display().to_string()]);
        assert_eq!(std::fs::read(&exe).unwrap(), NEW);
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["low"], "no temporary file is left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn with_low_app_beside_it_both_come_from_the_full_archive() {
        let base = serve(release(NEW, true, None)).await;
        let dir = folder("app");
        let exe = dir.join("low");
        std::fs::write(&exe, "old").unwrap();
        std::fs::write(dir.join("low-app"), "old app").unwrap();
        let done = install(&base, "v9.9.9", &exe).await.unwrap();
        assert_eq!(done.len(), 2);
        assert_eq!(std::fs::read(dir.join("low-app")).unwrap(), b"new app");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_wrong_checksum_a_missing_entry_or_a_broken_program_changes_nothing() {
        let dir = folder("bad");
        let exe = dir.join("low");
        std::fs::write(&exe, "old").unwrap();
        let unchanged = |e: String, says: &str| {
            assert!(e.contains(says), "{e}");
            assert_eq!(std::fs::read(&exe).unwrap(), b"old");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "{e}");
        };

        let base = serve(release(NEW, false, Some("0".repeat(64)))).await;
        let e = install(&base, "v9.9.9", &exe).await.unwrap_err();
        unchanged(e, "does not match SHA256SUMS");

        let mut files = release(NEW, false, None);
        files.insert(
            "/r/download/v9.9.9/SHA256SUMS".into(),
            b"0000  other.tar.gz\n".to_vec(),
        );
        let base = serve(files).await;
        let e = install(&base, "v9.9.9", &exe).await.unwrap_err();
        unchanged(e, "lists no low-lite-v9.9.9");

        let e = install(&base, "v1.0.0", &exe).await.unwrap_err();
        unchanged(e, "the release has no SHA256SUMS (404)");

        let base = serve(release(b"#!/bin/sh\nexit 3\n", false, None)).await;
        let e = install(&base, "v9.9.9", &exe).await.unwrap_err();
        unchanged(e, "does not run on this computer");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
