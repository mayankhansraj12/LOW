//! GGUF metadata reader (header, key/values, tensor infos). Never loads weights.
//!
//! Format: magic `GGUF`, `u32` version, `u64` tensor count, `u64` KV count, then KVs
//! (string key, `u32` type, value), then tensor infos (name, dims, `u32` type, `u64` offset),
//! then tensor data aligned to `general.alignment` (default 32).
//!
//! Metadata can be large (tokenizer arrays with hundreds of thousands of strings), so big
//! string arrays are walked and skipped, and unknown tensor types (custom quantisations in
//! forks) are tolerated: tensor sizes are derived from offsets, not type tables.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum GgufError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("not a GGUF file (bad magic)")]
    BadMagic,
    #[error("unsupported GGUF version {0}")]
    Version(u32),
    #[error("corrupt GGUF metadata: {0}")]
    Corrupt(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum GgufValue {
    UInt(u64),
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Array(Vec<GgufValue>),
    /// Large arrays are not kept in memory.
    SkippedArray {
        elem_type: u32,
        len: u64,
    },
}

impl GgufValue {
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            GgufValue::UInt(v) => Some(*v),
            GgufValue::Int(v) if *v >= 0 => Some(*v as u64),
            GgufValue::Float(f) if *f >= 0.0 && f.fract() == 0.0 => Some(*f as u64),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            GgufValue::UInt(v) => Some(*v as f64),
            GgufValue::Int(v) => Some(*v as f64),
            GgufValue::Float(f) => Some(*f),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            GgufValue::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            GgufValue::Bool(b) => Some(*b),
            GgufValue::UInt(v) => Some(*v != 0),
            GgufValue::Int(v) => Some(*v != 0),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&[GgufValue]> {
        match self {
            GgufValue::Array(v) => Some(v),
            _ => None,
        }
    }
    pub fn array_len(&self) -> Option<u64> {
        match self {
            GgufValue::Array(v) => Some(v.len() as u64),
            GgufValue::SkippedArray { len, .. } => Some(*len),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TensorInfo {
    pub name: String,
    pub dims: Vec<u64>,
    pub ggml_type: u32,
    /// Offset relative to the data section.
    pub offset: u64,
    /// Bytes in the file (from offsets), filled after reading all infos.
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct GgufMeta {
    pub version: u32,
    pub kv: BTreeMap<String, GgufValue>,
    pub tensors: Vec<TensorInfo>,
    pub data_offset: u64,
    pub file_size: u64,
}

impl GgufMeta {
    pub fn get(&self, key: &str) -> Option<&GgufValue> {
        self.kv.get(key)
    }
    pub fn u64(&self, key: &str) -> Option<u64> {
        self.get(key).and_then(GgufValue::as_u64)
    }
    pub fn str(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(GgufValue::as_str)
    }
    pub fn arch(&self) -> &str {
        self.str("general.architecture").unwrap_or("unknown")
    }
    /// Architecture-scoped key, e.g. `arch_key("block_count")` -> `qwen35.block_count`.
    pub fn arch_u64(&self, suffix: &str) -> Option<u64> {
        self.u64(&format!("{}.{suffix}", self.arch()))
    }
    pub fn arch_value(&self, suffix: &str) -> Option<&GgufValue> {
        self.get(&format!("{}.{suffix}", self.arch()))
    }
    pub fn tensor(&self, name: &str) -> Option<&TensorInfo> {
        self.tensors.iter().find(|t| t.name == name)
    }
    /// Total tensor bytes.
    pub fn weights_bytes(&self) -> u64 {
        self.tensors.iter().map(|t| t.size).sum()
    }
}

/// Arrays at most this long are kept (per-layer settings); longer ones are skipped.
const KEEP_ARRAY_MAX: u64 = 8192;
/// String arrays are kept only when short (tokenizer vocabularies are skipped).
const KEEP_STRING_ARRAY_MAX: u64 = 64;
const MAX_STRING: u64 = 64 * 1024 * 1024;

struct Reader<R> {
    r: R,
    pos: u64,
}

impl<R: Read + Seek> Reader<R> {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], GgufError> {
        let mut b = [0u8; N];
        self.r.read_exact(&mut b)?;
        self.pos += N as u64;
        Ok(b)
    }
    fn u32(&mut self) -> Result<u32, GgufError> {
        Ok(u32::from_le_bytes(self.bytes::<4>()?))
    }
    fn u64(&mut self) -> Result<u64, GgufError> {
        Ok(u64::from_le_bytes(self.bytes::<8>()?))
    }
    fn skip(&mut self, n: u64) -> Result<(), GgufError> {
        let n_i = i64::try_from(n).map_err(|_| GgufError::Corrupt("skip too large".into()))?;
        self.r.seek_relative(n_i)?;
        self.pos += n;
        Ok(())
    }
    fn string(&mut self) -> Result<String, GgufError> {
        let len = self.u64()?;
        if len > MAX_STRING {
            return Err(GgufError::Corrupt(format!("string of {len} bytes")));
        }
        let mut buf = vec![0u8; len as usize];
        self.r.read_exact(&mut buf)?;
        self.pos += len;
        Ok(String::from_utf8_lossy(&buf).into_owned())
    }
    fn skip_string(&mut self) -> Result<(), GgufError> {
        let len = self.u64()?;
        self.skip(len)
    }

    fn value(&mut self, ty: u32) -> Result<GgufValue, GgufError> {
        Ok(match ty {
            0 => GgufValue::UInt(self.bytes::<1>()?[0] as u64),
            1 => GgufValue::Int(self.bytes::<1>()?[0] as i8 as i64),
            2 => GgufValue::UInt(u16::from_le_bytes(self.bytes::<2>()?) as u64),
            3 => GgufValue::Int(i16::from_le_bytes(self.bytes::<2>()?) as i64),
            4 => GgufValue::UInt(self.u32()? as u64),
            5 => GgufValue::Int(i32::from_le_bytes(self.bytes::<4>()?) as i64),
            6 => GgufValue::Float(f32::from_le_bytes(self.bytes::<4>()?) as f64),
            7 => GgufValue::Bool(self.bytes::<1>()?[0] != 0),
            8 => GgufValue::Str(self.string()?),
            9 => {
                let elem = self.u32()?;
                let len = self.u64()?;
                let keep = if elem == 8 {
                    len <= KEEP_STRING_ARRAY_MAX
                } else {
                    len <= KEEP_ARRAY_MAX
                };
                if keep {
                    let mut items = Vec::with_capacity(len as usize);
                    for _ in 0..len {
                        items.push(self.value(elem)?);
                    }
                    GgufValue::Array(items)
                } else {
                    match fixed_size(elem) {
                        Some(sz) => self.skip(sz * len)?,
                        None if elem == 8 => {
                            for _ in 0..len {
                                self.skip_string()?;
                            }
                        }
                        None => {
                            // Nested arrays: walk them.
                            for _ in 0..len {
                                self.value(elem)?;
                            }
                        }
                    }
                    GgufValue::SkippedArray {
                        elem_type: elem,
                        len,
                    }
                }
            }
            10 => GgufValue::UInt(self.u64()?),
            11 => GgufValue::Int(i64::from_le_bytes(self.bytes::<8>()?)),
            12 => GgufValue::Float(f64::from_le_bytes(self.bytes::<8>()?)),
            other => return Err(GgufError::Corrupt(format!("unknown value type {other}"))),
        })
    }
}

fn fixed_size(ty: u32) -> Option<u64> {
    match ty {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

pub fn read_meta(path: &Path) -> Result<GgufMeta, GgufError> {
    let file = File::open(path)?;
    let file_size = file.metadata()?.len();
    read_from(BufReader::with_capacity(256 * 1024, file), file_size)
}

pub fn read_from<R: Read + Seek>(r: R, file_size: u64) -> Result<GgufMeta, GgufError> {
    let mut rd = Reader { r, pos: 0 };
    if &rd.bytes::<4>()? != b"GGUF" {
        return Err(GgufError::BadMagic);
    }
    let version = rd.u32()?;
    if !(2..=3).contains(&version) {
        return Err(GgufError::Version(version));
    }
    let n_tensors = rd.u64()?;
    let n_kv = rd.u64()?;
    if n_tensors > 1_000_000 || n_kv > 1_000_000 {
        return Err(GgufError::Corrupt("implausible counts".into()));
    }
    let mut kv = BTreeMap::new();
    for _ in 0..n_kv {
        let key = rd.string()?;
        let ty = rd.u32()?;
        let v = rd.value(ty)?;
        kv.insert(key, v);
    }
    let mut tensors = Vec::with_capacity(n_tensors as usize);
    for _ in 0..n_tensors {
        let name = rd.string()?;
        let n_dims = rd.u32()?;
        if n_dims > 8 {
            return Err(GgufError::Corrupt(format!(
                "tensor {name} has {n_dims} dims"
            )));
        }
        let mut dims = Vec::with_capacity(n_dims as usize);
        for _ in 0..n_dims {
            dims.push(rd.u64()?);
        }
        let ggml_type = rd.u32()?;
        let offset = rd.u64()?;
        tensors.push(TensorInfo {
            name,
            dims,
            ggml_type,
            offset,
            size: 0,
        });
    }
    let alignment = kv
        .get("general.alignment")
        .and_then(GgufValue::as_u64)
        .unwrap_or(32)
        .max(1);
    let data_offset = rd.pos.div_ceil(alignment) * alignment;

    // Sizes from offsets (works for unknown quantisation types).
    let data_len = file_size.saturating_sub(data_offset);
    let mut order: Vec<usize> = (0..tensors.len()).collect();
    order.sort_by_key(|&i| tensors[i].offset);
    for w in 0..order.len() {
        let i = order[w];
        let end = order
            .get(w + 1)
            .map(|&j| tensors[j].offset)
            .unwrap_or(data_len);
        tensors[i].size = end.saturating_sub(tensors[i].offset);
    }
    Ok(GgufMeta {
        version,
        kv,
        tensors,
        data_offset,
        file_size,
    })
}

/// Build a small synthetic GGUF in memory (for tests and fixtures).
pub mod builder {
    pub enum V {
        U32(u32),
        F32(f32),
        Bool(bool),
        Str(String),
        ArrU32(Vec<u32>),
        ArrBool(Vec<bool>),
        ArrStr(Vec<String>),
    }

    pub struct Builder {
        kv: Vec<(String, V)>,
        tensors: Vec<(String, Vec<u64>, u32, u64)>,
    }

    impl Default for Builder {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Builder {
        pub fn new() -> Self {
            Self {
                kv: Vec::new(),
                tensors: Vec::new(),
            }
        }
        pub fn kv(mut self, k: &str, v: V) -> Self {
            self.kv.push((k.into(), v));
            self
        }
        /// Add a tensor occupying `size` bytes of data.
        pub fn tensor(mut self, name: &str, dims: &[u64], ty: u32, size: u64) -> Self {
            self.tensors.push((name.into(), dims.to_vec(), ty, size));
            self
        }
        pub fn build(self) -> Vec<u8> {
            fn s(out: &mut Vec<u8>, x: &str) {
                out.extend((x.len() as u64).to_le_bytes());
                out.extend(x.as_bytes());
            }
            let mut out = b"GGUF".to_vec();
            out.extend(3u32.to_le_bytes());
            out.extend((self.tensors.len() as u64).to_le_bytes());
            out.extend((self.kv.len() as u64).to_le_bytes());
            for (k, v) in &self.kv {
                s(&mut out, k);
                match v {
                    V::U32(x) => {
                        out.extend(4u32.to_le_bytes());
                        out.extend(x.to_le_bytes());
                    }
                    V::F32(x) => {
                        out.extend(6u32.to_le_bytes());
                        out.extend(x.to_le_bytes());
                    }
                    V::Bool(x) => {
                        out.extend(7u32.to_le_bytes());
                        out.push(*x as u8);
                    }
                    V::Str(x) => {
                        out.extend(8u32.to_le_bytes());
                        s(&mut out, x);
                    }
                    V::ArrU32(xs) => {
                        out.extend(9u32.to_le_bytes());
                        out.extend(4u32.to_le_bytes());
                        out.extend((xs.len() as u64).to_le_bytes());
                        for x in xs {
                            out.extend(x.to_le_bytes());
                        }
                    }
                    V::ArrBool(xs) => {
                        out.extend(9u32.to_le_bytes());
                        out.extend(7u32.to_le_bytes());
                        out.extend((xs.len() as u64).to_le_bytes());
                        for x in xs {
                            out.push(*x as u8);
                        }
                    }
                    V::ArrStr(xs) => {
                        out.extend(9u32.to_le_bytes());
                        out.extend(8u32.to_le_bytes());
                        out.extend((xs.len() as u64).to_le_bytes());
                        for x in xs {
                            s(&mut out, x);
                        }
                    }
                }
            }
            let mut offset = 0u64;
            for (name, dims, ty, size) in &self.tensors {
                s(&mut out, name);
                out.extend((dims.len() as u32).to_le_bytes());
                for d in dims {
                    out.extend(d.to_le_bytes());
                }
                out.extend(ty.to_le_bytes());
                out.extend(offset.to_le_bytes());
                offset += size.div_ceil(32) * 32;
            }
            while !out.len().is_multiple_of(32) {
                out.push(0);
            }
            let total: u64 = self.tensors.iter().map(|t| t.3.div_ceil(32) * 32).sum();
            out.resize(out.len() + total as usize, 0);
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::builder::{Builder, V};
    use super::*;
    use std::io::Cursor;

    #[test]
    fn reads_synthetic_file_and_skips_vocab() {
        let vocab: Vec<String> = (0..5000).map(|i| format!("tok{i}")).collect();
        let bytes = Builder::new()
            .kv("general.architecture", V::Str("qwen35".into()))
            .kv("qwen35.block_count", V::U32(64))
            .kv("qwen35.attention.head_count_kv", V::ArrU32(vec![4; 64]))
            .kv("tokenizer.ggml.tokens", V::ArrStr(vocab))
            .kv("qwen35.rope.freq_base", V::F32(1e6))
            .tensor("token_embd.weight", &[5120, 248320], 143, 1000)
            .tensor("blk.0.attn_q.weight", &[5120, 6144], 143, 3000)
            .build();
        let len = bytes.len() as u64;
        let m = read_from(Cursor::new(bytes), len).unwrap();
        assert_eq!(m.arch(), "qwen35");
        assert_eq!(m.arch_u64("block_count"), Some(64));
        assert_eq!(
            m.arch_value("attention.head_count_kv")
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            64
        );
        assert_eq!(
            m.get("tokenizer.ggml.tokens").unwrap().array_len(),
            Some(5000)
        );
        assert!(matches!(
            m.get("tokenizer.ggml.tokens"),
            Some(GgufValue::SkippedArray { .. })
        ));
        assert_eq!(m.tensors.len(), 2);
        assert_eq!(m.tensor("token_embd.weight").unwrap().ggml_type, 143);
        assert_eq!(m.tensor("token_embd.weight").unwrap().size, 1024);
        assert_eq!(m.tensor("blk.0.attn_q.weight").unwrap().size, 3008);
    }

    #[test]
    fn rejects_non_gguf() {
        let err = read_from(Cursor::new(b"NOPE....".to_vec()), 8).unwrap_err();
        assert!(matches!(err, GgufError::BadMagic));
    }
}
