//! Search across every page (plan-tui-settings 2.5): the result list in place of the rows,
//! "Section › Label" and the value, and Enter goes to the row on its page. The sections
//! beside it say how many hits each has, and dim the ones with none (`shell::nav`).

use super::Screen;
use low_view::app::terminal::{self, Hit, Item, Kind};
use low_view::words;

/// The hits for the query, as items: a line that says how many, then one a hit.
pub(crate) fn items(s: &Screen) -> Vec<Item> {
    let q = s.query.trim();
    let hits = terminal::search(&s.model, &s.term, q);
    let head = match hits.len() {
        0 => format!(
            "{} {}",
            words::fill(words::NO_MATCH, &[("words", q)]),
            words::FEWER_WORDS
        ),
        1 => words::fill(words::ONE_MATCH, &[("words", q)]),
        n => words::fill(words::MATCHES, &[("n", &n.to_string()), ("words", q)]),
    };
    let mut out = vec![Item {
        id: "#search".into(),
        kind: Kind::Heading,
        label: head,
        ..Item::default()
    }];
    out.extend(hits.into_iter().map(|h| Item {
        id: key(&h),
        label: h.path,
        depth: 0,
        lines: Vec::new(),
        ..h.item
    }));
    out
}

fn key(h: &Hit) -> String {
    format!("{}::{}", h.page.slug(), h.item.id)
}

/// The hit an item of [`items`] is.
pub(crate) fn hit(s: &Screen, id: &str) -> Option<Hit> {
    terminal::search(&s.model, &s.term, s.query.trim())
        .into_iter()
        .find(|h| key(h) == id)
}
