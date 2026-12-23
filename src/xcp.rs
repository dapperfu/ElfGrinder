//! Reader for the `xcp_symbols` section emitted by XCP_CAL / XCP_MEAS.

use crate::elf::ElfImage;
use crate::model::{Endian, Kind};

pub const SECTION: &str = "xcp_symbols";

#[derive(Clone, Debug)]
pub struct XcpSymbol {
    pub name: String,
    pub event: String,
    pub kind: Kind,
    pub size: u16,
    pub addr: u64,
}

/// Purpose: Find every object the firmware exposes over XCP, with its address.
/// Rationale: XCP_CAL records are the source of truth for which objects are calibratable.
/// Assumptions: Record layout is `{const char* name; const char* event; u8 kind; u8 tag; u16 size; const void* addr;}` with natural alignment.
/// Reference: plans/20261223_094846_elf-calibration-editor.md
pub fn read(elf: &ElfImage) -> Vec<XcpSymbol> {
    let Some(sec) = elf.sections.iter().find(|s| s.name == SECTION) else { return vec![] };
    let p = elf.pointer_size();
    let addr_off = (2 * p + 4).next_multiple_of(p);
    let rec = addr_off + p;
    let Some(data) = elf.read(sec.addr, sec.size as usize) else { return vec![] };
    let num = |b: &[u8]| -> u64 {
        let it: Box<dyn Iterator<Item = &u8>> = match elf.endian {
            Endian::Big => Box::new(b.iter()),
            Endian::Little => Box::new(b.iter().rev()),
        };
        it.fold(0, |v, &x| (v << 8) | x as u64)
    };
    data.chunks_exact(rec)
        .filter_map(|r| {
            let kind = match r[2 * p] {
                1 => Kind::Measurement,
                2 => Kind::Characteristic,
                _ => return None,
            };
            Some(XcpSymbol {
                name: c_string(elf, num(&r[..p]))?,
                event: c_string(elf, num(&r[p..2 * p])).unwrap_or_default(),
                kind,
                size: num(&r[2 * p + 2..2 * p + 4]) as u16,
                addr: num(&r[addr_off..addr_off + p]),
            })
        })
        .collect()
}

fn c_string(elf: &ElfImage, addr: u64) -> Option<String> {
    let sec = elf.section_at(addr)?;
    let avail = (sec.addr + sec.size - addr) as usize;
    let bytes = elf.read(addr, avail)?;
    let end = bytes.iter().position(|&b| b == 0)?;
    Some(String::from_utf8_lossy(&bytes[..end]).into_owned())
}
