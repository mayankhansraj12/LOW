//! What a Mach-O file says about itself: its architectures, the oldest macOS each slice
//! runs on, and the SDK it was linked against (`LC_BUILD_VERSION`, or the older
//! `LC_VERSION_MIN_MACOSX`).
//!
//! The bundle needs the SDK version because SwiftPM's `swiftbuild` backend links without
//! `SDKROOT`, so the linker records the deployment target (14.0) as the SDK. AppKit and
//! SwiftUI switch some behaviour on the SDK an app was linked against, so the bundle puts
//! the real one back (see `mac::fix_sdk_version`).

use std::fmt;

const FAT_MAGIC: u32 = 0xcafe_babe;
const FAT_MAGIC_64: u32 = 0xcafe_babf;
const MH_MAGIC: u32 = 0xfeed_face;
const MH_MAGIC_64: u32 = 0xfeed_facf;
const LC_VERSION_MIN_MACOSX: u32 = 0x24;
const LC_BUILD_VERSION: u32 = 0x32;
const PLATFORM_MACOS: u32 = 1;
const CPU_TYPE_X86_64: u32 = 0x0100_0007;
const CPU_TYPE_ARM64: u32 = 0x0100_000c;

/// A version as Mach-O stores it: `major << 16 | minor << 8 | patch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32);

impl Version {
    /// `14`, `14.0` or `14.0.1`.
    pub fn parse(s: &str) -> Option<Version> {
        let mut parts = s.trim().split('.');
        let major: u32 = parts.next()?.parse().ok()?;
        let minor: u32 = parts.next().map_or(Some(0), |p| p.parse().ok())?;
        let patch: u32 = parts.next().map_or(Some(0), |p| p.parse().ok())?;
        if parts.next().is_some() || major > 0xffff || minor > 0xff || patch > 0xff {
            return None;
        }
        Some(Version((major << 16) | (minor << 8) | patch))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (major, minor, patch) = (self.0 >> 16, (self.0 >> 8) & 0xff, self.0 & 0xff);
        if patch == 0 {
            write!(f, "{major}.{minor}")
        } else {
            write!(f, "{major}.{minor}.{patch}")
        }
    }
}

/// One architecture of a (possibly universal) binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slice {
    /// `arm64`, `x86_64`, or the CPU type in hex.
    pub arch: String,
    /// The macOS build version, if the slice has one.
    pub min_os: Option<Version>,
    pub sdk: Option<Version>,
}

/// Every slice of a Mach-O file, thin or universal.
pub fn slices(bytes: &[u8]) -> Result<Vec<Slice>, String> {
    match be32(bytes, 0)? {
        magic @ (FAT_MAGIC | FAT_MAGIC_64) => {
            let wide = magic == FAT_MAGIC_64;
            let count = be32(bytes, 4)? as usize;
            let entry = if wide { 32 } else { 20 };
            (0..count)
                .map(|i| {
                    let at = 8 + i * entry;
                    let (offset, size) = if wide {
                        (be64(bytes, at + 8)?, be64(bytes, at + 16)?)
                    } else {
                        (
                            u64::from(be32(bytes, at + 8)?),
                            u64::from(be32(bytes, at + 12)?),
                        )
                    };
                    let past_end = || "a slice past the end of the file".to_string();
                    let start = usize::try_from(offset).map_err(|_| past_end())?;
                    let end = offset.checked_add(size).ok_or_else(past_end)?;
                    let end = usize::try_from(end).map_err(|_| past_end())?;
                    thin(bytes.get(start..end).ok_or_else(past_end)?)
                })
                .collect()
        }
        _ => Ok(vec![thin(bytes)?]),
    }
}

fn thin(bytes: &[u8]) -> Result<Slice, String> {
    let header = match le32(bytes, 0)? {
        MH_MAGIC_64 => 32,
        MH_MAGIC => 28,
        _ => return Err("not a Mach-O file".into()),
    };
    let cpu = le32(bytes, 4)?;
    let count = le32(bytes, 16)?;
    let arch = match cpu {
        CPU_TYPE_ARM64 => "arm64".to_string(),
        CPU_TYPE_X86_64 => "x86_64".to_string(),
        other => format!("{other:#x}"),
    };
    let mut slice = Slice {
        arch,
        min_os: None,
        sdk: None,
    };
    let mut at = header;
    for _ in 0..count {
        let (cmd, size) = (le32(bytes, at)?, le32(bytes, at + 4)? as usize);
        if size < 8 {
            return Err("a load command shorter than its header".into());
        }
        match cmd {
            LC_BUILD_VERSION if le32(bytes, at + 8)? == PLATFORM_MACOS => {
                slice.min_os = Some(Version(le32(bytes, at + 12)?));
                slice.sdk = Some(Version(le32(bytes, at + 16)?));
            }
            LC_VERSION_MIN_MACOSX => {
                slice.min_os = Some(Version(le32(bytes, at + 8)?));
                slice.sdk = Some(Version(le32(bytes, at + 12)?));
            }
            _ => {}
        }
        at += size;
    }
    Ok(slice)
}

fn word(bytes: &[u8], at: usize) -> Result<[u8; 4], String> {
    bytes
        .get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| "the file ends inside a Mach-O header".to_string())
}

fn le32(bytes: &[u8], at: usize) -> Result<u32, String> {
    word(bytes, at).map(u32::from_le_bytes)
}

fn be32(bytes: &[u8], at: usize) -> Result<u32, String> {
    word(bytes, at).map(u32::from_be_bytes)
}

fn be64(bytes: &[u8], at: usize) -> Result<u64, String> {
    Ok((u64::from(be32(bytes, at)?) << 32) | u64::from(be32(bytes, at + 4)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 64-bit Mach-O header with the given load commands.
    fn macho(cpu: u32, commands: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        for word in [MH_MAGIC_64, cpu, 0, 2, commands.len() as u32, 0, 0, 0] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        for c in commands {
            out.extend_from_slice(c);
        }
        out
    }

    fn command(words: &[u32]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&words[0].to_le_bytes());
        out.extend_from_slice(&((words.len() as u32 + 1) * 4).to_le_bytes());
        for w in &words[1..] {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out
    }

    fn build_version(min_os: &str, sdk: &str) -> Vec<u8> {
        let v = |s| Version::parse(s).unwrap().0;
        command(&[LC_BUILD_VERSION, PLATFORM_MACOS, v(min_os), v(sdk), 0])
    }

    fn fat(slices: &[(u32, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&FAT_MAGIC.to_be_bytes());
        out.extend_from_slice(&(slices.len() as u32).to_be_bytes());
        let mut offset = 8 + 20 * slices.len() as u32;
        for (cpu, body) in slices {
            for word in [*cpu, 0, offset, body.len() as u32, 0] {
                out.extend_from_slice(&word.to_be_bytes());
            }
            offset += body.len() as u32;
        }
        for (_, body) in slices {
            out.extend_from_slice(body);
        }
        out
    }

    #[test]
    fn versions_parse_and_print_like_vtool() {
        assert_eq!(Version::parse("14.0"), Some(Version(0x000e_0000)));
        assert_eq!(
            Version::parse("27.2").map(|v| v.to_string()).as_deref(),
            Some("27.2")
        );
        assert_eq!(Version::parse("10.15.4").unwrap().to_string(), "10.15.4");
        assert_eq!(Version::parse("26").unwrap().to_string(), "26.0");
        assert!(Version::parse("14.0") < Version::parse("26.4"));
        for bad in ["", "x", "14.", "14.0.0.1", "14.256", "70000.0"] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_thin_binary_reports_its_build_version() {
        let other = command(&[0x19, 0, 0, 0]); // LC_SEGMENT_64-ish noise first
        let bin = macho(CPU_TYPE_ARM64, &[other, build_version("14.0", "14.0")]);
        let s = slices(&bin).unwrap();
        assert_eq!(
            s,
            vec![Slice {
                arch: "arm64".into(),
                min_os: Version::parse("14.0"),
                sdk: Version::parse("14.0"),
            }]
        );
    }

    #[test]
    fn a_universal_binary_reports_each_slice() {
        let arm = macho(CPU_TYPE_ARM64, &[build_version("14.0", "27.2")]);
        let old = command(&[
            LC_VERSION_MIN_MACOSX,
            Version::parse("10.12").unwrap().0,
            0x000f_0000,
        ]);
        let intel = macho(CPU_TYPE_X86_64, &[old]);
        let s = slices(&fat(&[(CPU_TYPE_X86_64, &intel), (CPU_TYPE_ARM64, &arm)])).unwrap();
        let summary: Vec<String> = s
            .iter()
            .map(|s| format!("{} {} {}", s.arch, s.min_os.unwrap(), s.sdk.unwrap()))
            .collect();
        assert_eq!(summary, ["x86_64 10.12 15.0", "arm64 14.0 27.2"]);
    }

    #[test]
    fn other_platforms_and_files_are_told_apart() {
        // An iOS build version (platform 2) is not a macOS one.
        let ios = command(&[LC_BUILD_VERSION, 2, 0x0011_0000, 0x0011_0000, 0]);
        let s = slices(&macho(0x0700_0000, &[ios])).unwrap();
        assert_eq!((s[0].arch.as_str(), s[0].min_os), ("0x7000000", None));
        assert!(slices(b"#!/bin/sh\n").unwrap_err().contains("not a Mach-O"));
        assert!(slices(&[0xcf, 0xfa]).is_err(), "too short");
        let mut cut = macho(CPU_TYPE_ARM64, &[build_version("14.0", "27.2")]);
        cut.truncate(40);
        assert!(slices(&cut).is_err(), "truncated load command");
        let mut bad_fat = fat(&[(CPU_TYPE_ARM64, &macho(CPU_TYPE_ARM64, &[]))]);
        bad_fat.truncate(30);
        assert!(slices(&bad_fat).is_err(), "a slice past the end");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reads_this_test_binary() {
        let me = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let s = slices(&me).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(
            s[0].arch,
            if cfg!(target_arch = "aarch64") {
                "arm64"
            } else {
                "x86_64"
            }
        );
        assert!(s[0].min_os.is_some() && s[0].sdk >= s[0].min_os, "{s:?}");
    }
}
