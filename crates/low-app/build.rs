//! Embeds the version information and the icon in `low-app.exe`, on Windows with the MSVC
//! toolchain only: `build/winres.rs` writes a `.res` file and the linker takes it as an
//! input. Anywhere else this does nothing. A problem here is a warning, never a failed
//! build: the program works without its resources.
//!
//! `LOW_APP_ICO` names the `.ico` to embed (the release workflow makes it with
//! `cargo xtask icon`); without it only the version goes in.

#[path = "build/winres.rs"]
mod winres;

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build/winres.rs");
    println!("cargo:rerun-if-env-changed=LOW_APP_ICO");
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    // The target's, not the host's: a build script runs on the host.
    let windows_msvc =
        var("CARGO_CFG_TARGET_OS") == "windows" && var("CARGO_CFG_TARGET_ENV") == "msvc";
    // Without `native` there is no `low-app` program to put them in.
    let program = std::env::var_os("CARGO_FEATURE_NATIVE").is_some();
    if !windows_msvc || !program {
        return;
    }
    // Even a panic in the writer only costs the resources.
    let result = std::panic::catch_unwind(|| embed(&var("CARGO_PKG_VERSION")))
        .unwrap_or_else(|_| Err("the resource writer failed".into()));
    if let Err(e) = result {
        println!("cargo:warning=low-app.exe is built without its version and icon: {e}");
    }
}

fn embed(version: &str) -> Result<(), String> {
    let ico = match std::env::var_os("LOW_APP_ICO").filter(|p| !p.is_empty()) {
        Some(path) => {
            let path = PathBuf::from(path);
            println!("cargo:rerun-if-changed={}", path.display());
            match std::fs::read(&path) {
                Ok(bytes) => Some(bytes),
                Err(e) => {
                    println!(
                        "cargo:warning=the icon is left out: LOW_APP_ICO {}: {e}",
                        path.display()
                    );
                    None
                }
            }
        }
        None => None,
    };
    let (res, warnings) = winres::low_app(version, ico.as_deref());
    for warning in warnings {
        println!("cargo:warning={warning}");
    }
    let out = std::env::var_os("OUT_DIR").ok_or("no OUT_DIR")?;
    let path = PathBuf::from(out).join("low-app.res");
    std::fs::write(&path, res).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("cargo:rustc-link-arg-bin=low-app={}", path.display());
    Ok(())
}
