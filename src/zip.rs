//! Minimal ZIP writer (stored entries, no compression).
//!
//! Purpose: Bundle every export file into one download.
//! Rationale: Stored entries need only CRC-32, so no compression dependency is added.
//! Reference: plans/20261223_182125_wasm-web-editor.md

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

/// Build a ZIP archive from (name, bytes) pairs. Timestamps are fixed at 1980-01-01.
pub fn write(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let (crc, len, offset) = (crc32(data), data.len() as u32, out.len() as u32);
        let common = |v: &mut Vec<u8>| {
            v.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]); // version, flags, stored, time 0, date 1980-01-01
            v.extend_from_slice(&crc.to_le_bytes());
            v.extend_from_slice(&len.to_le_bytes());
            v.extend_from_slice(&len.to_le_bytes());
            v.extend_from_slice(&(name.len() as u16).to_le_bytes());
            v.extend_from_slice(&[0, 0]); // extra length
        };
        out.extend_from_slice(b"PK\x03\x04");
        common(&mut out);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        central.extend_from_slice(b"PK\x01\x02\x14\x00");
        common(&mut central);
        central.extend_from_slice(&[0; 10]); // comment len, disk, internal attr (2 each), external attr (4)
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let (cd_off, cd_len, n) = (out.len() as u32, central.len() as u32, files.len() as u16);
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06\x00\x00\x00\x00");
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn crc_check_value() {
        assert_eq!(super::crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn layout() {
        let z = super::write(&[("a.txt".into(), b"hi".to_vec()), ("b".into(), b"x".to_vec())]);
        let eocd = z.len() - 22;
        assert_eq!(&z[eocd..eocd + 4], b"PK\x05\x06");
        let at = |o: usize| u32::from_le_bytes(z[o..o + 4].try_into().unwrap()) as usize;
        let cd = at(eocd + 16);
        assert_eq!(&z[cd..cd + 4], b"PK\x01\x02");
        let second = cd + 46 + 5; // fixed header + "a.txt"
        assert_eq!(&z[second..second + 4], b"PK\x01\x02");
        assert_eq!(&z[at(second + 42)..at(second + 42) + 4], b"PK\x03\x04");
        assert_eq!(second + 46 + 1, eocd);
    }
}
