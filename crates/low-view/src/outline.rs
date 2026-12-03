//! The parity outlines (ui-spec.md 12.4): what each mockup screen holds for assistive
//! technology, one element a line, in reading order, which both apps must produce.
//!
//! `tests/fixtures/ui/outline-<screen>.txt` (the seven screens of [`SCREENS`]) holds one
//! element a line: two spaces of indent for each level it is nested in, a canonical role of
//! [`ROLES`], one space, and its accessible name (ui-spec.md 8.3). No values and no states:
//! those differ by platform and by moment. A line that only one app has starts with
//! `[egui] ` or `[mac] `, before the indent. Blank lines and lines starting with `#` are
//! for people.
//!
//! Each app maps its own roles to these (egui's `Role::Button` with a menu is
//! `menu-button`; SwiftUI's `.isToggle` button is `toggle`) and prints its tree in this
//! form; [`parse`] and [`for_platform`] give the lines to compare it with.

/// The mockup screens, by the names of their outline files; `attach` is attached files
/// (plan-attachments 7.14).
pub const SCREENS: [&str; 7] = [
    "workspace",
    "terminal",
    "onboarding",
    "settings-providers",
    "models",
    "palette",
    "attach",
];

/// Outlines of a page or a panel rather than a mockup screen: the Usage page
/// (`outline-usage.txt`), the workspace's Plan and Review tabs (`outline-plan.txt`,
/// `outline-review.txt`: the tab panel alone), the Agents tab of the fixture screen
/// `Screen::Agents` (`outline-agents.txt`, the plan for parallel sub-agents 4.12), and the
/// sub-agent sheet (`outline-agent-sheet.txt`, ui-spec.md 6.18).
pub const PAGES: [&str; 6] = [
    "usage",
    "plan",
    "review",
    "agents",
    "agents-card",
    "agent-sheet",
];

/// `tests/fixtures/ui/outline-paused.txt`: the outlines under construction, whose files
/// hold a target the apps do not draw yet (plan-finish FS-8).
pub const PAUSED_FILE: &str = include_str!("../../../tests/fixtures/ui/outline-paused.txt");

/// The variable that compares the paused outlines too: `LOW_OUTLINE_ALL=1`.
pub const ALL_VAR: &str = "LOW_OUTLINE_ALL";

/// The names of [`PAUSED_FILE`], one a line; blank lines and `#` lines are for people.
pub fn paused_names() -> Vec<&'static str> {
    PAUSED_FILE
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// Whether the outline test of `name` skips its comparison: it is paused and
/// `LOW_OUTLINE_ALL` is not `1`.
pub fn paused(name: &str) -> bool {
    std::env::var(ALL_VAR).as_deref() != Ok("1") && paused_names().contains(&name)
}

/// The workspace's Review tab panel, compared on its own with `outline-review.txt`:
/// [`without_subtree`] leaves it out of the workspace's outline, so the two apps' Review
/// tabs can change one at a time (the design pass, wave D1).
pub const REVIEW_PANEL: &str = "tab-panel Review";

/// The canonical roles, with the words of 8.3's role column they stand for.
pub const ROLES: [(&str, &str); 23] = [
    ("button", "button"),
    ("menu-button", "button with menu"),
    ("toggle", "toggle button"),
    ("checkbox", "checkbox"),
    ("radio-group", "radio group"),
    ("radio", "radio"),
    ("text-field", "text field, multi-line text field"),
    ("text-area", "text area"),
    ("list", "list, a log"),
    ("row", "row"),
    ("item", "item"),
    ("heading", "heading"),
    ("text", "text, label"),
    ("tab-list", "tab list"),
    ("tab", "tab"),
    ("tab-panel", "the content of a tab"),
    ("progress", "progress indicator"),
    ("splitter", "splitter, a pane's grip"),
    ("group", "group"),
    ("dialog", "dialog"),
    ("status", "status"),
    ("alert", "alert"),
    ("image", "image"),
];

/// Which app a line is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    Egui,
    Mac,
}

/// One element of an outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// How deeply it is nested: 0 at the top.
    pub depth: usize,
    /// One of [`ROLES`].
    pub role: String,
    pub name: String,
    /// Only this app has it; `None`: both do.
    pub only: Option<Platform>,
}

impl std::fmt::Display for Line {
    /// The line as the fixture has it, without its platform prefix.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{} {}", "  ".repeat(self.depth), self.role, self.name)
    }
}

/// Whether `role` is canonical.
pub fn is_role(role: &str) -> bool {
    ROLES.iter().any(|(r, _)| *r == role)
}

/// Read an outline file. An error names the line and what is wrong with it.
pub fn parse(text: &str) -> Result<Vec<Line>, String> {
    let mut out = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let at = |what: String| format!("line {}: {what}", i + 1);
        if raw.trim().is_empty() || raw.trim_start().starts_with('#') {
            continue;
        }
        let (only, rest) = if let Some(r) = raw.strip_prefix("[egui] ") {
            (Some(Platform::Egui), r)
        } else if let Some(r) = raw.strip_prefix("[mac] ") {
            (Some(Platform::Mac), r)
        } else {
            (None, raw)
        };
        let body = rest.trim_start_matches(' ');
        let indent = rest.len() - body.len();
        if indent % 2 != 0 {
            return Err(at("indent by two spaces a level".into()));
        }
        let depth = indent / 2;
        if depth > out.last().map_or(0, |l: &Line| l.depth + 1) {
            return Err(at("nested more than one level below the line before".into()));
        }
        let (role, name) = body.split_once(' ').unwrap_or((body, ""));
        if !is_role(role) {
            return Err(at(format!("`{role}` is not a canonical role")));
        }
        if name.trim().is_empty() || name != name.trim() {
            return Err(at("a role, one space, then the name".into()));
        }
        out.push(Line {
            depth,
            role: role.to_string(),
            name: name.to_string(),
            only,
        });
    }
    Ok(out)
}

/// The lines `platform` must produce, as text: one a line, without prefixes.
pub fn for_platform(lines: &[Line], platform: Platform) -> String {
    lines
        .iter()
        .filter(|l| l.only.is_none_or(|p| p == platform))
        .map(Line::to_string)
        .collect::<Vec<_>>()
        .join("\n")
}

/// An outline as text without what nests under its first line that is `head` (role and
/// name, without indent): the line itself stays. Unchanged when no line is.
pub fn without_subtree(text: &str, head: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let depth = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let Some(at) = lines.iter().position(|l| l.trim_start() == head) else {
        return text.to_string();
    };
    let d = depth(lines[at]);
    let end = lines[at + 1..]
        .iter()
        .position(|l| depth(l) <= d)
        .map_or(lines.len(), |n| at + 1 + n);
    lines[..=at]
        .iter()
        .chain(&lines[end..])
        .copied()
        .collect::<Vec<_>>()
        .join("\n")
}

/// The subtree [`without_subtree`] leaves out, with its head, moved to depth 0; empty when
/// there is none.
pub fn subtree(text: &str, head: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let depth = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let Some(at) = lines.iter().position(|l| l.trim_start() == head) else {
        return String::new();
    };
    let d = depth(lines[at]);
    std::iter::once(lines[at])
        .chain(lines[at + 1..].iter().copied().take_while(|l| depth(l) > d))
        .map(|l| &l[d..])
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paused_outlines_are_outline_files_each_named_once() {
        let names = paused_names();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ui");
        for (i, n) in names.iter().enumerate() {
            assert!(!names[..i].contains(n), "{n} is listed twice");
            assert!(
                SCREENS.contains(n) || PAGES.contains(n),
                "{n} is not an outline of SCREENS or PAGES"
            );
            assert!(dir.join(format!("outline-{n}.txt")).exists(), "{n}");
        }
    }

    #[test]
    fn a_subtree_is_left_out_or_taken_alone() {
        let text = "list A\n  tab-panel Review\n    button X\n      text Y\n  button Z\nbutton W";
        assert_eq!(
            without_subtree(text, REVIEW_PANEL),
            "list A\n  tab-panel Review\n  button Z\nbutton W"
        );
        assert_eq!(
            subtree(text, REVIEW_PANEL),
            "tab-panel Review\n  button X\n    text Y"
        );
        assert_eq!(without_subtree("button W", REVIEW_PANEL), "button W");
        assert_eq!(subtree("button W", REVIEW_PANEL), "");
    }

    fn fixture(name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ui")
            .join(format!("outline-{name}.txt"));
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    #[test]
    fn every_screen_has_an_outline_that_reads() {
        for s in SCREENS.iter().chain(&PAGES) {
            if let Err(e) = parse(&fixture(s)) {
                panic!("outline-{s}.txt: {e}");
            }
        }
    }

    #[test]
    fn lines_nest_and_name_their_platform() {
        let text = "# The sidebar\nbutton New session\nlist Sessions\n  row api-server, project\n[mac]   row Fix flaky parser test\n[egui] splitter Resize sidebar\n";
        let lines = parse(text).unwrap();
        assert_eq!(lines.len(), 5);
        assert_eq!(lines[3].depth, 1);
        assert_eq!(lines[3].only, Some(Platform::Mac));
        assert_eq!(
            for_platform(&lines, Platform::Egui),
            "button New session\nlist Sessions\n  row api-server, project\nsplitter Resize sidebar"
        );
        assert_eq!(
            for_platform(&lines, Platform::Mac),
            "button New session\nlist Sessions\n  row api-server, project\n  row Fix flaky parser test"
        );
        for bad in [
            "Button New session",
            "button",
            "button  New",
            " button New",
            "button A\n    row B",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }
}
