//! The Windows resource file `build.rs` links into `low-app.exe` (`build/winres.rs`), read
//! back byte by byte. It runs on any system; only a Windows build shows the linker taking
//! it. Run with `cargo test -p low-app --no-default-features --test winres`.

#[path = "../build/winres.rs"]
mod winres;

use winres::{LANGUAGE, RT_GROUP_ICON, RT_ICON, RT_VERSION};

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// One entry of a `.res` file, as the linker reads it.
#[derive(Debug)]
struct Entry {
    /// Where its header starts.
    at: usize,
    kind: u16,
    name: u16,
    flags: u16,
    language: u16,
    data: Vec<u8>,
}

/// Every entry, checking the layout on the way: numbered type and name, a 32-byte header,
/// each header and its data on a 4-byte boundary, and nothing after the last one.
fn entries(res: &[u8]) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < res.len() {
        assert_eq!(at % 4, 0, "entry {} at {at} is aligned", out.len());
        let size = u32_at(res, at) as usize;
        let header = u32_at(res, at + 4) as usize;
        assert_eq!(header, 32, "a header with numbered type and name");
        assert_eq!(u16_at(res, at + 8), 0xffff, "the type is a number");
        assert_eq!(u16_at(res, at + 12), 0xffff, "the name is a number");
        assert_eq!(u32_at(res, at + 16), 0, "data version");
        let data = at + header;
        assert!(data + size <= res.len(), "entry {} fits", out.len());
        out.push(Entry {
            at,
            kind: u16_at(res, at + 10),
            name: u16_at(res, at + 14),
            flags: u16_at(res, at + 20),
            language: u16_at(res, at + 22),
            data: res[data..data + size].to_vec(),
        });
        let end = (data + size).next_multiple_of(4);
        assert!(
            res[data + size..end].iter().all(|&b| b == 0),
            "zero padding"
        );
        at = end;
    }
    assert_eq!(at, res.len(), "nothing after the last entry");
    out
}

/// The empty entry the linker recognises a `.res` by.
const EMPTY: [u8; 32] = [
    0, 0, 0, 0, 32, 0, 0, 0, 0xff, 0xff, 0, 0, 0xff, 0xff, 0, 0, //
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// A block of the version tree.
#[derive(Debug)]
struct Block {
    key: String,
    kind: u16,
    value_length: u16,
    value: Vec<u8>,
    children: Vec<Block>,
}

impl Block {
    fn child(&self, key: &str) -> &Block {
        self.children
            .iter()
            .find(|c| c.key == key)
            .unwrap_or_else(|| panic!("{} has {key}", self.key))
    }

    fn text(&self) -> String {
        assert_eq!(self.kind, 1, "{} is text", self.key);
        let units: Vec<u16> = self.value.chunks(2).map(|c| u16_at(c, 0)).collect();
        assert_eq!(units.len(), usize::from(self.value_length), "{}", self.key);
        assert_eq!(units.last(), Some(&0), "{} ends in a zero", self.key);
        String::from_utf16(&units[..units.len() - 1]).unwrap()
    }
}

/// The block at the start of `b`, whose first two bytes give its length.
fn block(b: &[u8]) -> Block {
    let length = usize::from(u16_at(b, 0));
    assert!(length <= b.len(), "the block fits its parent");
    let b = &b[..length];
    let value_length = u16_at(b, 2);
    let kind = u16_at(b, 4);
    assert!(kind <= 1, "type 0 or 1");
    let mut at = 6;
    let mut units = Vec::new();
    loop {
        let unit = u16_at(b, at);
        at += 2;
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    let key = String::from_utf16(&units).unwrap();
    at = at.next_multiple_of(4);
    // A text value's length is in characters, a binary one's in bytes.
    let bytes = usize::from(value_length) * if kind == 1 { 2 } else { 1 };
    let value = b[at..at + bytes].to_vec();
    at += bytes;
    let mut children = Vec::new();
    while at.next_multiple_of(4) < length {
        at = at.next_multiple_of(4);
        let child = block(&b[at..]);
        at += usize::from(u16_at(b, at));
        children.push(child);
    }
    assert_eq!(at, length, "{key}: the children fill the block");
    Block {
        key,
        kind,
        value_length,
        value,
        children,
    }
}

/// The version entry of a resource file, as a tree.
fn version(res: &[u8]) -> Block {
    let entries = entries(res);
    let version: Vec<&Entry> = entries.iter().filter(|e| e.kind == RT_VERSION).collect();
    assert_eq!(version.len(), 1, "one version entry");
    let e = version[0];
    assert_eq!((e.name, e.language, e.flags), (1, LANGUAGE, 0x0030));
    let root = block(&e.data);
    assert_eq!(
        usize::from(u16_at(&e.data, 0)),
        e.data.len(),
        "the root fills the entry"
    );
    root
}

/// An `.ico` of `(side, payload)` images, laid out as `cargo xtask icon` writes them.
fn ico(images: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0];
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len();
    for (side, payload) in images {
        out.extend_from_slice(&[*side, *side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += payload.len();
    }
    for (_, payload) in images {
        out.extend_from_slice(payload);
    }
    out
}

/// Three images of odd lengths, so the padding shows: 16, 32 and 256 px (written as 0).
fn three() -> Vec<(u8, Vec<u8>)> {
    vec![
        (16, vec![0x11; 41]),
        (32, vec![0x22; 102]),
        (0, vec![0x33; 7]),
    ]
}

#[test]
fn the_file_starts_with_the_empty_entry_and_every_entry_is_aligned() {
    for icon in [None, Some(ico(&three()))] {
        let (res, warnings) = winres::low_app("0.1.0", icon.as_deref());
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(res[..32], EMPTY, "the empty entry first");
        assert_eq!(res.len() % 4, 0);
        let entries = entries(&res);
        assert_eq!((entries[0].kind, entries[0].name), (0, 0));
        assert!(entries[0].data.is_empty());
        assert!(entries.iter().all(|e| e.at % 4 == 0));
    }
}

#[test]
fn the_version_entry_holds_0_1_0_0_and_the_strings() {
    let root = version(&winres::low_app("0.1.0", None).0);
    assert_eq!(
        (root.key.as_str(), root.kind, root.value_length),
        ("VS_VERSION_INFO", 0, 52)
    );
    let fixed = &root.value;
    assert_eq!(u32_at(fixed, 0), 0xfeef_04bd, "the signature");
    assert_eq!(u32_at(fixed, 4), 0x0001_0000);
    // File version, then product version: 0.1 and 0.0.
    for at in [8, 16] {
        assert_eq!((u32_at(fixed, at), u32_at(fixed, at + 4)), (0x0000_0001, 0));
    }
    assert_eq!(
        (u32_at(fixed, 24), u32_at(fixed, 28)),
        (0x3f, 0),
        "flags: none set"
    );
    assert_eq!(u32_at(fixed, 32), 0x0004_0004, "VOS_NT_WINDOWS32");
    assert_eq!(u32_at(fixed, 36), 1, "VFT_APP");

    let table = root.child("StringFileInfo").child("040904B0");
    let strings: Vec<(&str, String)> = table
        .children
        .iter()
        .map(|s| (s.key.as_str(), s.text()))
        .collect();
    for (key, value) in [
        ("FileDescription", "LOW"),
        ("FileVersion", "0.1.0"),
        ("OriginalFilename", "low-app.exe"),
        ("ProductName", "LOW"),
        ("ProductVersion", "0.1.0"),
        ("CompanyName", "The LOW contributors"),
    ] {
        assert!(
            strings.contains(&(key, value.to_string())),
            "{key} = {value} in {strings:?}"
        );
    }

    let translation = root.child("VarFileInfo").child("Translation");
    assert_eq!((translation.kind, translation.value_length), (0, 4));
    assert_eq!(
        (u16_at(&translation.value, 0), u16_at(&translation.value, 2)),
        (0x0409, 1200),
        "US English, UTF-16"
    );
}

#[test]
fn versions_become_four_numbers() {
    assert_eq!(winres::numbers("0.1.0"), Some([0, 1, 0, 0]));
    assert_eq!(
        winres::numbers("1.20.300-beta.4+build.5"),
        Some([1, 20, 300, 0])
    );
    assert_eq!(winres::numbers("1.2"), None);
    assert_eq!(winres::numbers("1.2.3.4"), None);
    assert_eq!(
        winres::numbers("1.2.70000"),
        None,
        "each number fits 16 bits"
    );
    // The package's own version is one of them.
    assert!(winres::numbers(env!("CARGO_PKG_VERSION")).is_some());

    let root = version(&winres::low_app("2.3.4-rc.1", None).0);
    assert_eq!(
        (u32_at(&root.value, 8), u32_at(&root.value, 12)),
        (0x0002_0003, 0x0004_0000)
    );
    let table = root.child("StringFileInfo").child("040904B0");
    assert_eq!(table.child("ProductVersion").text(), "2.3.4-rc.1");
}

#[test]
fn an_ico_of_three_images_gives_three_icons_and_a_group_listing_them() {
    let images = three();
    let (res, warnings) = winres::low_app("0.1.0", Some(&ico(&images)));
    assert!(warnings.is_empty(), "{warnings:?}");
    let entries = entries(&res);
    let icons: Vec<&Entry> = entries.iter().filter(|e| e.kind == RT_ICON).collect();
    assert_eq!(icons.len(), 3);
    for (n, (icon, (_, payload))) in icons.iter().zip(&images).enumerate() {
        assert_eq!(icon.name as usize, n + 1, "icons are named 1, 2, 3");
        assert_eq!((icon.language, icon.flags), (LANGUAGE, 0x1010));
        assert_eq!(&icon.data, payload, "the image bytes unchanged");
    }

    let groups: Vec<&Entry> = entries.iter().filter(|e| e.kind == RT_GROUP_ICON).collect();
    assert_eq!(groups.len(), 1, "one group");
    let g = &groups[0];
    assert_eq!((g.name, g.language, g.flags), (1, LANGUAGE, 0x1030));
    let d = &g.data;
    assert_eq!(d.len(), 6 + 14 * 3);
    assert_eq!((u16_at(d, 0), u16_at(d, 2), u16_at(d, 4)), (0, 1, 3));
    for (n, (side, payload)) in images.iter().enumerate() {
        let e = &d[6 + 14 * n..];
        assert_eq!(&e[..4], &[*side, *side, 0, 0], "image {}", n + 1);
        assert_eq!((u16_at(e, 4), u16_at(e, 6)), (1, 32), "planes and bits");
        assert_eq!(u32_at(e, 8) as usize, payload.len(), "its length");
        assert_eq!(usize::from(u16_at(e, 12)), n + 1, "its icon's name");
    }
    // The version is still there, after the icons.
    assert_eq!(entries.last().unwrap().kind, RT_VERSION);
}

#[test]
fn no_icon_gives_the_version_alone() {
    let (res, warnings) = winres::low_app("0.1.0", None);
    assert!(warnings.is_empty(), "{warnings:?}");
    let kinds: Vec<u16> = entries(&res).iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [0, RT_VERSION]);
}

#[test]
fn a_broken_ico_gives_the_version_alone_and_a_warning() {
    let good = ico(&three());
    let mut cursor = good.clone();
    cursor[2] = 2;
    let mut past_end = good.clone();
    past_end[6 + 16 * 2 + 12] = 0xff; // the last image's offset
    let mut empty = good.clone();
    empty[4] = 0;
    let broken: [(&str, Vec<u8>); 6] = [
        ("nothing", Vec::new()),
        ("a PNG", b"\x89PNG\r\n\x1a\n".to_vec()),
        ("a cursor", cursor),
        ("no images", empty[..6].to_vec()),
        ("a cut directory", good[..6 + 16].to_vec()),
        ("an image past the end", past_end),
    ];
    for (what, bytes) in broken {
        let (res, warnings) = winres::low_app("0.1.0", Some(&bytes));
        assert_eq!(warnings.len(), 1, "{what}: {warnings:?}");
        assert!(warnings[0].starts_with("the icon is left out"), "{what}");
        let kinds: Vec<u16> = entries(&res).iter().map(|e| e.kind).collect();
        assert_eq!(kinds, [0, RT_VERSION], "{what}");
        version(&res);
    }
}

#[test]
fn a_version_cargo_would_not_give_still_writes_the_strings() {
    let (res, warnings) = winres::low_app("next", None);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let root = version(&res);
    assert_eq!((u32_at(&root.value, 8), u32_at(&root.value, 12)), (0, 0));
    let table = root.child("StringFileInfo").child("040904B0");
    assert_eq!(table.child("FileVersion").text(), "next");
}
