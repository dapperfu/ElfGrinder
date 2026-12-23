//! ElfGrinder: lite ELF calibration editor.
//!
//! `elfgrinder [FILE.elf]` opens the GUI.
//! `elfgrinder FILE.elf --export DIR [--dcm SET.dcm] [--a2l FILE.a2l]` exports without a GUI.

mod a2l;
mod app;
mod dcm;
mod dwarf;
mod elf;
mod hex;
mod model;
mod project;
mod report;
mod xcp;

use std::path::PathBuf;

use anyhow::{bail, Context, Result};

/// Purpose: Headless export so the same pipeline can run from scripts and CI.
/// Rationale: Composable command-line use alongside the GUI; failures exit non-zero with a message.
/// Reference: plans/20261223_094846_elf-calibration-editor.md
fn headless(elf: PathBuf, mut args: impl Iterator<Item = String>) -> Result<()> {
    let (mut out, mut dcm, mut a2l) = (None, None, None);
    while let Some(a) = args.next() {
        let v = args.next().with_context(|| format!("{a} needs a value"))?;
        match a.as_str() {
            "--export" => out = Some(PathBuf::from(v)),
            "--dcm" => dcm = Some(PathBuf::from(v)),
            "--a2l" => a2l = Some(PathBuf::from(v)),
            _ => bail!("unknown option {a}"),
        }
    }
    let out = out.context("--export DIR is required")?;
    let mut p = project::Project::open(&elf, a2l.as_deref())?;
    for w in &p.warnings {
        eprintln!("warning: {w}");
    }
    if let Some(d) = dcm {
        let (_, errs) = p.import_dcm(&std::fs::read_to_string(&d)?);
        for e in errs {
            eprintln!("dcm: {e}");
        }
    }
    p.export(&out)?;
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let file = args.next().map(PathBuf::from);
    let rest: Vec<String> = args.collect();
    if let (Some(f), false) = (&file, rest.is_empty()) {
        return headless(f.clone(), rest.into_iter());
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size([1100.0, 720.0]),
        ..Default::default()
    };
    eframe::run_native("ElfGrinder", options, Box::new(|_cc| Ok(Box::new(app::App::with_file(file)))))
        .map_err(|e| anyhow::anyhow!("{e}"))
}
