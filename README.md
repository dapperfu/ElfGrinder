# ElfGrinder

Lite ELF calibration editor in pure Rust (egui). Open an ELF, edit every
XCP-exposed calibration parameter as raw values, and export:

- `<name>_cal.elf` with the values patched in place (no relink)
- `<name>_cal.hex` (Intel HEX) and `<name>_cal.s19` (Motorola S3)
- `<name>_cal.a2l` (ASAP2 1.71: memory segments, XCP IF_DATA, characteristics, measurements)
- `<name>_cal.dcm` (DCM 2.0 parameter set)
- `CHANGES.md` (every changed value against the source ELF)

## Parameter discovery

1. `xcp_symbols` section records from `XCP_CAL(...)` / `XCP_MEAS(...)`.
2. DWARF types for those addresses: base types, enums, pointers, arrays and structs
   (structs are flattened to `name.member`).
3. A sibling `<elf stem>.a2l`, if present. ELF symbols correct stale A2L addresses.

Endianness and pointer size come from the ELF header. Only objects with
initialised bytes in the ELF (e.g. `.data`, `.rodata`) can be edited; `.bss`
objects are listed as warnings.

## Usage

```bash
cargo run --release
```

```bash
cargo run --release -- path/to/app.elf
```

Headless export, optionally applying a DCM parameter set:

```bash
cargo run --release -- app.elf --export out/ --dcm set.dcm
```
