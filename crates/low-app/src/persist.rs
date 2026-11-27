//! `<state>/app.toml`: the window, the sidebar and the open sessions, kept between runs.
//!
//! Writes are atomic (a temporary file renamed over the old one) and happen on a small
//! thread at most once a second, however often the layout changes.

use low_core::config::Paths;
use low_view::app::SavedState;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub fn path(paths: &Paths) -> PathBuf {
    paths.state.join("app.toml")
}

/// The saved state, or the defaults when there is none (or it cannot be read).
pub fn load(file: &Path) -> SavedState {
    std::fs::read_to_string(file)
        .map(|t| SavedState::parse(&t))
        .unwrap_or_default()
}

pub fn write(file: &Path, state: &SavedState) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let text = format!(
        "# Written by the LOW app: window layout and open sessions.\n{}",
        state.to_toml()
    );
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, file)
}

enum Msg {
    Save(SavedState),
    Finish(SavedState),
}

/// Writes `app.toml` in the background, at most once per interval.
pub struct Persister {
    tx: mpsc::Sender<Msg>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Persister {
    pub const INTERVAL: Duration = Duration::from_secs(1);

    pub fn start(file: PathBuf, interval: Duration) -> Self {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("low-app-state".into())
            .spawn(move || run(&file, interval, &rx))
            .ok();
        Self { tx, thread }
    }

    /// Ask for the state to be written soon.
    pub fn save(&self, state: SavedState) {
        let _ = self.tx.send(Msg::Save(state));
    }

    /// Write the final state now and stop.
    pub fn finish(mut self, state: SavedState) {
        let _ = self.tx.send(Msg::Finish(state));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(file: &Path, interval: Duration, rx: &mpsc::Receiver<Msg>) {
    let mut pending: Option<SavedState> = None;
    let mut written: Option<SavedState> = None;
    let mut last: Option<Instant> = None;
    loop {
        let wait = match (&pending, last) {
            (None, _) => None,
            (Some(_), None) => Some(Duration::ZERO),
            (Some(_), Some(t)) => Some(interval.saturating_sub(t.elapsed())),
        };
        let msg = match wait {
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            },
            Some(w) if w.is_zero() => None,
            Some(w) => match rx.recv_timeout(w) {
                Ok(m) => Some(m),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    if let Some(s) = pending.take() {
                        let _ = write(file, &s);
                    }
                    return;
                }
            },
        };
        match msg {
            Some(Msg::Save(s)) => pending = Some(s),
            Some(Msg::Finish(s)) => {
                let _ = write(file, &s);
                return;
            }
            None => {
                if let Some(s) = pending.take() {
                    if written.as_ref() != Some(&s) {
                        let _ = write(file, &s);
                        written = Some(s);
                    }
                    last = Some(Instant::now());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{ProjectId, SessionId};
    use low_view::app::OpenRef;

    fn state(n: usize) -> SavedState {
        SavedState {
            open: (0..n)
                .map(|i| OpenRef {
                    project: ProjectId("p".into()),
                    id: SessionId(format!("s{i}")),
                })
                .collect(),
            ..Default::default()
        }
    }

    fn wait_for(file: &Path, want: &SavedState) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while &load(file) != want {
            assert!(Instant::now() < deadline, "app.toml never got {want:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn writes_at_most_once_per_interval_and_flushes_at_the_end() {
        let dir = std::env::temp_dir().join(format!("low-app-persist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("state").join("app.toml");
        let p = Persister::start(file.clone(), Duration::from_secs(5));
        p.save(state(1));
        wait_for(&file, &state(1));
        // Within the interval a new state waits...
        p.save(state(2));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(load(&file), state(1));
        // ...but the last one is always written when the app closes.
        p.finish(state(3));
        assert_eq!(load(&file), state(3));
        assert!(
            std::fs::read_to_string(&file)
                .unwrap()
                .starts_with("# Written by the LOW app")
        );
        assert_eq!(load(&dir.join("missing.toml")), SavedState::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
