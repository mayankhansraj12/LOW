//! What the store keeps beside a file: the forms LOW made of it (plan 4.3), named by
//! what made them, so a form that exists is never made again.

use serde::{Deserialize, Serialize};

/// One form of a stored file, under `forms/<shard>/<blob>/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "form", rename_all = "snake_case")]
pub enum FormKey {
    /// Extracted or decoded text (`text.txt`) and its page, sheet or slide index
    /// (`text.json`).
    Text,
    /// A JPEG of at most 512 px on its long side (`thumb.jpg`).
    Thumb,
    /// An image within `edge` px on its long side and, when given, `max_bytes`:
    /// `img-1568.png`, `img-1568-250k.jpg`.
    Image {
        edge: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_bytes: Option<u64>,
    },
    /// A PDF page drawn within `edge` px: `page-3-1568.jpg`.
    Page { page: u32, edge: u32 },
}

impl FormKey {
    /// The form's file name without its extension, which the reader picks (PNG or JPEG).
    pub fn stem(&self) -> String {
        match *self {
            FormKey::Text => "text".into(),
            FormKey::Thumb => "thumb".into(),
            FormKey::Image {
                edge,
                max_bytes: None,
            } => format!("img-{edge}"),
            FormKey::Image {
                edge,
                max_bytes: Some(b),
            } => format!("img-{edge}-{}k", b.div_ceil(1000)),
            FormKey::Page { page, edge } => format!("page-{page}-{edge}"),
        }
    }
}

/// What a part of an extracted text is: a PDF's page, a workbook's sheet, a deck's slide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexUnit {
    Page,
    Sheet,
    Slide,
}

/// One part of an extracted text: where its marker line (`--- page 3 ---`) starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexPart {
    /// The byte offset of its marker line in `text.txt`.
    pub start: u64,
    /// The line of its marker, from 1.
    pub line: u32,
    /// A sheet's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A sheet's true row count, before the 1,000-row cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u32>,
}

/// `text.json`: the index of `text.txt`, and the reader that wrote both (`"pdf-text/1"`,
/// `"sheet-csv/1"`, `"pptx-text/1"`, `"docx-text/1"`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextIndex {
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<IndexUnit>,
    /// In order; empty for a text with no parts (a Word document).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<IndexPart>,
    pub lines: u32,
    pub bytes: u64,
}

impl TextIndex {
    /// Parts `a` to `b` of `text` (from 1, both included, clamped), each with its marker
    /// line. `None`: no such part, or an index that does not fit the text.
    pub fn slice<'a>(&self, text: &'a str, [a, b]: [u32; 2]) -> Option<&'a str> {
        let n = u32::try_from(self.parts.len()).ok()?;
        if a == 0 || a > b || a > n {
            return None;
        }
        let b = b.min(n);
        let start = usize::try_from(self.parts[a as usize - 1].start).ok()?;
        let end = match self.parts.get(b as usize) {
            Some(next) => usize::try_from(next.start).ok()?,
            None => text.len(),
        };
        text.get(start..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_index_slices_its_text_by_part() {
        let text = "--- page 1 ---\none\n--- page 2 ---\ntwo\n--- page 3 ---\nthree\n";
        let starts = [0u64, 19, 38];
        let index = TextIndex {
            by: "pdf-text/1".into(),
            unit: Some(IndexUnit::Page),
            parts: starts
                .iter()
                .enumerate()
                .map(|(i, s)| IndexPart {
                    start: *s,
                    line: 1 + 2 * i as u32,
                    name: None,
                    rows: None,
                })
                .collect(),
            lines: 6,
            bytes: text.len() as u64,
        };
        assert_eq!(index.slice(text, [2, 2]), Some("--- page 2 ---\ntwo\n"));
        assert_eq!(
            index.slice(text, [2, 9]),
            Some("--- page 2 ---\ntwo\n--- page 3 ---\nthree\n")
        );
        assert_eq!(index.slice(text, [0, 1]), None);
        assert_eq!(index.slice(text, [4, 4]), None);
        let json = serde_json::to_string(&index).unwrap();
        assert!(
            json.starts_with(r#"{"by":"pdf-text/1","unit":"page","parts":[{"start":0,"line":1}"#),
            "{json}"
        );
    }

    #[test]
    fn forms_are_named_by_what_made_them() {
        assert_eq!(FormKey::Text.stem(), "text");
        assert_eq!(FormKey::Thumb.stem(), "thumb");
        let img = FormKey::Image {
            edge: 1568,
            max_bytes: None,
        };
        assert_eq!(img.stem(), "img-1568");
        let small = FormKey::Image {
            edge: 1568,
            max_bytes: Some(250_000),
        };
        assert_eq!(small.stem(), "img-1568-250k");
        assert_eq!(
            FormKey::Page {
                page: 3,
                edge: 1568
            }
            .stem(),
            "page-3-1568"
        );
    }
}
