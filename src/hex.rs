//! Intel HEX and Motorola S-record writers.

use std::fmt::Write as _;

/// Purpose: Write the loadable image as Intel HEX (I32HEX).
/// Rationale: Extended linear address records (type 04) cover the full 32-bit space used by flash images.
/// Constraints: Addresses above 4 GiB are not representable and are skipped.
/// Reference: plans/20261223_094846_elf-calibration-editor.md
pub fn intel_hex(blocks: &[(u64, &[u8])]) -> String {
    let mut s = String::new();
    let mut upper: Option<u16> = None;
    for &(base, data) in blocks {
        for (i, chunk) in data.chunks(16).enumerate() {
            let addr = base + i as u64 * 16;
            if addr > u32::MAX as u64 {
                continue;
            }
            // A chunk that crosses a 64 KiB boundary is split so each record stays in one segment.
            let mut off = 0;
            while off < chunk.len() {
                let a = addr + off as u64;
                let hi = (a >> 16) as u16;
                if upper != Some(hi) {
                    record(&mut s, 0, 4, &hi.to_be_bytes());
                    upper = Some(hi);
                }
                let room = (0x1_0000 - (a & 0xFFFF)) as usize;
                let n = room.min(chunk.len() - off);
                record(&mut s, (a & 0xFFFF) as u16, 0, &chunk[off..off + n]);
                off += n;
            }
        }
    }
    record(&mut s, 0, 1, &[]);
    s
}

fn record(s: &mut String, addr: u16, kind: u8, data: &[u8]) {
    let mut sum = data.len() as u8;
    sum = sum.wrapping_add((addr >> 8) as u8).wrapping_add(addr as u8).wrapping_add(kind);
    let _ = write!(s, ":{:02X}{:04X}{:02X}", data.len(), addr, kind);
    for b in data {
        sum = sum.wrapping_add(*b);
        let _ = write!(s, "{b:02X}");
    }
    let _ = writeln!(s, "{:02X}", sum.wrapping_neg());
}

/// Purpose: Write the loadable image as Motorola S-records (S3, 32-bit addresses).
/// Reference: plans/20261223_094846_elf-calibration-editor.md
pub fn srec(header: &str, blocks: &[(u64, &[u8])], entry: u64) -> String {
    let mut s = String::new();
    srec_line(&mut s, '0', &[0, 0], header.as_bytes());
    let mut count = 0u32;
    for &(base, data) in blocks {
        for (i, chunk) in data.chunks(32).enumerate() {
            let addr = base + i as u64 * 32;
            if addr > u32::MAX as u64 {
                continue;
            }
            srec_line(&mut s, '3', &(addr as u32).to_be_bytes(), chunk);
            count += 1;
        }
    }
    if count <= 0xFFFF {
        srec_line(&mut s, '5', &(count as u16).to_be_bytes(), &[]);
    }
    srec_line(&mut s, '7', &(entry as u32).to_be_bytes(), &[]);
    s
}

fn srec_line(s: &mut String, t: char, addr: &[u8], data: &[u8]) {
    let len = (addr.len() + data.len() + 1) as u8;
    let mut sum = len;
    let _ = write!(s, "S{t}{len:02X}");
    for b in addr.iter().chain(data) {
        sum = sum.wrapping_add(*b);
        let _ = write!(s, "{b:02X}");
    }
    let _ = writeln!(s, "{:02X}", !sum);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intel_hex_checksum() {
        let h = intel_hex(&[(0x0100, &[0x01, 0x02][..])]);
        assert_eq!(h, ":020000040000FA\n:020100000102FA\n:00000001FF\n");
    }

    #[test]
    fn srec_checksum() {
        let s = srec("", &[(0, &[0xAA][..])], 0);
        assert!(s.contains("S30600000000AA4F\n"));
    }
}
