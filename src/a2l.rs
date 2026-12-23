//! Minimal ASAP2 (A2L) reader and writer.

use std::collections::HashMap;
use std::fmt::Write as _;

use anyhow::{bail, Result};

use crate::elf::ElfImage;
use crate::model::{BaseType, Endian, Kind, Parameter};

#[derive(Default)]
pub struct A2l {
    pub objects: Vec<Parameter>,
    /// Raw module-level `/begin IF_DATA ... /end IF_DATA` blocks, carried over verbatim.
    pub if_data: Vec<String>,
}

struct Tok<'a> {
    text: &'a str,
    start: usize,
    end: usize,
}

fn tokenize(src: &str) -> Vec<Tok<'_>> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if src[i..].starts_with("/*") {
            i = src[i + 2..].find("*/").map_or(b.len(), |e| i + 2 + e + 2);
        } else if src[i..].starts_with("//") {
            i = src[i..].find('\n').map_or(b.len(), |e| i + e);
        } else if c == b'"' {
            let s = i;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(b.len());
            out.push(Tok { text: &src[s + 1..i.saturating_sub(1).max(s + 1)], start: s, end: i });
        } else {
            let s = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'"' {
                i += 1;
            }
            out.push(Tok { text: &src[s..i], start: s, end: i });
        }
    }
    out
}

fn num(s: &str) -> Option<u64> {
    match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16).ok(),
        None => s.parse().ok(),
    }
}

/// Purpose: Read CHARACTERISTIC and MEASUREMENT objects and module IF_DATA from an A2L.
/// Rationale: Answer 1 merges A2L objects with ELF discovery; only fields needed to locate and type raw values are parsed.
/// Constraints: Record layouts are resolved through FNC_VALUES only; COMPU_METHODs are ignored because values are raw.
/// Reference: plans/20261223_094846_elf-calibration-editor.md
pub fn parse(src: &str) -> Result<A2l> {
    let toks = tokenize(src);
    let mut layouts: HashMap<&str, BaseType> = HashMap::new();
    let mut stack: Vec<&str> = Vec::new();
    let mut out = A2l::default();
    let mut pending: Vec<(Parameter, String)> = Vec::new();
    let mut done: Vec<(Parameter, String)> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match toks[i].text {
            "/begin" if i + 1 < toks.len() => {
                let block = toks[i + 1].text;
                let a = |k: usize| toks.get(i + 2 + k).map(|t| t.text).unwrap_or("");
                match block {
                    "RECORD_LAYOUT" => {
                        if let Some(p) = (0..8).find(|&k| a(k) == "FNC_VALUES") {
                            if let Some(t) = BaseType::from_a2l(a(p + 2)) {
                                layouts.insert(a(0), t);
                            }
                        }
                    }
                    "CHARACTERISTIC" => {
                        let Some(addr) = num(a(3)) else { bail!("bad address for CHARACTERISTIC {}", a(0)) };
                        pending.push((param(a(0), addr, BaseType::U8, Kind::Characteristic), a(4).to_string()));
                    }
                    "MEASUREMENT" => {
                        let ty = BaseType::from_a2l(a(2)).unwrap_or(BaseType::U8);
                        pending.push((param(a(0), 0, ty, Kind::Measurement), String::new()));
                    }
                    "IF_DATA" if stack == ["PROJECT", "MODULE"] => {
                        let end = (i..toks.len())
                            .find(|&k| toks[k].text == "/end" && toks.get(k + 1).map(|t| t.text) == Some("IF_DATA"));
                        if let Some(e) = end {
                            out.if_data.push(src[toks[i].start..toks[e + 1].end].to_string());
                            i = e + 2;
                            continue;
                        }
                    }
                    _ => {}
                }
                stack.push(block);
                i += 2;
                continue;
            }
            "/end" => {
                if let Some(b) = stack.pop() {
                    if matches!(b, "CHARACTERISTIC" | "MEASUREMENT") {
                        if let Some(p) = pending.pop() {
                            done.push(p);
                        }
                    }
                }
                i += 2;
                continue;
            }
            "ECU_ADDRESS" => {
                if let (Some(p), Some(a)) = (pending.last_mut(), toks.get(i + 1).and_then(|t| num(t.text))) {
                    p.0.address = a;
                }
            }
            "MATRIX_DIM" | "NUMBER" | "ARRAY_SIZE" => {
                if let Some(p) = pending.last_mut() {
                    let dims: Vec<usize> = toks[i + 1..]
                        .iter()
                        .map_while(|t| num(t.text))
                        .map(|n| n as usize)
                        .filter(|&n| n > 0)
                        .collect();
                    if dims.iter().product::<usize>() > 1 {
                        p.0.dims = dims;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    // Layouts may be declared after the objects that use them.
    out.objects = done
        .into_iter()
        .map(|(mut p, layout)| {
            if let Some(t) = layouts.get(layout.as_str()) {
                p.ty = *t;
            }
            p
        })
        .collect();
    Ok(out)
}

fn param(name: &str, address: u64, ty: BaseType, kind: Kind) -> Parameter {
    Parameter { name: name.to_string(), address, ty, dims: vec![], kind, origin: "A2L", event: None }
}

/// Purpose: Write an ASAP2 1.71 file for the exported image.
/// Rationale: Answer 9 asks for CHARACTERISTIC/MEASUREMENT objects, memory segments and the XCP interface block.
/// Assumptions: Values are raw, so every object uses NO_COMPU_METHOD and a per-type RECORD_LAYOUT.
/// Reference: plans/20261223_094846_elf-calibration-editor.md
pub fn write(name: &str, elf: &ElfImage, objects: &[Parameter], if_data: &[String]) -> String {
    let mut s = String::new();
    let order = match elf.endian {
        Endian::Big => "MSB_FIRST",
        Endian::Little => "MSB_LAST",
    };
    let _ = writeln!(s, "ASAP2_VERSION 1 71");
    let _ = writeln!(s, "/begin PROJECT {name} \"generated by ElfGrinder\"");
    let _ = writeln!(s, "  /begin MODULE {name} \"\"");
    let _ = writeln!(s, "    /begin MOD_PAR \"\"");
    for sec in elf.sections.iter().filter(|s| s.offset.is_some() && s.size > 0 && s.addr != 0) {
        let code = sec.name.contains("text") || sec.name.contains("startup") || sec.name.contains("vector");
        let ram = elf.segments.iter().any(|g| g.vaddr != g.paddr && sec.addr >= g.vaddr && sec.addr < g.vaddr + g.filesz);
        let _ = writeln!(
            s,
            "      /begin MEMORY_SEGMENT {} \"\" {} {} INTERN 0x{:08X} 0x{:X} -1 -1 -1 -1 -1 /end MEMORY_SEGMENT",
            segment_ident(&sec.name),
            if code { "CODE" } else { "DATA" },
            if ram { "RAM" } else { "FLASH" },
            sec.addr,
            sec.size
        );
    }
    let _ = writeln!(s, "    /end MOD_PAR");
    let _ = writeln!(s, "    /begin MOD_COMMON \"\"\n      BYTE_ORDER {order}\n    /end MOD_COMMON");

    let mut events: Vec<&str> = Vec::new();
    for e in objects.iter().filter_map(|o| o.event.as_deref()).filter(|e| !e.is_empty()) {
        if !events.contains(&e) {
            events.push(e);
        }
    }
    if if_data.is_empty() {
        let _ = writeln!(s, "    /begin IF_DATA XCP");
        let _ = writeln!(s, "      /begin DAQ DYNAMIC 0 {} 0 OPTIMISATION_TYPE_DEFAULT ADDRESS_EXTENSION_FREE IDENTIFICATION_FIELD_TYPE_ABSOLUTE GRANULARITY_ODT_ENTRY_SIZE_DAQ_BYTE 0xF8 NO_OVERLOAD_INDICATION", events.len());
        for (n, e) in events.iter().enumerate() {
            let _ = writeln!(s, "        /begin EVENT \"{e}\" \"{e}\" {n} DAQ 0xFF 0 0 0 /end EVENT");
        }
        let _ = writeln!(s, "      /end DAQ\n    /end IF_DATA");
    } else {
        for blk in if_data {
            let _ = writeln!(s, "    {blk}");
        }
    }

    let mut types: Vec<BaseType> = objects.iter().filter(|o| o.kind == Kind::Characteristic).map(|o| o.ty).collect();
    types.sort_by_key(|t| t.a2l_name());
    types.dedup();
    for t in &types {
        let _ = writeln!(s, "    /begin RECORD_LAYOUT RL_{0} FNC_VALUES 1 {0} ROW_DIR DIRECT /end RECORD_LAYOUT", t.a2l_name());
    }
    for o in objects {
        let (lo, hi) = o.ty.limits();
        let dim = if o.dims.is_empty() {
            String::new()
        } else {
            format!("      MATRIX_DIM {}\n", o.dims.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(" "))
        };
        match o.kind {
            Kind::Characteristic => {
                let _ = write!(
                    s,
                    "    /begin CHARACTERISTIC {0} \"{0}\" {1} 0x{2:08X} RL_{3} 0 NO_COMPU_METHOD {4} {5}\n{6}      SYMBOL_LINK \"{0}\" 0\n    /end CHARACTERISTIC\n",
                    o.name, o.a2l_kind(), o.address, o.ty.a2l_name(), lo, hi, dim
                );
            }
            Kind::Measurement => {
                let ev = o
                    .event
                    .as_deref()
                    .and_then(|e| events.iter().position(|x| *x == e))
                    .map(|n| format!("      /begin IF_DATA XCP /begin DAQ_EVENT FIXED_EVENT_LIST EVENT {n} /end DAQ_EVENT /end IF_DATA\n"))
                    .unwrap_or_default();
                let _ = write!(
                    s,
                    "    /begin MEASUREMENT {0} \"{0}\" {1} NO_COMPU_METHOD 0 0 {2} {3}\n      ECU_ADDRESS 0x{4:08X}\n{5}      SYMBOL_LINK \"{0}\" 0\n{6}    /end MEASUREMENT\n",
                    o.name, o.ty.a2l_name(), lo, hi, o.address, dim, ev
                );
            }
        }
    }
    let _ = writeln!(s, "  /end MODULE\n/end PROJECT");
    s
}

fn segment_ident(name: &str) -> String {
    let id: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    format!("SEG{id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_characteristic_and_measurement() {
        let src = r#"/begin PROJECT P "" /begin MODULE M ""
          /begin IF_DATA XCP /begin DAQ /end DAQ /end IF_DATA
          /begin RECORD_LAYOUT RL_ULONG FNC_VALUES 1 ULONG ROW_DIR DIRECT /end RECORD_LAYOUT
          /begin CHARACTERISTIC rate "r" VAL_BLK 0x40000004 RL_ULONG 0 NO_COMPU_METHOD 0 1 MATRIX_DIM 4 /end CHARACTERISTIC
          /begin MEASUREMENT pot "p" UWORD NO_COMPU_METHOD 0 0 0 1 ECU_ADDRESS 0x10 /end MEASUREMENT
          /end MODULE /end PROJECT"#;
        let a = parse(src).unwrap();
        assert_eq!(a.objects.len(), 2);
        assert_eq!(a.objects[0].ty, BaseType::U32);
        assert_eq!(a.objects[0].dims, vec![4]);
        assert_eq!(a.objects[1].address, 0x10);
        assert_eq!(a.if_data.len(), 1);
    }
}
