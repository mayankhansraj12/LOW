//! A compiled Windows resource file (`.res`), written by hand: the version information
//! Explorer's Details tab and Task Manager show for `low-app.exe`, and its icon.
//!
//! The MSVC linker takes a `.res` among its inputs and builds the `.rsrc` section from it,
//! so no resource compiler (`rc.exe`) and no build dependency is needed. The file is a run
//! of entries, each a header and its data, both padded to 4 bytes:
//!
//! - an empty entry first (type 0, name 0, no data): it is how the linker knows the file;
//! - with an `.ico`, one `RT_ICON` per image (names 1, 2, ...), the image bytes unchanged,
//!   and one `RT_GROUP_ICON` (name 1) listing them, which Explorer uses for the program;
//! - one `RT_VERSION` (name 1): a `VS_VERSIONINFO` tree with the fixed version numbers and
//!   the strings under language 0409 (US English), code page 1200 (UTF-16).
//!
//! Every number is little-endian and every string UTF-16, as Windows reads them.

/// Resource types.
pub const RT_ICON: u16 = 3;
pub const RT_GROUP_ICON: u16 = 14;
pub const RT_VERSION: u16 = 16;

/// US English, and the version strings' code page (UTF-16).
pub const LANGUAGE: u16 = 0x0409;
const CODE_PAGE: u16 = 1200;

/// The memory flags `rc.exe` gives each type: moveable and discardable, and pure for the
/// group and the version.
const ICON_FLAGS: u16 = 0x1010;
const GROUP_FLAGS: u16 = 0x1030;
const VERSION_FLAGS: u16 = 0x0030;

/// The bytes of an `.ico`'s ICONDIR header and of each ICONDIRENTRY, and of a group's
/// GRPICONDIRENTRY.
const ICO_HEADER: usize = 6;
const ICO_ENTRY: usize = 16;
const GROUP_ENTRY: usize = 14;

/// One image of an `.ico`, as its directory describes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// 0 means 256.
    pub width: u8,
    pub height: u8,
    pub colours: u8,
    pub planes: u16,
    pub bits: u16,
    /// A bitmap without its file header, or a PNG: what an `RT_ICON` holds.
    pub data: Vec<u8>,
}

/// The resource file for `low-app.exe` at `version` (Cargo's `1.2.3`, or `1.2.3-beta.1`),
/// with the icon from `ico` if there is one, and the warnings worth showing. A broken
/// `.ico` leaves the icon out; it never stops the version going in.
pub fn low_app(version: &str, ico: Option<&[u8]>) -> (Vec<u8>, Vec<String>) {
    let mut warnings = Vec::new();
    let numbers = numbers(version).unwrap_or_else(|| {
        warnings.push(format!(
            "version {version:?} is not x.y.z; 0.0.0.0 is written"
        ));
        [0; 4]
    });
    let images = match ico.map(images) {
        Some(Ok(images)) => images,
        Some(Err(e)) => {
            warnings.push(format!("the icon is left out: {e}"));
            Vec::new()
        }
        None => Vec::new(),
    };
    let strings = [
        ("CompanyName", "The LOW contributors"),
        ("FileDescription", "LOW"),
        ("FileVersion", version),
        ("InternalName", "low-app"),
        ("LegalCopyright", "The LOW contributors, MIT or Apache-2.0"),
        ("OriginalFilename", "low-app.exe"),
        ("ProductName", "LOW"),
        ("ProductVersion", version),
    ];
    (res(numbers, &strings, &images), warnings)
}

/// `1.2.3` and `1.2.3-pre+build` as the four numbers Windows keeps: `1.2.3.0`.
pub fn numbers(version: &str) -> Option<[u16; 4]> {
    let core = version.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let mut out = [0u16; 4];
    for n in out.iter_mut().take(3) {
        *n = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// The images of an `.ico`, checked against the file's length.
pub fn images(ico: &[u8]) -> Result<Vec<Image>, String> {
    if ico.len() < ICO_HEADER || u16_at(ico, 0) != 0 || u16_at(ico, 2) != 1 {
        return Err("not an .ico file".into());
    }
    let count = usize::from(u16_at(ico, 4));
    if count == 0 {
        return Err("the .ico has no images".into());
    }
    if ico.len() < ICO_HEADER + ICO_ENTRY * count {
        return Err("the .ico's directory is cut short".into());
    }
    (0..count)
        .map(|i| {
            let e = ICO_HEADER + ICO_ENTRY * i;
            let len = u32_at(ico, e + 8) as usize;
            let offset = u32_at(ico, e + 12) as usize;
            let data = offset
                .checked_add(len)
                .and_then(|end| ico.get(offset..end))
                .filter(|d| !d.is_empty())
                .ok_or_else(|| format!("image {} lies outside the .ico", i + 1))?;
            Ok(Image {
                width: ico[e],
                height: ico[e + 1],
                colours: ico[e + 2],
                planes: u16_at(ico, e + 4),
                bits: u16_at(ico, e + 6),
                data: data.to_vec(),
            })
        })
        .collect()
}

/// The whole file: the empty entry, the icons and their group, then the version.
pub fn res(numbers: [u16; 4], strings: &[(&str, &str)], images: &[Image]) -> Vec<u8> {
    let mut out = Vec::new();
    entry(&mut out, 0, 0, 0, 0, &[]);
    for (n, image) in images.iter().enumerate() {
        entry(&mut out, RT_ICON, id(n), ICON_FLAGS, LANGUAGE, &image.data);
    }
    if !images.is_empty() {
        entry(
            &mut out,
            RT_GROUP_ICON,
            1,
            GROUP_FLAGS,
            LANGUAGE,
            &group(images),
        );
    }
    let version = version_info(numbers, strings);
    entry(&mut out, RT_VERSION, 1, VERSION_FLAGS, LANGUAGE, &version);
    out
}

/// The name of the `n`th icon image, counting from 1.
fn id(n: usize) -> u16 {
    u16::try_from(n + 1).expect("an .ico holds fewer than 65536 images")
}

/// One RESOURCEHEADER and its data. Type and name are numbers (0xFFFF then the number),
/// so the header is always 32 bytes and stays aligned.
fn entry(out: &mut Vec<u8>, kind: u16, name: u16, flags: u16, language: u16, data: &[u8]) {
    let size = u32::try_from(data.len()).expect("a resource under 4 GB");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes()); // the header's own size
    out.extend_from_slice(&[0xff, 0xff]);
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&[0xff, 0xff]);
    out.extend_from_slice(&name.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // data version
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&language.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // version
    out.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    out.extend_from_slice(data);
    pad(out);
}

/// A GRPICONDIR: the `.ico`'s directory, with each image's offset replaced by its name.
fn group(images: &[Image]) -> Vec<u8> {
    let count = u16::try_from(images.len()).expect("fewer than 65536 images");
    let mut out = Vec::with_capacity(ICO_HEADER + GROUP_ENTRY * images.len());
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // 1: icons
    out.extend_from_slice(&count.to_le_bytes());
    for (n, image) in images.iter().enumerate() {
        out.extend_from_slice(&[image.width, image.height, image.colours, 0]);
        out.extend_from_slice(&image.planes.to_le_bytes());
        out.extend_from_slice(&image.bits.to_le_bytes());
        out.extend_from_slice(&(image.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&id(n).to_le_bytes());
    }
    out
}

/// The VS_VERSIONINFO tree: the fixed numbers, then the strings and the one translation.
fn version_info(numbers: [u16; 4], strings: &[(&str, &str)]) -> Vec<u8> {
    let [a, b, c, d] = numbers.map(u32::from);
    let (high, low) = ((a << 16) | b, (c << 16) | d);
    let mut fixed = Vec::with_capacity(52);
    for word in [
        0xfeef_04bd, // the signature
        0x0001_0000, // the structure's version
        high,        // file version
        low,
        high, // product version
        low,
        0x3f,        // which flags are meaningful
        0,           // flags: not a debug, patched or pre-release build
        0x0004_0004, // VOS_NT_WINDOWS32
        1,           // VFT_APP
        0,           // subtype
        0,           // date
        0,
    ] {
        fixed.extend_from_slice(&u32::to_le_bytes(word));
    }
    let table = strings
        .iter()
        .map(|(key, value)| {
            let text = utf16(value);
            // A text value's length is in characters, its terminator included.
            node(key, 1, &text, (text.len() / 2) as u16, &[])
        })
        .collect::<Vec<_>>();
    let language = format!("{LANGUAGE:04x}{CODE_PAGE:04x}").to_uppercase();
    let strings = node(
        "StringFileInfo",
        1,
        &[],
        0,
        &[node(&language, 1, &[], 0, &table)],
    );
    let translation = (u32::from(CODE_PAGE) << 16) | u32::from(LANGUAGE);
    let translation = translation.to_le_bytes();
    let vars = node(
        "VarFileInfo",
        1,
        &[],
        0,
        &[node("Translation", 0, &translation, 4, &[])],
    );
    node("VS_VERSION_INFO", 0, &fixed, 52, &[strings, vars])
}

/// One block of the version tree: its length, the value's length (`value_length`: bytes
/// for binary values, characters for text), its type (1 for text), its key, then the
/// value and the children, each starting on a 4-byte boundary. The length counts the
/// block without padding after its end; the parent pads before the next child.
fn node(key: &str, kind: u16, value: &[u8], value_length: u16, children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0, 0];
    out.extend_from_slice(&value_length.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&utf16(key));
    if !value.is_empty() {
        pad(&mut out);
        out.extend_from_slice(value);
    }
    for child in children {
        pad(&mut out);
        out.extend_from_slice(child);
    }
    let length = u16::try_from(out.len()).expect("a version block under 64 KB");
    out[..2].copy_from_slice(&length.to_le_bytes());
    out
}

/// `s` as UTF-16 with its terminating zero.
fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// Zeros up to the next multiple of 4.
fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
