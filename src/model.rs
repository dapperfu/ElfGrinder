//! Calibration data model shared by every reader and writer.

use anyhow::{bail, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endian {
    Big,
    Little,
}

/// Purpose: The scalar element types a calibration value can be stored as.
/// Rationale: Every DWARF base type, enum and pointer reduces to one of these, so readers and writers share one list.
/// Reference: plans/20261223_094846_elf-calibration-editor.md
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaseType {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    U64,
    I64,
    F32,
    F64,
}

impl BaseType {
    pub fn size(self) -> usize {
        match self {
            Self::U8 | Self::I8 => 1,
            Self::U16 | Self::I16 => 2,
            Self::U32 | Self::I32 | Self::F32 => 4,
            Self::U64 | Self::I64 | Self::F64 => 8,
        }
    }

    pub fn from_parts(size: u64, signed: bool, float: bool) -> Option<Self> {
        Some(match (size, signed, float) {
            (4, _, true) => Self::F32,
            (8, _, true) => Self::F64,
            (1, false, false) => Self::U8,
            (1, true, false) => Self::I8,
            (2, false, false) => Self::U16,
            (2, true, false) => Self::I16,
            (4, false, false) => Self::U32,
            (4, true, false) => Self::I32,
            (8, false, false) => Self::U64,
            (8, true, false) => Self::I64,
            _ => return None,
        })
    }

    pub fn a2l_name(self) -> &'static str {
        match self {
            Self::U8 => "UBYTE",
            Self::I8 => "SBYTE",
            Self::U16 => "UWORD",
            Self::I16 => "SWORD",
            Self::U32 => "ULONG",
            Self::I32 => "SLONG",
            Self::U64 => "A_UINT64",
            Self::I64 => "A_INT64",
            Self::F32 => "FLOAT32_IEEE",
            Self::F64 => "FLOAT64_IEEE",
        }
    }

    pub fn from_a2l(name: &str) -> Option<Self> {
        Some(match name {
            "UBYTE" => Self::U8,
            "SBYTE" => Self::I8,
            "UWORD" => Self::U16,
            "SWORD" => Self::I16,
            "ULONG" => Self::U32,
            "SLONG" => Self::I32,
            "A_UINT64" => Self::U64,
            "A_INT64" => Self::I64,
            "FLOAT32_IEEE" => Self::F32,
            "FLOAT64_IEEE" => Self::F64,
            _ => return None,
        })
    }

    /// Type range as A2L LOWER_LIMIT/UPPER_LIMIT. Limits are informational only.
    pub fn limits(self) -> (String, String) {
        let (lo, hi): (String, String) = match self {
            Self::U8 => ("0".into(), u8::MAX.to_string()),
            Self::I8 => (i8::MIN.to_string(), i8::MAX.to_string()),
            Self::U16 => ("0".into(), u16::MAX.to_string()),
            Self::I16 => (i16::MIN.to_string(), i16::MAX.to_string()),
            Self::U32 => ("0".into(), u32::MAX.to_string()),
            Self::I32 => (i32::MIN.to_string(), i32::MAX.to_string()),
            Self::U64 => ("0".into(), u64::MAX.to_string()),
            Self::I64 => (i64::MIN.to_string(), i64::MAX.to_string()),
            Self::F32 => ("-3.4E+38".into(), "3.4E+38".into()),
            Self::F64 => ("-1.7E+308".into(), "1.7E+308".into()),
        };
        (lo, hi)
    }

    fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }

    fn is_signed(self) -> bool {
        matches!(self, Self::I8 | Self::I16 | Self::I32 | Self::I64)
    }
}

/// Purpose: One raw element value, kept without loss for 64-bit integers.
/// Rationale: Values are edited raw (no conversion), so f64 alone would corrupt large u64/i64 values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scalar {
    U(u64),
    I(i64),
    F(f64),
}

impl Scalar {
    pub fn decode(bytes: &[u8], ty: BaseType, endian: Endian) -> Self {
        let mut buf = [0u8; 8];
        let n = ty.size();
        match endian {
            Endian::Little => buf[..n].copy_from_slice(&bytes[..n]),
            Endian::Big => {
                for i in 0..n {
                    buf[i] = bytes[n - 1 - i];
                }
            }
        }
        let raw = u64::from_le_bytes(buf);
        match ty {
            BaseType::F32 => Self::F(f32::from_bits(raw as u32) as f64),
            BaseType::F64 => Self::F(f64::from_bits(raw)),
            t if t.is_signed() => {
                let shift = 64 - 8 * n as u32;
                Self::I(((raw << shift) as i64) >> shift)
            }
            _ => Self::U(raw),
        }
    }

    pub fn encode(self, ty: BaseType, endian: Endian) -> Vec<u8> {
        let raw: u64 = match (self, ty) {
            (Self::F(f), BaseType::F32) => (f as f32).to_bits() as u64,
            (Self::F(f), BaseType::F64) => f.to_bits(),
            (Self::U(u), BaseType::F32) => (u as f32).to_bits() as u64,
            (Self::U(u), BaseType::F64) => (u as f64).to_bits(),
            (Self::I(i), BaseType::F32) => (i as f32).to_bits() as u64,
            (Self::I(i), BaseType::F64) => (i as f64).to_bits(),
            (Self::U(u), _) => u,
            (Self::I(i), _) => i as u64,
            (Self::F(f), t) if t.is_signed() => (f as i64) as u64,
            (Self::F(f), _) => f as u64,
        };
        let n = ty.size();
        let le = raw.to_le_bytes();
        let mut out = le[..n].to_vec();
        if endian == Endian::Big {
            out.reverse();
        }
        out
    }

    /// Parse user text as a raw value of `ty`. Accepts decimal and 0x hex for integers.
    pub fn parse(text: &str, ty: BaseType) -> Result<Self> {
        let t = text.trim();
        if ty.is_float() {
            return Ok(Self::F(t.parse::<f64>()?));
        }
        let (neg, body) = match t.strip_prefix('-') {
            Some(b) => (true, b),
            None => (false, t),
        };
        let mag = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
            u64::from_str_radix(h, 16)?
        } else if body.contains(['.', 'e', 'E']) {
            body.parse::<f64>()?.round() as u64
        } else {
            body.parse::<u64>()?
        };
        let bits = 8 * ty.size() as u32;
        if ty.is_signed() {
            let v = if neg { -(mag as i128) } else { mag as i128 };
            let lo = -(1i128 << (bits - 1));
            let hi = (1i128 << (bits - 1)) - 1;
            if v < lo || v > hi {
                bail!("{t} does not fit {}", ty.a2l_name());
            }
            Ok(Self::I(v as i64))
        } else {
            if neg && mag != 0 {
                bail!("{t} is negative but {} is unsigned", ty.a2l_name());
            }
            if bits < 64 && mag >> bits != 0 {
                bail!("{t} does not fit {}", ty.a2l_name());
            }
            Ok(Self::U(mag))
        }
    }

    pub fn as_f64(self) -> f64 {
        match self {
            Self::U(u) => u as f64,
            Self::I(i) => i as f64,
            Self::F(f) => f,
        }
    }
}

impl std::fmt::Display for Scalar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::U(u) => write!(f, "{u}"),
            Self::I(i) => write!(f, "{i}"),
            Self::F(x) => write!(f, "{x}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Characteristic,
    Measurement,
}

/// Purpose: One addressable calibration object (scalar or flattened array).
/// Rationale: Structs are flattened into dotted leaf names so every editable value has one address and one base type.
/// Reference: plans/20261223_094846_elf-calibration-editor.md
#[derive(Clone, Debug)]
pub struct Parameter {
    pub name: String,
    pub address: u64,
    pub ty: BaseType,
    /// Array dimensions, outermost first. Empty for a scalar.
    pub dims: Vec<usize>,
    pub kind: Kind,
    pub origin: &'static str,
    /// XCP event name for measurements, when known.
    pub event: Option<String>,
}

impl Parameter {
    pub fn count(&self) -> usize {
        self.dims.iter().product::<usize>().max(1)
    }

    pub fn byte_len(&self) -> usize {
        self.count() * self.ty.size()
    }

    pub fn a2l_kind(&self) -> &'static str {
        match self.dims.len() {
            0 => "VALUE",
            _ => "VAL_BLK",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_big_endian_signed() {
        let b = Scalar::I(-2).encode(BaseType::I16, Endian::Big);
        assert_eq!(b, vec![0xFF, 0xFE]);
        assert_eq!(Scalar::decode(&b, BaseType::I16, Endian::Big), Scalar::I(-2));
    }

    #[test]
    fn roundtrip_float() {
        let b = Scalar::F(1.5).encode(BaseType::F32, Endian::Little);
        assert_eq!(Scalar::decode(&b, BaseType::F32, Endian::Little), Scalar::F(1.5));
    }

    #[test]
    fn parse_rejects_overflow() {
        assert!(Scalar::parse("256", BaseType::U8).is_err());
        assert!(Scalar::parse("-129", BaseType::I8).is_err());
        assert_eq!(Scalar::parse("0xFF", BaseType::U8).unwrap(), Scalar::U(255));
    }
}
