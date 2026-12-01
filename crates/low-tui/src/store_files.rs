//! [`StoreFiles`]: the [`FileHost`] over a host's attached-files store, for every place
//! the terminal interface runs: `low` in a terminal, the Mac app's terminal view
//! (`low-bridge`'s `term.*`) and the egui app's.

use crate::files::{FileHost, Staging};
use low_core::attach::{SNIFF_BYTES, StageOpts, Store};
use low_types::{FileBlock, FileKind, FilePlan, FileTotal, InputLimits, Room};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Called after each report a staging sends, so an embedder that draws on its own ticks
/// knows to take them ([`crate::TuiSession::poll_files`]).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Stages into `Store` on a tokio runtime; the store's readers plan (`low_attach::plan`,
/// `total` and `sniff`).
pub struct StoreFiles {
    store: Arc<Store>,
    rt: tokio::runtime::Handle,
    source: &'static str,
    wake: Option<Wake>,
}

impl StoreFiles {
    /// Files staged on `rt` into `store`; `source` is how they came, for the store's
    /// sidecar (`cli`, `terminal`).
    pub fn new(store: Arc<Store>, rt: tokio::runtime::Handle, source: &'static str) -> Self {
        Self {
            store,
            rt,
            source,
            wake: None,
        }
    }

    /// Call `wake` after each report.
    pub fn with_wake(mut self, wake: Wake) -> Self {
        self.wake = Some(wake);
        self
    }
}

impl FileHost for StoreFiles {
    fn stage(&self, path: PathBuf, on: Box<dyn Fn(Staging) + Send + Sync>) {
        let (store, source, wake) = (self.store.clone(), self.source, self.wake.clone());
        self.rt.spawn(async move {
            let tell = move |s: Staging| {
                on(s);
                if let Some(w) = &wake {
                    w();
                }
            };
            let opts = StageOpts {
                source: Some(source.into()),
                ..Default::default()
            };
            let done = store
                .stage(&path, opts, &|p| tell(Staging::Progress(p)))
                .await;
            tell(Staging::Done(done));
        });
    }

    fn stage_pasted(&self, path: PathBuf, name: &str, on: Box<dyn Fn(Staging) + Send + Sync>) {
        let (store, wake) = (self.store.clone(), self.wake.clone());
        let opts = StageOpts {
            name: Some(name.into()),
            temp: true,
            source: Some("paste".into()),
        };
        self.rt.spawn(async move {
            let tell = move |s: Staging| {
                on(s);
                if let Some(w) = &wake {
                    w();
                }
            };
            let done = store
                .stage(&path, opts, &|p| tell(Staging::Progress(p)))
                .await;
            tell(Staging::Done(done));
        });
    }

    fn plan(&self, file: &FileBlock, limits: &InputLimits, room: &Room) -> FilePlan {
        self.store.readers().plan(file, limits, room)
    }

    fn total(&self, plans: &[FilePlan], room: &Room) -> FileTotal {
        self.store.readers().total(plans, room)
    }

    fn sniff(&self, path: &Path) -> Option<FileKind> {
        let mut head = Vec::with_capacity(SNIFF_BYTES);
        std::fs::File::open(path)
            .ok()?
            .take(SNIFF_BYTES as u64)
            .read_to_end(&mut head)
            .ok()?;
        let name = path.file_name()?.to_string_lossy();
        self.store
            .readers()
            .sniff(&head, &name)
            .ok()
            .map(|s| s.kind)
    }
}
