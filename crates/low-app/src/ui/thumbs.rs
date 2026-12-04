//! Thumbnails of attached files (ui-spec.md 5.26, 10.2): textures of the JPEGs the host
//! wrote (`StagedFile.thumb`, `FileCard.thumb`), never the user's own bytes.
//!
//! - Decoding runs off the UI thread, on one worker thread started on first use; a frame
//!   asks with [`Thumbs::texture`], gets `None` until the picture is ready, and is asked to
//!   repaint once it is.
//! - At most `limits.thumb_textures` (24) textures live at once, each at most
//!   `limits.thumb_px` (512) on its long side; the least recently drawn goes first, and
//!   [`Thumbs::retain`] drops those of messages whose rows' layouts left the transcript's
//!   cache (`limits.layout_cache_rows`).
//! - In low-memory mode there are none: [`Thumbs::texture`] answers `None` and decodes
//!   nothing.
//!
//! One per egui context: [`Thumbs::of`].

use egui::{ColorImage, Context, Id, TextureHandle, TextureId, TextureOptions};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

/// A decoded picture, waiting for the UI thread to make it a texture.
type Decoded = (PathBuf, Option<ColorImage>);

#[derive(Default)]
struct Inner {
    textures: HashMap<PathBuf, TextureHandle>,
    /// Least recently drawn first.
    order: VecDeque<PathBuf>,
    /// Asked for and not decoded yet.
    pending: HashSet<PathBuf>,
    /// Paths that did not decode: not asked again.
    failed: HashSet<PathBuf>,
    jobs: Option<mpsc::Sender<PathBuf>>,
    done: Option<Arc<Mutex<Vec<Decoded>>>>,
}

/// The thumbnail cache of one egui context.
#[derive(Clone, Default)]
pub struct Thumbs {
    inner: Arc<Mutex<Inner>>,
}

impl Thumbs {
    /// The cache of `ctx`, made on first use.
    pub fn of(ctx: &Context) -> Thumbs {
        ctx.data_mut(|d| {
            d.get_temp_mut_or_insert_with(Id::unique("low-thumbs"), Thumbs::default)
                .clone()
        })
    }

    /// The most textures alive at once.
    pub fn budget() -> usize {
        low_view::Tokens::get().limits.thumb_textures
    }

    /// The texture of the JPEG at `path`, once decoded; `None` meanwhile, in low-memory
    /// mode, and for a file that does not decode.
    pub fn texture(&self, ctx: &Context, path: &Path, low_memory: bool) -> Option<TextureId> {
        let mut inner = self.inner.lock().unwrap();
        if low_memory {
            // None in low-memory mode: the ones made before it was turned on go too.
            inner.textures.clear();
            inner.order.clear();
            return None;
        }
        self.take_done(ctx, &mut inner);
        if let Some(t) = inner.textures.get(path).map(TextureHandle::id) {
            inner.order.retain(|p| p != path);
            inner.order.push_back(path.to_path_buf());
            return Some(t);
        }
        if inner.failed.contains(path) || !inner.pending.insert(path.to_path_buf()) {
            return None;
        }
        let jobs = self.worker(ctx, &mut inner);
        let _ = jobs.send(path.to_path_buf());
        None
    }

    /// Textures alive now (the self-test's `thumb_textures`).
    pub fn len(&self) -> usize {
        self.inner.lock().unwrap().textures.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Keep only the textures `keep` says are still wanted: the transcript drops those of
    /// messages whose layouts it no longer keeps.
    pub fn retain(&self, keep: impl Fn(&Path) -> bool) {
        let mut inner = self.inner.lock().unwrap();
        inner.textures.retain(|p, _| keep(p));
        let Inner {
            order, textures, ..
        } = &mut *inner;
        order.retain(|p| textures.contains_key(p));
    }

    /// Drop every texture (low-memory mode turned on).
    pub fn clear(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.textures.clear();
        inner.order.clear();
    }

    /// Make textures of what the worker decoded, within the budget.
    fn take_done(&self, ctx: &Context, inner: &mut Inner) {
        let Some(done) = inner.done.clone() else {
            return;
        };
        let ready: Vec<Decoded> = std::mem::take(&mut *done.lock().unwrap());
        for (path, image) in ready {
            inner.pending.remove(&path);
            let Some(image) = image else {
                inner.failed.insert(path);
                continue;
            };
            while inner.textures.len() >= Self::budget() {
                let Some(oldest) = inner.order.pop_front() else {
                    break;
                };
                inner.textures.remove(&oldest);
            }
            let name = format!("thumb:{}", path.display());
            let handle = ctx.load_texture(name, image, TextureOptions::LINEAR);
            inner.textures.insert(path.clone(), handle);
            inner.order.push_back(path);
        }
    }

    /// The worker's queue, started on first use.
    fn worker(&self, ctx: &Context, inner: &mut Inner) -> mpsc::Sender<PathBuf> {
        if let Some(jobs) = &inner.jobs {
            return jobs.clone();
        }
        let (tx, rx) = mpsc::channel::<PathBuf>();
        let done = Arc::new(Mutex::new(Vec::new()));
        let out = done.clone();
        let ctx = ctx.clone();
        let max = low_view::Tokens::get().limits.thumb_px as u32;
        let spawned = std::thread::Builder::new()
            .name("low-thumbs".into())
            .spawn(move || {
                for path in rx {
                    let image = decode(&path, max);
                    out.lock().unwrap().push((path, image));
                    ctx.request_repaint();
                }
            });
        if spawned.is_err() {
            // No thread: no thumbnails; the wells show their icons.
            inner.failed.extend(inner.pending.drain());
        }
        inner.jobs = Some(tx.clone());
        inner.done = Some(done);
        tx
    }
}

/// A JPEG (or PNG) the host wrote, as an egui image within `max` px on its long side.
pub fn decode(path: &Path, max: u32) -> Option<ColorImage> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    let img = if img.width().max(img.height()) > max {
        img.thumbnail(max, max)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thumbnail_decodes_within_its_size_and_low_memory_has_none() {
        let dir = std::env::temp_dir().join(format!("low-thumbs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("thumb.png");
        image::RgbaImage::from_pixel(1024, 256, image::Rgba([200, 10, 10, 255]))
            .save(&path)
            .unwrap();
        let img = decode(&path, 512).unwrap();
        assert_eq!(img.size, [512, 128]);
        assert!(decode(&dir.join("missing.jpg"), 512).is_none());

        let ctx = Context::default();
        let thumbs = Thumbs::of(&ctx);
        assert_eq!(thumbs.texture(&ctx, &path, true), None);
        assert!(thumbs.is_empty());
        // Decoded off the UI thread: a later frame has it.
        let mut got = None;
        for _ in 0..200 {
            got = thumbs.texture(&ctx, &path, false);
            if got.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(got.is_some());
        assert_eq!(thumbs.len(), 1);
        thumbs.retain(|_| false);
        assert!(thumbs.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
