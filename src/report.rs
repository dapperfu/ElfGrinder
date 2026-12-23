//! Markdown change report written next to the exported files.

use std::fmt::Write as _;

use crate::model::{Parameter, Scalar};

/// Purpose: Record every changed value against the original ELF.
/// Rationale: Answer 12 asks for the comparison as a Markdown file in the export folder.
/// Reference: plans/20261223_094846_elf-calibration-editor.md
pub fn write(source: &str, outputs: &[String], rows: &[(&Parameter, &[Scalar], &[Scalar])]) -> String {
    let mut s = String::from("# ElfGrinder calibration changes\n\n");
    let _ = writeln!(s, "Source ELF: `{source}`\n");
    let _ = writeln!(s, "Generated files:\n");
    for o in outputs {
        let _ = writeln!(s, "- `{o}`");
    }
    let mut changed = Vec::new();
    for (p, orig, cur) in rows {
        for (i, (a, b)) in orig.iter().zip(cur.iter()).enumerate() {
            if a != b {
                let elem = if p.dims.is_empty() { String::new() } else { format!("[{i}]") };
                let addr = p.address + (i * p.ty.size()) as u64;
                changed.push(format!("| `{}{}` | 0x{:08X} | {} | {} | {} |", p.name, elem, addr, p.ty.a2l_name(), a, b));
            }
        }
    }
    let _ = writeln!(s, "\n## Changed values ({})\n", changed.len());
    if changed.is_empty() {
        s.push_str("No values differ from the source ELF.\n");
    } else {
        s.push_str("| Parameter | Address | Type | Original | New |\n|---|---|---|---|---|\n");
        for c in changed {
            let _ = writeln!(s, "{c}");
        }
    }
    s
}
