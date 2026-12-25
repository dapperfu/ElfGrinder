# ElfGrinder

Lite ELF calibration editor in pure Rust (egui). Open an ELF, edit every
XCP-exposed calibration parameter as raw values, and export:

- `<name>_cal.elf` with the values patched in place (no relink)
- `<name>_cal.hex` (Intel HEX) and `<name>_cal.s19` (Motorola S3)
- `<name>_cal.a2l` (ASAP2 1.71: memory segments, XCP IF_DATA, characteristics, measurements)
- `<name>_cal.dcm` (DCM 2.0 parameter set)
- `CHANGES.md` (every changed value against the source ELF)

Project page: <https://dapperfu.github.io/ElfGrinder/>

## Screenshots

Shown with [`DEVKIT-MPC5744P-Examples/examples/applications/LED_Blink_XCP_MPC5744P`](https://github.com/dapperfu/DEVKIT-MPC5744P-Examples/tree/main/examples/applications/LED_Blink_XCP_MPC5744P).

| Loading screen | Parameters loaded | Editing |
|---|---|---|
| ![Loading screen](docs/screenshots/loading.png) | ![Parameter table](docs/screenshots/editor.png) | ![Edited values](docs/screenshots/edited.png) |

Changed values are shown in amber; a value that does not fit the type (here `-5` for an unsigned `ULONG`) is shown in red.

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

## Logos

<a href="docs/logos/ELF%20Document%20Grinder%20Logo-1.png"><img src="docs/logos/ELF%20Document%20Grinder%20Logo-1.png" alt="ELF Document Grinder Logo" width="220"></a>
<a href="docs/logos/ELF%20Binary%20Gear%20Icon-2.png"><img src="docs/logos/ELF%20Binary%20Gear%20Icon-2.png" alt="ELF Binary Gear Icon" width="220"></a>
<a href="docs/logos/Elf%20Developer%20Mascot%20Logo-3.png"><img src="docs/logos/Elf%20Developer%20Mascot%20Logo-3.png" alt="Elf Developer Mascot Logo" width="220"></a>
<a href="docs/logos/ELF%20Document%20Grinder%20Logo-4.png"><img src="docs/logos/ELF%20Document%20Grinder%20Logo-4.png" alt="ELF Document Grinder Logo" width="220"></a>
<a href="docs/logos/Binary%20Grinder%20ELF%20Logo-5.png"><img src="docs/logos/Binary%20Grinder%20ELF%20Logo-5.png" alt="Binary Grinder ELF Logo" width="220"></a>
