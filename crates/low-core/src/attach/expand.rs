//! What a request carries of each attached file (plan-attachments 3.2, 3.3, 5.2, 5.3).
//!
//! [`decide`] picks the form from the file and the route alone, never from the room left,
//! so the same transcript expands to the same bytes on every request and after a restart.
//! What depends on the room (the "quarter of the room" rule of 5.3, a part of a long text)
//! is fixed in the file's block when the message is sent ([`pin`]).

use super::{FormKey, Store};
use crate::config::PdfSetting;
use base64::Engine as _;
use low_types::{
    BlobId, ContentBlock, FileBlock, FileForm, FileKind, FilePlan, InputLimits, LeftOut,
    MediaDetail, Message, Route, Sent, SentAs, TranscriptItem,
};

/// A PDF over this many bytes goes as text under `pdf = "auto"` (plan-attachments 5.3).
pub const AUTO_PDF_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// The long edge an image is sent at on `limits`, within the user's own choice.
fn edge_of(file: &FileBlock, limits: &InputLimits) -> u32 {
    file.edge
        .map_or(limits.image_edge, |e| e.min(limits.image_edge))
        .max(1)
}

/// The image as sent: within its edge, the way the route scales it.
fn sent_size(file: &FileBlock, limits: &InputLimits) -> (Option<u32>, Option<u32>) {
    match (file.facts.width, file.facts.height) {
        (Some(w), Some(h)) => {
            let (w, h) = low_attach::fit(w, h, edge_of(file, limits), &limits.image_tokens);
            (Some(w), Some(h))
        }
        _ => (None, None),
    }
}

/// Whether a PDF fits what the route reads natively.
fn pdf_fits(file: &FileBlock, limits: &InputLimits) -> bool {
    let pages = file.facts.pages.unwrap_or(0);
    limits.pdf
        && (limits.pdf_max_bytes == 0 || file.bytes <= limits.pdf_max_bytes)
        && (limits.pdf_max_pages == 0 || pages <= limits.pdf_max_pages)
        && limits.files_room.is_none_or(|r| file.bytes <= r)
}

/// The pages of a PDF sent as images: the part asked for, else as many from the first as
/// one request may carry.
fn page_span(file: &FileBlock, limits: &InputLimits) -> [u32; 2] {
    let pages = file.facts.pages.unwrap_or(1).max(1);
    match file.part.and_then(|p| p.pages) {
        Some([a, b]) => [a.max(1), b.min(pages).max(a.max(1))],
        None => [1, pages.min(limits.max_images.max(1))],
    }
}

/// How `file` goes to a route that takes `limits`, under `[attachments] pdf`. `model`
/// names the model where a file is left out. Pure.
pub fn decide(file: &FileBlock, limits: &InputLimits, pdf: PdfSetting, model: &str) -> Sent {
    let unread = || {
        Sent::LeftOut(LeftOut::Unread {
            model: model.to_string(),
        })
    };
    let text = || Sent::Text { part: file.part };
    match file.kind {
        FileKind::Image => {
            if !limits.vision {
                return unread();
            }
            let (width, height) = sent_size(file, limits);
            Sent::Native { width, height }
        }
        FileKind::Pdf => {
            let scan = file.facts.text_layer == Some(false);
            let render = cfg!(feature = "pdf-render") && limits.vision;
            let pages = || {
                if render {
                    Sent::Pages {
                        pages: page_span(file, limits),
                    }
                } else if scan {
                    unread()
                } else {
                    text()
                }
            };
            let fits = pdf_fits(file, limits);
            let native = || {
                if fits {
                    Sent::Native {
                        width: None,
                        height: None,
                    }
                } else if scan {
                    pages()
                } else {
                    text()
                }
            };
            match file.form {
                FileForm::Text => text(),
                FileForm::Pages => pages(),
                FileForm::Native => native(),
                FileForm::Auto => match pdf {
                    PdfSetting::Text if !scan => text(),
                    PdfSetting::Native => native(),
                    _ if fits && (file.bytes <= AUTO_PDF_MAX_BYTES || scan) => native(),
                    _ if scan => pages(),
                    _ => text(),
                },
            }
        }
        FileKind::Text | FileKind::Sheet | FileKind::Doc | FileKind::Slides => text(),
    }
}

/// The bytes `sent` adds to each request, before base64, about.
pub fn sent_bytes(file: &FileBlock, limits: &InputLimits, sent: &Sent) -> u64 {
    match sent {
        Sent::Native { width, height } if file.kind == FileKind::Image => {
            let scale = match (file.facts.width, file.facts.height, width, height) {
                (Some(w), Some(h), Some(sw), Some(sh)) if w > 0 && h > 0 => {
                    (f64::from(*sw) * f64::from(*sh) / (f64::from(w) * f64::from(h))).min(1.0)
                }
                _ => 1.0,
            };
            ((file.bytes as f64 * scale) as u64).min(limits.image_max_bytes.max(1))
        }
        Sent::Native { .. } => file.bytes,
        Sent::Text { .. } => file.facts.text_bytes.unwrap_or(file.bytes),
        Sent::Pages { pages } => {
            let n = u64::from(pages[1].saturating_sub(pages[0]) + 1);
            n * limits.image_max_bytes.min(300 * 1024)
        }
        Sent::LeftOut(_) => 0,
    }
}

/// The text-equivalent bytes a file counts as in the context's estimates, from its facts
/// alone: the engine sets the item's real count from the plan when it is sent.
pub fn estimate_bytes(file: &FileBlock) -> usize {
    let text = file.facts.text_bytes.unwrap_or(0) as usize;
    match file.kind {
        FileKind::Image => 1_500 * 4,
        FileKind::Pdf => text + file.facts.pages.unwrap_or(1) as usize * 1_568 * 4,
        _ => text.max(64),
    }
}

/// Fix in `file` what its plan decided from the room left, so every later request sends
/// it the same way: a PDF `auto` sent as text or as pages, and the part sent when not all.
pub fn pin(file: &mut FileBlock, plan: &FilePlan) {
    if file.form == FileForm::Auto && file.kind == FileKind::Pdf {
        match plan.sent {
            SentAs::Text => file.form = FileForm::Text,
            SentAs::Pages => file.form = FileForm::Pages,
            _ => {}
        }
    }
    if file.part.is_none() && plan.part.is_some() {
        file.part = plan.part;
    }
}

/// A file that was not there to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gone {
    pub blob: BlobId,
    pub name: String,
    /// `Removed` or `Missing`.
    pub why: LeftOut,
}

/// [`expand_messages`]'s result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Expanded {
    pub messages: Vec<Message>,
    /// Files the store no longer has, once each.
    pub gone: Vec<Gone>,
}

/// `detail` on a file part, where the route takes it.
fn detail(file: &FileBlock, limits: &InputLimits) -> Option<MediaDetail> {
    let openai = matches!(limits.route, Route::OpenAi | Route::ChatgptPlan);
    match file.kind {
        FileKind::Image if openai => Some(MediaDetail::High),
        FileKind::Pdf if openai && limits.pdf_detail => Some(match file.facts.text_layer {
            Some(false) => MediaDetail::High,
            _ => MediaDetail::Low,
        }),
        _ => None,
    }
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// An image form's media type, by its first bytes (the reader picks PNG or JPEG).
fn image_type(bytes: &[u8], fallback: &str) -> String {
    if bytes.starts_with(b"\x89PNG") {
        "image/png".into()
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg".into()
    } else if bytes.starts_with(b"GIF8") {
        "image/gif".into()
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp".into()
    } else {
        fallback.to_string()
    }
}

/// The image of `file` as the route takes it: the stored copy when it fits, else the
/// form within the route's edge and bytes. `None`: it could not be made.
pub async fn image_for(
    file: &FileBlock,
    limits: &InputLimits,
    store: &Store,
) -> Option<(String, std::sync::Arc<[u8]>)> {
    let edge = edge_of(file, limits);
    let fits_edge =
        matches!((file.facts.width, file.facts.height), (Some(w), Some(h)) if w.max(h) <= edge);
    let takes_type = limits.image_types.is_empty() || limits.image_types.contains(&file.media_type);
    if fits_edge && takes_type && file.bytes <= limits.image_max_bytes && !file.facts.animated {
        let bytes = store.bytes(&file.blob).ok()?;
        return Some((file.media_type.clone(), bytes));
    }
    let max_bytes = (limits.image_max_bytes < 5 * 1024 * 1024).then_some(limits.image_max_bytes);
    let key = FormKey::Image { edge, max_bytes };
    let bytes = store.form(&file.blob, &key).await.ok()?;
    Some((image_type(&bytes, "image/jpeg"), bytes))
}

/// The body blocks of `file` sent as `sent`. `None`: the store could not give them.
async fn body(
    file: &FileBlock,
    sent: &Sent,
    limits: &InputLimits,
    store: &Store,
) -> Option<Vec<ContentBlock>> {
    match sent {
        Sent::Native { .. } if file.kind == FileKind::Image => {
            let (media_type, bytes) = image_for(file, limits, store).await?;
            Some(vec![ContentBlock::Media {
                media_type,
                data: b64(&bytes),
                name: None,
                detail: detail(file, limits),
            }])
        }
        Sent::Native { .. } => {
            let bytes = store.bytes(&file.blob).ok()?;
            Some(vec![ContentBlock::Media {
                media_type: file.media_type.clone(),
                data: b64(&bytes),
                name: Some(file.name.clone()),
                detail: detail(file, limits),
            }])
        }
        Sent::Text { part } => {
            if file.kind != FileKind::Text {
                store.form(&file.blob, &FormKey::Text).await.ok()?;
            }
            let t = store.text(&file.blob, part.as_ref()).ok()?;
            Some(vec![ContentBlock::Text {
                text: format!("<file>\n{}\n</file>", t.text),
            }])
        }
        Sent::Pages { pages } => {
            let mut out = Vec::new();
            for p in pages[0]..=pages[1] {
                let key = FormKey::Page {
                    page: p,
                    edge: limits.image_edge,
                };
                let bytes = store.form(&file.blob, &key).await.ok()?;
                out.push(ContentBlock::Text {
                    text: format!("Page {p}:"),
                });
                out.push(ContentBlock::Media {
                    media_type: image_type(&bytes, "image/jpeg"),
                    data: b64(&bytes),
                    name: None,
                    detail: None,
                });
            }
            Some(out)
        }
        Sent::LeftOut(_) => Some(Vec::new()),
    }
}

/// The request's messages from `messages`, each sent in turn `turns[i]` (a message
/// without one has no files): each `File` block becomes its label and its body in the
/// form `limits` allow, read from `store` (plan 5.2). `model` names the model in a "left
/// out" label.
pub async fn expand_messages(
    messages: &[Message],
    turns: &[u32],
    limits: &InputLimits,
    pdf: PdfSetting,
    model: &str,
    store: &Store,
) -> Expanded {
    let mut out = Expanded::default();
    for (i, m) in messages.iter().enumerate() {
        if !m.content.iter().any(|b| matches!(b, ContentBlock::File(_))) {
            out.messages.push(m.clone());
            continue;
        }
        let turn = turns.get(i).copied().unwrap_or(0);
        let mut content = Vec::with_capacity(m.content.len() + 4);
        for block in &m.content {
            let ContentBlock::File(file) = block else {
                content.push(block.clone());
                continue;
            };
            let mut sent = if store.has(&file.blob) {
                decide(file, limits, pdf, model)
            } else if store.is_removed(&file.blob) {
                Sent::LeftOut(LeftOut::Removed)
            } else {
                Sent::LeftOut(LeftOut::Missing)
            };
            let mut blocks = body(file, &sent, limits, store).await;
            if blocks.is_none() {
                // The store has it but could not give this form: as good as missing.
                sent = Sent::LeftOut(LeftOut::Missing);
                blocks = Some(Vec::new());
            }
            if let Sent::LeftOut(why @ (LeftOut::Removed | LeftOut::Missing)) = &sent
                && !out.gone.iter().any(|g| g.blob == file.blob)
            {
                out.gone.push(Gone {
                    blob: file.blob.clone(),
                    name: file.name.clone(),
                    why: why.clone(),
                });
            }
            content.push(ContentBlock::Text {
                text: low_attach::label(turn, file, &sent),
            });
            content.extend(blocks.unwrap_or_default());
        }
        out.messages.push(Message {
            content,
            ..m.clone()
        });
    }
    out
}

/// [`expand_messages`] over transcript items, by their turns, under `store`'s settings.
pub async fn expand_items(
    items: &[TranscriptItem],
    limits: &InputLimits,
    model: &str,
    store: &Store,
) -> Expanded {
    let messages: Vec<Message> = items.iter().map(|i| i.message.clone()).collect();
    let turns: Vec<u32> = items.iter().map(|i| i.turn).collect();
    expand_messages(&messages, &turns, limits, store.config().pdf, model, store).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{FileFacts, FilePart, ImageTokens};

    fn file(kind: FileKind, bytes: u64, facts: FileFacts) -> FileBlock {
        FileBlock {
            blob: BlobId("a".repeat(64)),
            name: "f".into(),
            media_type: match kind {
                FileKind::Pdf => "application/pdf".into(),
                FileKind::Image => "image/png".into(),
                _ => "text/plain".into(),
            },
            kind,
            bytes,
            facts,
            n: 1,
            form: FileForm::Auto,
            part: None,
            edge: None,
        }
    }

    fn claude() -> InputLimits {
        InputLimits {
            route: Route::Anthropic,
            vision: true,
            pdf: true,
            image_types: vec!["image/png".into(), "image/jpeg".into()],
            image_edge: 1568,
            image_max_bytes: 5 * 1024 * 1024,
            image_tokens: ImageTokens::Patch {
                px: 28,
                max_tokens: 1568,
                times_1000: 1000,
            },
            max_images: 100,
            pdf_max_pages: 100,
            pdf_max_bytes: 32 * 1024 * 1024,
            pdf_page_tokens: 1568,
            pdf_detail: false,
            files_room: None,
        }
    }

    #[test]
    fn the_form_follows_the_route_and_the_setting() {
        let pdf = file(
            FileKind::Pdf,
            1_000_000,
            FileFacts {
                pages: Some(12),
                text_layer: Some(true),
                ..Default::default()
            },
        );
        let native = Sent::Native {
            width: None,
            height: None,
        };
        let text = Sent::Text { part: None };
        assert_eq!(decide(&pdf, &claude(), PdfSetting::Auto, "m"), native);
        assert_eq!(decide(&pdf, &claude(), PdfSetting::Text, "m"), text);
        let big = FileBlock {
            bytes: 9 * 1024 * 1024,
            ..pdf.clone()
        };
        assert_eq!(decide(&big, &claude(), PdfSetting::Auto, "m"), text);
        assert_eq!(decide(&big, &claude(), PdfSetting::Native, "m"), native);
        let plain = InputLimits::text_only();
        assert_eq!(decide(&pdf, &plain, PdfSetting::Native, "m"), text);
        let pinned = FileBlock {
            form: FileForm::Text,
            part: Some(FilePart {
                pages: Some([2, 3]),
                lines: None,
            }),
            ..pdf
        };
        assert_eq!(
            decide(&pinned, &claude(), PdfSetting::Auto, "m"),
            Sent::Text { part: pinned.part }
        );
        let img = file(
            FileKind::Image,
            1000,
            FileFacts {
                width: Some(800),
                height: Some(600),
                ..Default::default()
            },
        );
        assert!(matches!(
            decide(&img, &claude(), PdfSetting::Auto, "m"),
            Sent::Native { .. }
        ));
        assert_eq!(
            decide(&img, &plain, PdfSetting::Auto, "bonsai"),
            Sent::LeftOut(LeftOut::Unread {
                model: "bonsai".into()
            })
        );
    }
}
