//! ELF image: sections, symbols, load segments and in-place patching.

use anyhow::{anyhow, bail, Context, Result};
use object::{Object, ObjectSection, ObjectSymbol, SectionKind};

use crate::model::Endian;

#[derive(Clone, Debug)]
pub struct Section {
    pub name: String,
    pub addr: u64,
    pub size: u64,
    /// File offset, `None` for NOBITS sections such as `.bss`.
    pub offset: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Segment {
    pub vaddr: u64,
    pub paddr: u64,
    pub offset: u64,
    pub filesz: u64,
}

#[derive(Clone, Debug)]
pub struct Symbol {
    pub name: String,
    pub addr: u64,
    pub size: u64,
}

pub struct ElfImage {
    pub bytes: Vec<u8>,
    pub endian: Endian,
    pub is_64: bool,
    pub sections: Vec<Section>,
    pub segments: Vec<Segment>,
    pub symbols: Vec<Symbol>,
}

impl ElfImage {
    pub fn load(path: &std::path::Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        Self::parse(bytes)
    }

    pub fn parse(bytes: Vec<u8>) -> Result<Self> {
        let file = object::File::parse(&*bytes).context("not a readable ELF file")?;
        if file.format() != object::BinaryFormat::Elf {
            bail!("file is {:?}, not ELF", file.format());
        }
        let endian = if file.is_little_endian() { Endian::Little } else { Endian::Big };
        let is_64 = file.is_64();
        let sections = file
            .sections()
            .filter(|s| s.address() != 0 || s.kind() != SectionKind::Debug)
            .map(|s| Section {
                name: s.name().unwrap_or("").to_string(),
                addr: s.address(),
                size: s.size(),
                offset: s.file_range().map(|(o, _)| o),
            })
            .collect();
        let symbols = file
            .symbols()
            .filter(|s| s.is_definition())
            .filter_map(|s| {
                Some(Symbol { name: s.name().ok()?.to_string(), addr: s.address(), size: s.size() })
            })
            .collect();
        let segments = program_headers(&bytes, endian, is_64)?;
        Ok(Self { bytes, endian, is_64, sections, segments, symbols })
    }

    pub fn object(&self) -> Result<object::File<'_>> {
        Ok(object::File::parse(&*self.bytes)?)
    }

    pub fn pointer_size(&self) -> usize {
        if self.is_64 { 8 } else { 4 }
    }

    pub fn symbol(&self, name: &str) -> Option<&Symbol> {
        self.symbols.iter().find(|s| s.name == name)
    }

    pub fn section_at(&self, addr: u64) -> Option<&Section> {
        self.sections.iter().find(|s| s.size > 0 && addr >= s.addr && addr < s.addr + s.size)
    }

    /// Purpose: Map a run-time address to the file bytes that initialise it.
    /// Rationale: Patching the section image in place changes the reset value without a relink.
    /// Assumptions: Sections do not overlap in VMA among those that carry file bytes.
    /// Reference: plans/20261223_094846_elf-calibration-editor.md
    pub fn file_offset(&self, addr: u64, len: usize) -> Option<usize> {
        self.sections.iter().find_map(|s| {
            let off = s.offset?;
            let end = addr.checked_add(len as u64)?;
            (s.size > 0 && addr >= s.addr && end <= s.addr + s.size)
                .then(|| (off + (addr - s.addr)) as usize)
        })
    }

    pub fn read(&self, addr: u64, len: usize) -> Option<&[u8]> {
        let o = self.file_offset(addr, len)?;
        self.bytes.get(o..o + len)
    }

    pub fn write(&mut self, addr: u64, data: &[u8]) -> Result<()> {
        let o = self
            .file_offset(addr, data.len())
            .ok_or_else(|| anyhow!("0x{addr:08X} (+{}) has no initialised bytes in the ELF", data.len()))?;
        self.bytes[o..o + data.len()].copy_from_slice(data);
        Ok(())
    }

    /// Loadable image as (load address, bytes) blocks taken from PT_LOAD segments.
    /// Physical addresses are used so `.data` appears at its flash copy.
    pub fn load_image(&self) -> Vec<(u64, &[u8])> {
        let mut blocks: Vec<(u64, &[u8])> = self
            .segments
            .iter()
            .filter(|s| s.filesz > 0)
            .filter_map(|s| {
                let a = s.offset as usize;
                Some((s.paddr, self.bytes.get(a..a + s.filesz as usize)?))
            })
            .collect();
        blocks.sort_by_key(|b| b.0);
        blocks
    }
}

fn program_headers(b: &[u8], endian: Endian, is_64: bool) -> Result<Vec<Segment>> {
    let rd = |o: usize, n: usize| -> Result<u64> {
        let s = b.get(o..o + n).ok_or_else(|| anyhow!("truncated ELF header"))?;
        let mut v = 0u64;
        for i in 0..n {
            let byte = if endian == Endian::Big { s[i] } else { s[n - 1 - i] };
            v = (v << 8) | byte as u64;
        }
        Ok(v)
    };
    let (phoff, phentsize, phnum) = if is_64 {
        (rd(0x20, 8)?, rd(0x36, 2)?, rd(0x38, 2)?)
    } else {
        (rd(0x1C, 4)?, rd(0x2A, 2)?, rd(0x2C, 2)?)
    };
    let mut out = Vec::new();
    for i in 0..phnum {
        let p = (phoff + i * phentsize) as usize;
        const PT_LOAD: u64 = 1;
        if rd(p, 4)? != PT_LOAD {
            continue;
        }
        let seg = if is_64 {
            Segment { offset: rd(p + 8, 8)?, vaddr: rd(p + 16, 8)?, paddr: rd(p + 24, 8)?, filesz: rd(p + 32, 8)? }
        } else {
            Segment { offset: rd(p + 4, 4)?, vaddr: rd(p + 8, 4)?, paddr: rd(p + 12, 4)?, filesz: rd(p + 16, 4)? }
        };
        out.push(seg);
    }
    Ok(out)
}
