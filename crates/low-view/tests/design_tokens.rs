//! The checked-in `Tokens.generated.swift` and `mockups/tokens.css` are exactly what
//! `examples/design_tokens.rs` writes from `tokens.toml`.

#[allow(dead_code)]
#[path = "../examples/design_tokens.rs"]
mod design_tokens;

use design_tokens::{COMMAND, CSS_PATH, SWIFT_PATH, css, swift};
use low_view::Tokens;
use std::path::PathBuf;

fn checked_in(path: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path);
    // A checkout may turn line ends into CRLF; the generator writes LF.
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace("\r\n", "\n")
}

#[test]
fn generated_files_equal_the_generators_output() {
    let tokens = Tokens::get();
    for (path, want) in [(SWIFT_PATH, swift(tokens)), (CSS_PATH, css(tokens))] {
        let have = checked_in(path);
        if have != want {
            let line = have
                .lines()
                .zip(want.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(have.lines().count().min(want.lines().count()));
            panic!(
                "{path} differs from the generator's output from line {}: run `{COMMAND}`",
                line + 1
            );
        }
    }
}

#[test]
fn the_swift_file_holds_every_plain_token() {
    let swift = swift(Tokens::get());
    let t = Tokens::get();
    let tables = [
        ("Space", t.space.entries()),
        ("Radius", t.radius.entries()),
        ("Stroke", t.stroke.entries()),
        ("Layout", t.layout.entries()),
        ("Limits", t.limits.entries()),
        ("Motion", t.motion.entries()),
        ("LowMemory", t.low_memory.entries()),
    ];
    for (table, entries) in tables {
        let start = swift
            .find(&format!("public enum {table} {{"))
            .unwrap_or_else(|| panic!("no Tokens.{table}"));
        let body = &swift[start..start + swift[start..].find("\n    }\n").unwrap()];
        for (key, _) in entries {
            let camel: String = key
                .split('_')
                .enumerate()
                .map(|(i, p)| {
                    if i == 0 {
                        p.to_string()
                    } else {
                        p[..1].to_uppercase() + &p[1..]
                    }
                })
                .collect();
            assert!(
                body.contains(&format!("public static let {camel}:")),
                "Tokens.{table}.{camel} is missing"
            );
        }
    }
    for name in ["sidebarDefault", "baseMs", "sp8", "md"] {
        assert!(
            swift.contains(&format!("public static let {name}:")),
            "{name}"
        );
    }
    assert!(swift.contains("public static let comfortable = SizeSet(control: 28,"));
    assert!(swift.contains("\"search\": IconPaths(sf: \"magnifyingglass\","));
    assert!(swift.contains("public static let builtin: [String: Palette] = ["));
    assert!(swift.contains("\"low-dark\": builtinLowDark,"));
}
