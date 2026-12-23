# ElfGrinder: lite ELF calibration editor (egui)

A pure-Rust desktop replacement for the basic vCDMstudio workflow: open an ELF,
edit every XCP calibration parameter, save a patched ELF plus HEX, S19, A2L,
DCM and a Markdown change report.

## Decisions (from planning questions)

| # | Question | Answer |
|---|----------|--------|
| 1 | Parameter source | Both: ELF (DWARF + `xcp_symbols`) and an A2L next to the ELF |
| 2 | Marking | Exposed over XCP, must have a memory address (`xcp_symbols` records, kind CAL; A2L CHARACTERISTIC) |
| 3/4 | CPU, endianness, types | Everything: endianness/word size from ELF header; base types, arrays, structs (flattened), enums |
| 5 | Values | Raw |
| 6 | Limits | Not enforced |
| 7 | New ELF | Patch bytes in place, no relink |
| 8 | HEX | Intel HEX and Motorola S19, whole loadable image (LMA) |
| 9 | A2L | CHARACTERISTIC + MEASUREMENT, MOD_PAR memory segments, IF_DATA XCP carried over; ASAP2 1.71 |
| 10 | GUI | egui / eframe |
| 11 | Parameter sets | DCM import/export |
| 12 | Compare | Markdown report of changes vs original in the export folder |
| 13 | Test data | `/projects/DEVKIT-MPC5744P-Examples` XCP examples |
| 14 | Old work | Delete everything, restart pure Rust |

## Design

- `elf.rs`   load ELF (object crate), symbols, address -> file offset, patch, LMA image.
- `dwarf.rs` global variables with addresses and resolved types (gimli).
- `xcp.rs`   read `xcp_symbols` records (`name*, event*, kind, tag, size, addr*`).
- `a2l.rs`   minimal A2L reader (CHARACTERISTIC/MEASUREMENT) and writer.
- `model.rs` Parameter = name, address, base type, element count, origin; flattening.
- `hex.rs`   Intel HEX and S-record writers.
- `dcm.rs`   DCM 2.0 FESTWERT / FESTWERTEBLOCK import and export.
- `report.rs` Markdown diff report.
- `app.rs`   egui loading screen (Open ELF button + file dialog) and parameter table.
- `main.rs`  eframe entry point.

ELF patching: find the section with file bytes covering the VMA and write at
`sh_offset + (addr - sh_addr)`. Initialised `.data` therefore gets new reset
values. HEX/S19 are built from PT_LOAD segments at their physical (load) address.

## TODO

- [x] Save this plan to `plans/`
- [x] Delete previous work (notebooks, Arduino, Blink, Makefile, submodules)
- [x] Cargo project skeleton
- [x] ELF loading and patching
- [x] DWARF variable/type extraction
- [x] XCP symbol table reader
- [x] Parameter model and discovery merge (A2L + XCP + DWARF)
- [x] A2L reader/writer
- [x] Intel HEX / S19 writers
- [x] DCM import/export
- [x] Markdown change report
- [ ] egui loading screen and parameter editor
- [ ] Verify against LED_Blink_XCP_MPC5744P and FreeRTOS_XCP_MPC5744P
