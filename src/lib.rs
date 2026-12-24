//! ElfGrinder core: ELF/DWARF/XCP discovery, editing and export, shared by the desktop app and the WASM build.

pub mod a2l;
pub mod dcm;
pub mod dwarf;
pub mod elf;
pub mod hex;
pub mod model;
pub mod project;
pub mod report;
pub mod xcp;
pub mod zip;

#[cfg(target_arch = "wasm32")]
mod web;
