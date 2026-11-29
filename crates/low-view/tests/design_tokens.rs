//! The checked-in `Tokens.generated.swift` and `mockups/tokens.css` are exactly what
//! `examples/design_tokens.rs` writes from `tokens.toml`, and the brand's files
//! (`[icons.logo]`, `Brand.generated.swift`, `logo-dots.json`) what it writes from
//! `brand/mark.toml`. The dot maps keep to the vector, and the icon's pieces to its grid.

#[allow(dead_code)]
#[path = "../examples/design_tokens.rs"]
mod design_tokens;

use design_tokens::{
    BRAND_COMMAND, COMMAND, CSS_PATH, MOTION_COMMAND, SWIFT_PATH, brand_files, css, logo_block,
    motion_files, swift,
};
use low_view::Tokens;
use low_view::brand::{DotMap, MARK};
use low_view::tokens::{ICON_GRID, Segment};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn checked_in(path: &str) -> String {
    let path = root().join(path);
    // A checkout may turn line ends into CRLF; the generator writes LF.
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace("\r\n", "\n")
}

fn same(path: &str, want: &str, command: &str) {
    let have = checked_in(path);
    if have != want {
        let line = have
            .lines()
            .zip(want.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(have.lines().count().min(want.lines().count()));
        panic!(
            "{path} differs from the generator's output from line {}: run `{command}`",
            line + 1
        );
    }
}

#[test]
fn generated_files_equal_the_generators_output() {
    let tokens = Tokens::get();
    for (path, want) in [(SWIFT_PATH, swift(tokens)), (CSS_PATH, css(tokens))] {
        same(path, &want, COMMAND);
    }
}

#[test]
fn the_motion_vectors_equal_the_generators_output() {
    for (path, want) in motion_files() {
        same(path, &want, MOTION_COMMAND);
    }
}

#[test]
fn the_brand_files_equal_the_generators_output() {
    for (path, want) in brand_files(&root(), &MARK) {
        same(path, &want, BRAND_COMMAND);
    }
    // The built-in token file is the checked-in one, so the apps draw this logo.
    assert!(
        low_view::tokens::SOURCE
            .replace("\r\n", "\n")
            .contains(&logo_block(&MARK))
    );
}

/// Every lit dot's centre is inside the mark grown by `tolerance` of the pitch, and every
/// dark dot's outside the mark shrunk by as much.
#[test]
fn the_dot_maps_keep_to_the_vector() {
    let shape = MARK.shape();
    let fixture: serde_json::Value =
        serde_json::from_str(&checked_in("tests/fixtures/ui/logo-dots.json")).unwrap();
    let tolerance = fixture["tolerance"].as_f64().unwrap() as f32;
    for (name, map) in [("1x", DotMap::one()), ("2x", DotMap::two())] {
        let slack = tolerance * map.pitch(&MARK);
        let mut wrong = Vec::new();
        for row in 0..map.rows {
            for col in 0..map.cols {
                let [x, y] = map.centre(&MARK, col, row);
                let d = shape.distance(x, y);
                let lit = map.is_lit(col, row);
                if (lit && d > slack) || (!lit && d < -slack) {
                    wrong.push(format!(
                        "({col}, {row}) lit {lit}, distance {:.2} dots",
                        d / map.pitch(&MARK)
                    ));
                }
            }
        }
        assert!(wrong.is_empty(), "{name}: {}", wrong.join("; "));
        assert_eq!(fixture[name]["count"], map.count(), "{name}");
    }
}

/// `[icons.logo]`: only fills, each convex (the icon test of tokens.rs checks that too) and
/// inside the 16 grid; together they draw the hinted mark of `mark.toml`.
#[test]
fn the_logo_icon_is_the_hinted_mark_in_convex_pieces() {
    let logo = Tokens::get().icon("logo").expect("[icons.logo]");
    assert!(logo.sf.is_none() && logo.stroke.is_none());
    let g = MARK.grid16;
    let pieces: Vec<Vec<[f32; 2]>> = logo
        .fill_paths
        .iter()
        .map(|sub| {
            assert!(sub.closed);
            std::iter::once(sub.start)
                .chain(sub.segments.iter().map(|s| match *s {
                    Segment::Line(p) => p,
                    Segment::Cubic(..) => panic!("the logo's pieces are polygons"),
                }))
                .collect()
        })
        .collect();
    for p in pieces.iter().flatten() {
        assert!((0.0..=ICON_GRID).contains(&p[0]) && (0.0..=ICON_GRID).contains(&p[1]));
    }
    let inside = |poly: &[[f32; 2]], x: f32, y: f32| {
        (0..poly.len()).all(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]) >= -1e-3
        })
    };
    for j in 0..64 {
        for i in 0..64 {
            let (x, y) = ((i as f32 + 0.5) / 4.0, (j as f32 + 0.5) / 4.0);
            let d = g.distance(x, y);
            if d.abs() > 0.1 {
                let covered = pieces.iter().any(|p| inside(p, x, y));
                assert_eq!(covered, d < 0.0, "({x}, {y})");
            }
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
