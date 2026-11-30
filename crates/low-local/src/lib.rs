//! Local model manager: everything needed to run GGUF models well on modest hardware.
//!
//! - [`hw`]: RAM, swap and the GPU budget the llama.cpp binary will actually see
//! - [`binary`]: find and probe `llama-server` (upstream or forks)

pub mod binary;
pub mod fit;
pub mod gguf;
pub mod hf;
pub mod hw;
pub mod load;
pub mod logparse;
pub mod server;
pub mod shape;

pub const MIB: u64 = 1024 * 1024;
pub const GIB: u64 = 1024 * MIB;

#[derive(Debug, thiserror::Error)]
pub enum LocalError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{what} timed out after {secs}s")]
    Timeout { what: String, secs: u64 },
    #[error("{0}")]
    Other(String),
}

/// Memory size in binary units, e.g. `16.0 GB` for 16 GiB (how RAM is usually quoted).
pub fn human_mem(bytes: u64) -> String {
    let g = bytes as f64 / GIB as f64;
    if g >= 1.0 {
        format!("{g:.1} GB")
    } else {
        format!("{:.0} MB", bytes as f64 / MIB as f64)
    }
}

/// Human-readable size, e.g. `5.6 GB` (decimal) for display.
pub fn human_bytes(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.0} MB", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.0} KB", b / 1e3)
    } else {
        format!("{bytes} B")
    }
}
