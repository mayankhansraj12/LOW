//! The programs inside a release archive: a `.tar.gz` (macOS, Linux) or a `.zip`
//! (Windows). Only the files asked for are taken; links and folders are skipped.

use anyhow::{Context, Result, anyhow};
use std::collections::HashMap;
use std::io::Read;

/// The most an unpacked archive may weigh, against a compressed bomb.
const MAX_UNPACKED: u64 = super::fetch::MAX_DOWNLOAD * 4;

/// The files of a `.tar.gz` named in `want`, by path.
pub fn untar_gz(archive: &[u8], want: &[String]) -> Result<HashMap<String, Vec<u8>>> {
    let mut tar = Vec::new();
    flate2::read::MultiGzDecoder::new(archive)
        .take(MAX_UNPACKED)
        .read_to_end(&mut tar)
        .context("the archive is not a .tar.gz")?;
    untar(&tar, want)
}

/// The regular files of a tar (ustar, pax or GNU) named in `want`, by path.
pub fn untar(tar: &[u8], want: &[String]) -> Result<HashMap<String, Vec<u8>>> {
    let bad = || anyhow!("the archive is not a valid tar");
    let mut out = HashMap::new();
    let mut at = 0usize;
    let mut long_name: Option<String> = None;
    while at + 512 <= tar.len() {
        let h = &tar[at..at + 512];
        if h.iter().all(|&b| b == 0) {
            break;
        }
        let size = octal(&h[124..136]).ok_or_else(bad)?;
        let kind = h[156];
        let body_at = at + 512;
        let body_end = body_at.checked_add(size).ok_or_else(bad)?;
        if body_end > tar.len() {
            return Err(bad());
        }
        let body = &tar[body_at..body_end];
        let mut name = cstr(&h[0..100]);
        if &h[257..262] == b"ustar" {
            let prefix = cstr(&h[345..500]);
            if !prefix.is_empty() {
                name = format!("{prefix}/{name}");
            }
        }
        match kind {
            // A pax header: its `path` names the next entry.
            b'x' => long_name = pax_path(body).or(long_name),
            // GNU's long name for the next entry.
            b'L' => long_name = Some(cstr(body)),
            b'0' | 0 | b'7' => {
                let name = long_name.take().unwrap_or(name);
                let name = name.strip_prefix("./").unwrap_or(&name).to_string();
                if want.contains(&name) {
                    out.insert(name, body.to_vec());
                }
            }
            _ => long_name = None,
        }
        at = body_at + size.div_ceil(512) * 512;
    }
    Ok(out)
}

fn cstr(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

fn octal(b: &[u8]) -> Option<usize> {
    let s = cstr(b);
    let s = s.trim_matches(|c: char| c == ' ' || c == '\0');
    if s.is_empty() {
        return Some(0);
    }
    usize::from_str_radix(s, 8).ok()
}

/// `path` from pax records (`<len> path=<value>\n`).
fn pax_path(body: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    text.lines().find_map(|rec| {
        let (_, kv) = rec.split_once(' ')?;
        kv.strip_prefix("path=").map(str::to_string)
    })
}

/// The files of a `.zip` named in `want`, by path.
pub fn unzip(archive: &[u8], want: &[String]) -> Result<HashMap<String, Vec<u8>>> {
    let mut zip =
        zip::ZipArchive::new(std::io::Cursor::new(archive)).context("the archive is not a .zip")?;
    let mut out = HashMap::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).context("the archive is not a valid .zip")?;
        let Ok(name) = f.name().map(|n| n.replace('\\', "/")) else {
            continue;
        };
        if f.is_file() && want.contains(&name) {
            let mut bytes = Vec::new();
            f.by_ref()
                .take(MAX_UNPACKED)
                .read_to_end(&mut bytes)
                .context("the archive is not a valid .zip")?;
            out.insert(name, bytes);
        }
    }
    Ok(out)
}

/// Builders of release archives, for tests here and in other crates.
#[doc(hidden)]
pub mod testing {
    /// A tar of `files`, as `tar` writes one (ustar), with a pax header before each.
    pub fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
        fn header(name: &str, size: usize, kind: u8) -> [u8; 512] {
            let mut h = [0u8; 512];
            h[..name.len()].copy_from_slice(name.as_bytes());
            h[100..107].copy_from_slice(b"0000755");
            h[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
            h[156] = kind;
            h[257..263].copy_from_slice(b"ustar\0");
            h[263..265].copy_from_slice(b"00");
            h[148..156].copy_from_slice(b"        ");
            let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
            h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
            h
        }
        let mut out = Vec::new();
        for (name, body) in files {
            let pax = "30 mtime=1700000000.123456789\n";
            out.extend_from_slice(&header("PaxHeader/x", pax.len(), b'x'));
            out.extend_from_slice(pax.as_bytes());
            out.resize(out.len().div_ceil(512) * 512, 0);
            out.extend_from_slice(&header(name, body.len(), b'0'));
            out.extend_from_slice(body);
            out.resize(out.len().div_ceil(512) * 512, 0);
        }
        out.extend_from_slice(&[0u8; 1024]);
        out
    }

    /// `data`, gzipped.
    pub fn gz(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    /// A `.zip` of `files`.
    pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, body) in files {
            w.start_file(*name, opts).unwrap();
            w.write_all(body).unwrap();
        }
        w.finish().unwrap().into_inner()
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{gz, tar, zip};
    use super::*;

    #[test]
    fn a_tar_gz_gives_the_programs_it_is_asked_for() {
        let archive = gz(&tar(&[
            ("low-lite-v1-x/README.md", b"read me"),
            ("low-lite-v1-x/low", b"#!/bin/sh\necho low 1\n"),
        ]));
        let want = vec!["low-lite-v1-x/low".to_string()];
        let files = untar_gz(&archive, &want).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files["low-lite-v1-x/low"], b"#!/bin/sh\necho low 1\n");
        assert!(untar_gz(b"not gzip", &want).is_err());
        // A long name, as GNU tar writes it.
        let long = format!("{}/low", "d".repeat(120));
        let mut t = Vec::new();
        let mut h = [0u8; 512];
        h[..13].copy_from_slice(b"././@LongLink");
        h[124..135].copy_from_slice(format!("{:011o}", long.len()).as_bytes());
        h[156] = b'L';
        t.extend_from_slice(&h);
        t.extend_from_slice(long.as_bytes());
        t.resize(t.len().div_ceil(512) * 512, 0);
        t.extend_from_slice(&tar(&[("short", b"x")])[1024..]);
        let files = untar(&t, std::slice::from_ref(&long)).unwrap();
        assert_eq!(files[&long], b"x");
    }

    #[test]
    fn a_zip_gives_the_programs_it_is_asked_for() {
        let archive = zip(&[
            ("low-lite-v1-w/low.exe", b"MZ program"),
            ("low-lite-v1-w/README.md", b"read me"),
        ]);
        let want = vec!["low-lite-v1-w/low.exe".to_string()];
        let files = unzip(&archive, &want).unwrap();
        assert_eq!(files["low-lite-v1-w/low.exe"], b"MZ program");
        assert!(unzip(b"not a zip", &want).is_err());
    }
}
