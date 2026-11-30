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

#[cfg(test)]
mod tests {
    use super::*;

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
