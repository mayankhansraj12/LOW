//! Updating LOW from Settings (docs/updates.md): the update's phases as the reducer moves
//! through them, the words every frontend says ([`updates_view`]), the restart rule, and
//! the terminal's "Check for updates" on About and General.

mod updates {
    use low_types::{
        AppEvent, InstallKind, InstallUpdate, JobEvent, JobId, Level, SessionId, SessionStatus,
        UpdateDone, UpdateInfo, UpdateResult,
    };
    use low_view::app::settings::{
        Section, SettingsAction, SettingsEffect, SettingsJob, SettingsOutcome, UpdateButton,
        UpdatePhase, UpdatesView, update_mb, updates_line, updates_view,
    };
    use low_view::app::terminal::{
        Ask, Input, Item, Kind, Page, Step, TerminalState, detail, input, items,
    };
    use low_view::app::{AppAction, AppModel, Effect, Outcome, UiAction};
    use low_view::words;

    const PAGE: &str = "https://example.invalid/releases/v0.3.0";

    fn model() -> AppModel {
        let mut m = AppModel::new(true);
        m.settings.loaded = true;
        m.settings.facts.releases = true;
        m.settings.facts.version = "0.2.0".into();
        m
    }

    fn act(m: &mut AppModel, a: SettingsAction) -> Vec<Effect> {
        m.apply(AppAction::Ui(UiAction::Settings(a)))
    }

    fn out(m: &mut AppModel, o: SettingsOutcome) -> Vec<Effect> {
        m.apply(AppAction::Done(Outcome::Settings(o)))
    }

    fn job(m: &mut AppModel, id: u64, event: JobEvent) -> Vec<Effect> {
        m.apply(AppAction::Host(AppEvent::Job {
            id: JobId(id),
            event,
        }))
    }

    fn progress(done: u64, total: u64, note: &str) -> JobEvent {
        JobEvent::Progress {
            done,
            total,
            note: note.into(),
            rate: None,
        }
    }

    fn finished(ok: bool, message: &str, done: Option<UpdateDone>) -> JobEvent {
        JobEvent::Finished {
            ok,
            message: message.into(),
            data: done.map(|d| serde_json::to_value(d).unwrap()),
        }
    }

    fn ready(version: &str, command: Option<&str>) -> Option<UpdateDone> {
        Some(UpdateDone {
            version: version.into(),
            command: command.map(str::to_string),
        })
    }

    fn info(latest: &str, install: Option<InstallUpdate>) -> UpdateInfo {
        UpdateInfo {
            current: "0.2.0".into(),
            latest: Some(latest.into()),
            url: Some(PAGE.into()),
            install,
        }
    }

    fn own(asks_password: bool) -> Option<InstallUpdate> {
        Some(InstallUpdate::Own {
            kind: InstallKind::Archive,
            asks_password,
        })
    }

    /// A check that found 0.3.0, which LOW updates itself.
    fn available() -> AppModel {
        let mut m = model();
        act(&mut m, SettingsAction::CheckUpdates);
        out(
            &mut m,
            SettingsOutcome::Updates(Ok(info("0.3.0", own(false)))),
        );
        m
    }

    /// [`available`], then "Update" and the job's start as job 7.
    fn running() -> AppModel {
        let mut m = available();
        assert_eq!(
            act(&mut m, SettingsAction::StartUpdate),
            [Effect::Settings(SettingsEffect::StartUpdate)]
        );
        out(
            &mut m,
            SettingsOutcome::JobStarted {
                id: JobId(7),
                job: SettingsJob::Update,
            },
        );
        m
    }

    fn view(m: &AppModel) -> UpdatesView {
        updates_view(&m.settings).expect("the area says something")
    }

    #[test]
    fn a_check_says_checking_then_latest_or_available() {
        let mut m = model();
        assert_eq!(updates_view(&m.settings), None, "nothing before a check");
        act(&mut m, SettingsAction::CheckUpdates);
        let v = view(&m);
        assert_eq!(v.line, "Checking…");
        assert_eq!((v.primary, v.whats_new), (None, None));

        out(&mut m, SettingsOutcome::Updates(Ok(info("0.2.0", None))));
        let v = view(&m);
        assert_eq!(v.line, "LOW 0.2.0 is the latest version.");
        assert_eq!((v.primary, v.whats_new, v.detail), (None, None, None));

        act(&mut m, SettingsAction::CheckUpdates);
        out(&mut m, SettingsOutcome::Updates(Err("offline".into())));
        assert_eq!(view(&m).line, "Could not check: offline");
    }

    #[test]
    fn an_update_lows_own_offers_update_and_whats_new() {
        let m = available();
        assert_eq!(
            view(&m),
            UpdatesView {
                line: "LOW 0.3.0 is available.".into(),
                detail: Some("LOW restarts when the update is ready.".into()),
                progress: None,
                command: None,
                primary: Some(UpdateButton::Update),
                cancel: false,
                whats_new: Some(PAGE.into()),
            }
        );
        // The apps' first form says the same line and page.
        assert_eq!(
            updates_line(&m.settings),
            Some(("LOW 0.3.0 is available.".into(), Some(PAGE.into())))
        );

        // A .deb: the system asks for a password.
        let mut m = model();
        out(
            &mut m,
            SettingsOutcome::Updates(Ok(info("0.3.0", own(true)))),
        );
        assert_eq!(
            view(&m).detail.as_deref(),
            Some(
                "LOW restarts when the update is ready. Your system asks for your password to \
                 install it."
            )
        );
    }

    #[test]
    fn an_update_something_else_makes_shows_its_command_and_no_update() {
        let mut m = model();
        let other = InstallUpdate::Other {
            kind: InstallKind::Homebrew,
            why: "Homebrew updates LOW.".into(),
            command: Some("brew upgrade low".into()),
        };
        out(
            &mut m,
            SettingsOutcome::Updates(Ok(info("0.3.0", Some(other)))),
        );
        let v = view(&m);
        assert_eq!(v.line, "LOW 0.3.0 is available.");
        assert_eq!(v.detail.as_deref(), Some("Homebrew updates LOW."));
        assert_eq!(v.command.as_deref(), Some("brew upgrade low"));
        assert_eq!(v.primary, None);
        assert!(act(&mut m, SettingsAction::StartUpdate).is_empty());
        assert_eq!(m.settings.update, UpdatePhase::Idle);
        assert_eq!(
            act(&mut m, SettingsAction::CopyUpdateCommand),
            [Effect::Copy("brew upgrade low".into())]
        );

        // An older host says nothing of how: the release page only.
        out(&mut m, SettingsOutcome::Updates(Ok(info("0.3.0", None))));
        let v = view(&m);
        assert_eq!((v.primary, v.command), (None, None));
        assert_eq!(v.whats_new.as_deref(), Some(PAGE));
        assert!(act(&mut m, SettingsAction::StartUpdate).is_empty());
        assert!(act(&mut m, SettingsAction::CopyUpdateCommand).is_empty());
    }

    #[test]
    fn an_update_downloads_checks_gets_ready_and_restarts_when_idle() {
        let mut m = available();
        act(&mut m, SettingsAction::StartUpdate);
        assert_eq!(m.settings.update, UpdatePhase::Starting);
        let v = view(&m);
        assert_eq!(v.line, "Downloading LOW 0.3.0…");
        assert_eq!((v.progress, v.cancel), (Some(None), true));
        assert!(
            act(&mut m, SettingsAction::StartUpdate).is_empty(),
            "one at a time"
        );
        assert!(
            act(&mut m, SettingsAction::CheckUpdates).is_empty(),
            "no check while it runs"
        );

        out(
            &mut m,
            SettingsOutcome::JobStarted {
                id: JobId(7),
                job: SettingsJob::Update,
            },
        );
        assert!(matches!(
            m.settings.update,
            UpdatePhase::Running { job: JobId(7), .. }
        ));

        job(&mut m, 7, progress(12_400_000, 41_000_000, "download"));
        let v = view(&m);
        assert_eq!(v.line, "Downloading LOW 0.3.0… 12.4 MB of 41.0 MB");
        assert_eq!(v.detail.as_deref(), Some(words::UPDATE_RESTARTS));
        let Some(Some(f)) = v.progress else {
            panic!("a bar that knows how far: {:?}", v.progress)
        };
        assert!((f - 12.4 / 41.0).abs() < 1e-4, "{f}");
        assert!(v.cancel);
        assert_eq!(v.whats_new.as_deref(), Some(PAGE), "What's new stays");

        job(&mut m, 7, progress(41_000_000, 41_000_000, "verify"));
        assert_eq!(view(&m).line, "Checking the download…");
        assert_eq!(view(&m).progress, Some(None));
        job(&mut m, 7, progress(41_000_000, 41_000_000, "stage"));
        assert_eq!(view(&m).line, "Getting LOW 0.3.0 ready…");

        // Nothing works: the update restarts LOW at once, and stays ready meanwhile.
        let fx = job(&mut m, 7, finished(true, "", ready("0.3.0", None)));
        assert_eq!(fx, [Effect::Settings(SettingsEffect::Restart)]);
        assert_eq!(
            m.settings.update,
            UpdatePhase::Ready {
                version: "0.3.0".into(),
                command: None
            }
        );
        let v = view(&m);
        assert_eq!(v.line, "LOW 0.3.0 is ready. Restart LOW to finish.");
        assert_eq!(
            v.detail.as_deref(),
            Some("It is also installed when you quit.")
        );
        assert_eq!(v.primary, Some(UpdateButton::Restart));
        assert_eq!((v.progress, v.cancel), (None, false));

        // "Restart now" (after a frontend declined).
        assert_eq!(
            act(&mut m, SettingsAction::RestartToUpdate),
            [Effect::Settings(SettingsEffect::Restart)]
        );
        assert_eq!(m.settings.update, UpdatePhase::Restarting);
        assert_eq!(view(&m).line, "Restarting LOW…");
        assert!(act(&mut m, SettingsAction::RestartToUpdate).is_empty());
    }

    #[test]
    fn a_ready_update_waits_while_something_works() {
        for status in [
            SessionStatus::Starting,
            SessionStatus::Running,
            SessionStatus::NeedsApproval,
            SessionStatus::Asked,
            SessionStatus::Queued,
        ] {
            let mut m = running();
            m.statuses.insert(SessionId("s1".into()), status);
            let fx = job(&mut m, 7, finished(true, "", ready("0.3.0", None)));
            assert!(fx.is_empty(), "{status:?}: {fx:?}");
            assert_eq!(view(&m).primary, Some(UpdateButton::Restart));
        }
        // Sessions that do not work do not hold it.
        for status in [
            SessionStatus::Idle,
            SessionStatus::Failed,
            SessionStatus::Finished,
        ] {
            let mut m = running();
            m.statuses.insert(SessionId("s1".into()), status);
            let fx = job(&mut m, 7, finished(true, "", ready("0.3.0", None)));
            assert_eq!(
                fx,
                [Effect::Settings(SettingsEffect::Restart)],
                "{status:?}"
            );
        }
    }

    #[test]
    fn a_ready_update_with_a_command_shows_it_and_never_restarts() {
        let mut m = running();
        let cmd = "sudo apt install ./low_0.3.0_amd64.deb";
        let fx = job(&mut m, 7, finished(true, "", ready("0.3.0", Some(cmd))));
        assert!(fx.is_empty(), "{fx:?}");
        let v = view(&m);
        assert_eq!(v.line, "LOW 0.3.0 is downloaded. To install it, run:");
        assert_eq!(v.command.as_deref(), Some(cmd));
        assert_eq!(v.primary, None);
        assert!(act(&mut m, SettingsAction::RestartToUpdate).is_empty());
        assert_eq!(
            act(&mut m, SettingsAction::CopyUpdateCommand),
            [Effect::Copy(cmd.into())]
        );
    }

    #[test]
    fn a_failed_update_says_why_and_tries_again() {
        let mut m = running();
        job(
            &mut m,
            7,
            finished(false, "the checksum does not match", None),
        );
        let v = view(&m);
        assert_eq!(v.line, "Could not update: the checksum does not match");
        assert_eq!(v.primary, Some(UpdateButton::TryAgain));
        assert_eq!(UpdateButton::TryAgain.action(), SettingsAction::StartUpdate);
        assert_eq!(
            act(&mut m, SettingsAction::StartUpdate),
            [Effect::Settings(SettingsEffect::StartUpdate)]
        );

        // A job that never started.
        out(
            &mut m,
            SettingsOutcome::JobFailed {
                job: SettingsJob::Update,
                error: "one update runs already".into(),
            },
        );
        assert_eq!(
            m.settings.update,
            UpdatePhase::Failed("one update runs already".into())
        );

        // "Restart now" that the host refused.
        let mut m = running();
        job(&mut m, 7, finished(true, "", ready("0.3.0", None)));
        act(&mut m, SettingsAction::RestartToUpdate);
        out(
            &mut m,
            SettingsOutcome::JobFailed {
                job: SettingsJob::Update,
                error: "no update is ready".into(),
            },
        );
        assert_eq!(view(&m).line, "Could not update: no update is ready");
    }

    #[test]
    fn cancel_stops_the_job_and_its_end_shows_nothing() {
        let mut m = running();
        job(&mut m, 7, progress(1_000_000, 41_000_000, "download"));
        assert_eq!(
            act(&mut m, SettingsAction::CancelUpdate),
            [Effect::CancelJob(JobId(7))]
        );
        assert_eq!(m.settings.update, UpdatePhase::Idle);
        assert_eq!(view(&m).primary, Some(UpdateButton::Update));
        job(&mut m, 7, progress(2_000_000, 41_000_000, "download"));
        assert!(job(&mut m, 7, finished(false, "cancelled", None)).is_empty());
        assert_eq!(m.settings.update, UpdatePhase::Idle);

        // Before the job said it started: it is cancelled as it does.
        let mut m = available();
        act(&mut m, SettingsAction::StartUpdate);
        assert!(act(&mut m, SettingsAction::CancelUpdate).is_empty());
        assert_eq!(m.settings.update, UpdatePhase::Idle);
        let fx = out(
            &mut m,
            SettingsOutcome::JobStarted {
                id: JobId(8),
                job: SettingsJob::Update,
            },
        );
        assert_eq!(fx, [Effect::CancelJob(JobId(8))]);
        assert_eq!(m.settings.update, UpdatePhase::Idle);
        job(&mut m, 8, finished(true, "", ready("0.3.0", None)));
        assert_eq!(m.settings.update, UpdatePhase::Idle);

        // Nothing to cancel.
        assert!(act(&mut m, SettingsAction::CancelUpdate).is_empty());
    }

    #[test]
    fn the_hosts_notes_name_the_steps() {
        use low_view::app::settings::UpdateStep;
        for (note, step) in [
            (
                "Downloading low-0.3.0-aarch64-apple-darwin.tar.gz",
                UpdateStep::Download,
            ),
            ("download", UpdateStep::Download),
            ("", UpdateStep::Download),
            ("Checking the download", UpdateStep::Verify),
            ("verify", UpdateStep::Verify),
            ("Getting LOW 0.3.0 ready", UpdateStep::Stage),
            ("stage", UpdateStep::Stage),
        ] {
            assert_eq!(UpdateStep::of(note), step, "{note}");
        }
    }

    #[test]
    fn the_size_is_said_once_known() {
        let mut m = running();
        job(&mut m, 7, progress(500_000, 0, "download"));
        let v = view(&m);
        assert_eq!(v.line, "Downloading LOW 0.3.0…");
        assert_eq!(v.progress, Some(None));
        assert_eq!(update_mb(0), "0.0 MB");
        assert_eq!(update_mb(41_000_000), "41.0 MB");
        assert_eq!(update_mb(12_449_999), "12.4 MB");
        assert_eq!(update_mb(12_450_000), "12.5 MB");
    }

    #[test]
    fn the_update_before_this_start_is_a_toast() {
        let mut m = model();
        act(
            &mut m,
            SettingsAction::Updated(UpdateResult {
                from: "0.2.0".into(),
                to: "0.3.0".into(),
                error: None,
            }),
        );
        let t = m.toasts.back().unwrap();
        assert_eq!(
            (t.level, t.text.as_str()),
            (Level::Info, "Updated to LOW 0.3.0.")
        );
        act(
            &mut m,
            SettingsAction::Updated(UpdateResult {
                from: "0.2.0".into(),
                to: "0.2.0".into(),
                error: Some("the folder is not writable".into()),
            }),
        );
        let t = m.toasts.back().unwrap();
        assert_eq!(t.level, Level::Error);
        assert_eq!(
            t.text,
            "LOW could not finish updating: the folder is not writable"
        );
        act(
            &mut m,
            SettingsAction::Updated(UpdateResult {
                from: "0.2.0".into(),
                to: "0.3.0".into(),
                error: Some("it did not start".into()),
            }),
        );
        assert_eq!(
            m.toasts.back().unwrap().text,
            "LOW could not finish updating to 0.3.0: it did not start"
        );
    }

    // -----------------------------------------------------------------------------------
    // The terminal: About's and General's "Check for updates"

    const SLOTS: [(Section, &str, &str); 2] = [
        (Section::About, "about.updates", "Check for updates"),
        (Section::General, "app.check_updates", words::CHECK_NOW),
    ];

    fn row(m: &AppModel, section: Section, id: &str) -> Vec<Item> {
        let t = TerminalState::default();
        items(m, &t, Page::Section(section))
            .into_iter()
            .filter(|i| i.id == id || i.id.starts_with(&format!("{id}#")))
            .collect()
    }

    fn keys(item: &Item) -> String {
        item.acts.iter().map(|a| a.key).collect()
    }

    /// A key on an item of `section`'s page.
    fn press(m: &AppModel, section: Section, item: &Item, i: Input) -> Step {
        let mut t = TerminalState {
            page: Page::Section(section),
            ..TerminalState::default()
        };
        input(m, &mut t, item, i)
    }

    fn settings(a: SettingsAction) -> Step {
        Step::Do(vec![UiAction::Settings(a)])
    }

    #[test]
    fn the_terminal_row_follows_each_phase() {
        for (section, id, idle) in SLOTS {
            // Before a check.
            let mut m = model();
            let r = row(&m, section, id);
            assert_eq!(r.len(), 1);
            assert_eq!((r[0].kind, r[0].value.as_str()), (Kind::Button, idle));
            assert!(r[0].lines.is_empty());
            assert_eq!(
                press(&m, section, &r[0], Input::Enter),
                settings(SettingsAction::CheckUpdates)
            );

            // Available: Enter updates, `o` opens What's new.
            m = available();
            let r = row(&m, section, id);
            assert_eq!(r[0].value, "Update");
            assert_eq!(
                r[0].lines,
                [
                    "LOW 0.3.0 is available.",
                    "LOW restarts when the update is ready."
                ]
            );
            assert_eq!(keys(&r[0]), "o");
            assert_eq!(
                press(&m, section, &r[0], Input::Enter),
                settings(SettingsAction::StartUpdate)
            );
            assert_eq!(
                press(&m, section, &r[0], Input::Act('o')),
                Step::Ask(Ask::Open(PAGE.into()))
            );
            let t = TerminalState {
                page: Page::Section(section),
                ..TerminalState::default()
            };
            let d = detail(&m, &t, &r[0]);
            assert_eq!(
                d.notes,
                [
                    "LOW 0.3.0 is available.",
                    "LOW restarts when the update is ready."
                ]
            );

            // Downloading: a bar under the row; `x` cancels, Enter does nothing.
            m = running();
            job(&mut m, 7, progress(12_400_000, 41_000_000, "download"));
            let r = row(&m, section, id);
            assert_eq!(r.len(), 2, "{r:?}");
            assert_eq!(r[0].value, idle);
            assert_eq!(r[0].lines, ["LOW restarts when the update is ready."]);
            assert_eq!(keys(&r[0]), "xo");
            let bar = &r[1];
            assert_eq!(bar.id, format!("{id}#progress"));
            assert!(matches!(bar.kind, Kind::Progress(Some(_))));
            assert_eq!(bar.label, "Downloading LOW 0.3.0…");
            assert_eq!(bar.lines, ["12.4 MB of 41.0 MB"]);
            assert_eq!(keys(bar), "x");
            assert_eq!(press(&m, section, &r[0], Input::Enter), Step::Nothing);
            assert_eq!(press(&m, section, bar, Input::Enter), Step::Nothing);
            for item in &r {
                assert_eq!(
                    press(&m, section, item, Input::Act('x')),
                    settings(SettingsAction::CancelUpdate)
                );
            }
            job(&mut m, 7, progress(41_000_000, 41_000_000, "verify"));
            let r = row(&m, section, id);
            assert_eq!(r[1].kind, Kind::Progress(None));
            assert_eq!(r[1].label, "Checking the download…");
            assert!(r[1].lines.is_empty());
            // The inspector says it all in one line.
            let t = TerminalState {
                page: Page::Section(section),
                ..TerminalState::default()
            };
            assert_eq!(
                detail(&m, &t, &r[1]).notes,
                [
                    "Checking the download…",
                    "LOW restarts when the update is ready."
                ]
            );

            // Ready: Enter restarts.
            job(&mut m, 7, finished(true, "", ready("0.3.0", None)));
            let r = row(&m, section, id);
            assert_eq!(r.len(), 1);
            assert_eq!(r[0].value, "Restart now");
            assert_eq!(
                r[0].lines,
                [
                    "LOW 0.3.0 is ready. Restart LOW to finish.",
                    "It is also installed when you quit."
                ]
            );
            assert_eq!(
                press(&m, section, &r[0], Input::Enter),
                settings(SettingsAction::RestartToUpdate)
            );

            // Ready with a command: `c` copies it, Enter does nothing.
            m = running();
            let cmd = "sudo apt install ./low_0.3.0_amd64.deb";
            job(&mut m, 7, finished(true, "", ready("0.3.0", Some(cmd))));
            let r = row(&m, section, id);
            assert_eq!(r[0].value, idle);
            assert_eq!(
                r[0].lines,
                ["LOW 0.3.0 is downloaded. To install it, run:", cmd]
            );
            assert_eq!(keys(&r[0]), "co");
            assert_eq!(press(&m, section, &r[0], Input::Enter), Step::Nothing);
            assert_eq!(
                press(&m, section, &r[0], Input::Act('c')),
                Step::Ask(Ask::Copy(cmd.into()))
            );

            // Failed: Enter tries again.
            m = running();
            job(&mut m, 7, finished(false, "offline", None));
            let r = row(&m, section, id);
            assert_eq!(r[0].value, "Try again");
            assert_eq!(r[0].lines, ["Could not update: offline"]);
            assert_eq!(
                press(&m, section, &r[0], Input::Enter),
                settings(SettingsAction::StartUpdate)
            );

            // No releases address: the reason, whatever the phase.
            m = model();
            m.settings.facts.releases = false;
            let r = row(&m, section, id);
            assert!(r[0].disabled.is_some());
            assert!(matches!(
                press(&m, section, &r[0], Input::Enter),
                Step::Say(_)
            ));
        }
    }
}
