//! `tests/fixtures/ui/a11y-names.txt` holds the accessible names of ui-spec.md 8.3, one
//! per line, each once, in the order the table first gives them. Both apps' name constants
//! are checked against it (12.3); this checks it against the specification.

const SPEC: &str = include_str!("../../../docs/design/ui-spec.md");
const FIXTURE: &str = include_str!("../../../tests/fixtures/ui/a11y-names.txt");

/// The Name column of the first table of 8.3. A cell lists several names split by "; "; a
/// part without braces may list more split by ", " (the view switch's radios, the
/// inspector's tabs).
fn names_in_the_spec() -> Vec<String> {
    let start = SPEC.find("### 8.3 Screen readers").expect("section 8.3");
    let table = SPEC[start..]
        .find("| Element |")
        .expect("the table of names");
    let mut names = Vec::new();
    for line in SPEC[start + table..].lines() {
        if !line.starts_with('|') {
            break;
        }
        let cells: Vec<&str> = line
            .trim()
            .trim_matches('|')
            .split('|')
            .map(str::trim)
            .collect();
        if line.starts_with("|---") || cells[0] == "Element" {
            continue;
        }
        for part in cells[2].split("; ") {
            let parts: Vec<&str> = if part.contains('{') {
                vec![part]
            } else {
                part.split(", ").collect()
            };
            for name in parts {
                if !names.iter().any(|n| n == name) {
                    names.push(name.to_string());
                }
            }
        }
    }
    names
}

#[test]
fn the_fixture_lists_the_names_of_section_8_3_once_each() {
    let lines: Vec<&str> = FIXTURE.lines().collect();
    assert!(!lines.is_empty());
    for (i, line) in lines.iter().enumerate() {
        assert!(
            !line.trim().is_empty() && line.trim() == *line,
            "line {}",
            i + 1
        );
        assert!(!lines[..i].contains(line), "`{line}` is listed twice");
    }
    assert_eq!(lines, names_in_the_spec());
}
