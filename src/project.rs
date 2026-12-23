//! An opened ELF with its discovered calibration parameters and edited values.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use object::Object;

use crate::dwarf::{self, Global};
use crate::elf::ElfImage;
use crate::model::{BaseType, Kind, Parameter, Scalar};
use crate::{a2l, dcm, hex, report, xcp};

pub struct Project {
    pub path: PathBuf,
    pub a2l_path: Option<PathBuf>,
    pub elf: ElfImage,
    pub params: Vec<Parameter>,
    pub measurements: Vec<Parameter>,
    pub original: Vec<Vec<Scalar>>,
    pub values: Vec<Vec<Scalar>>,
    pub if_data: Vec<String>,
    pub warnings: Vec<String>,
}

impl Project {
    /// Purpose: Open an ELF and discover every XCP-exposed calibration parameter.
    /// Rationale: Answer 1 merges XCP records, DWARF types and a sibling A2L; XCP/DWARF wins on conflicts because it matches the binary.
    /// Assumptions: A sibling A2L has the ELF's file stem and an .a2l extension.
    /// Reference: plans/20261223_094846_elf-calibration-editor.md
    pub fn open(path: &Path, a2l_path: Option<&Path>) -> Result<Self> {
        let a2l_path = a2l_path.map(Path::to_path_buf).or_else(|| {
            let p = path.with_extension("a2l");
            p.exists().then_some(p)
        });
        let a2l_text = match &a2l_path {
            Some(p) => Some((p.clone(), std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?)),
            None => None,
        };
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        Self::from_bytes(path.to_path_buf(), bytes, a2l_text)
    }

    /// Purpose: Build a project from in-memory ELF bytes and optional A2L text.
    /// Rationale: The browser build has no filesystem, so parsing is kept free of file I/O.
    /// Reference: plans/20261223_182125_wasm-web-editor.md
    pub fn from_bytes(path: PathBuf, bytes: Vec<u8>, a2l_src: Option<(PathBuf, String)>) -> Result<Self> {
        let elf = ElfImage::parse(bytes)?;
        let mut warnings = Vec::new();
        let globals = match dwarf::globals(&elf.object()?) {
            Ok(g) => g,
            Err(e) => {
                warnings.push(format!("DWARF unreadable, types fall back to sizes: {e}"));
                Vec::new()
            }
        };
        let by_addr: HashMap<u64, &Global> = globals.iter().map(|g| (g.address, g)).collect();
        let a2l = match &a2l_src {
            Some((p, text)) => a2l::parse(text).with_context(|| format!("parsing {}", p.display()))?,
            None => a2l::A2l::default(),
        };
        let a2l_path = a2l_src.map(|(p, _)| p);

        let mut params = Vec::new();
        let mut measurements = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for sym in xcp::read(&elf) {
            let leaves = typed(&sym.name, sym.addr, sym.size as usize, by_addr.get(&sym.addr).copied(), &a2l.objects);
            for mut p in leaves {
                p.kind = sym.kind;
                p.origin = "XCP";
                p.event = (!sym.event.is_empty()).then(|| sym.event.clone());
                if seen.insert(p.name.clone()) {
                    match sym.kind {
                        Kind::Characteristic => params.push(p),
                        Kind::Measurement => measurements.push(p),
                    }
                }
            }
        }
        let by_name: HashMap<&str, &Global> = globals.iter().map(|g| (g.name.as_str(), g)).collect();
        for o in &a2l.objects {
            if !seen.insert(o.name.clone()) {
                continue;
            }
            let mut o = o.clone();
            /* An A2L can lag a rebuilt ELF, so a matching ELF symbol overrides the A2L address. */
            if let Some(s) = elf.symbol(&o.name) {
                if s.addr != o.address && s.addr != 0 {
                    warnings.push(format!("{}: A2L address 0x{:08X} replaced by ELF symbol 0x{:08X}", o.name, o.address, s.addr));
                    o.address = s.addr;
                }
            }
            if let Some(g) = by_name.get(o.name.as_str()).filter(|g| g.address == o.address) {
                if let [leaf] = g.ty.leaves().as_slice() {
                    o.ty = leaf.ty;
                    o.dims = leaf.dims.clone();
                }
            }
            match o.kind {
                Kind::Characteristic => params.push(o),
                Kind::Measurement => measurements.push(o),
            }
        }

        params.retain(|p| {
            let ok = elf.read(p.address, p.byte_len()).is_some();
            if !ok {
                warnings.push(format!("{} at 0x{:08X} has no initialised bytes in the ELF and cannot be edited", p.name, p.address));
            }
            ok
        });
        if params.is_empty() {
            warnings.push(format!("No calibration parameters found: no `{}` CAL records and no A2L CHARACTERISTICs", xcp::SECTION));
        }
        params.sort_by(|a, b| a.name.cmp(&b.name));
        let original: Vec<Vec<Scalar>> = params.iter().map(|p| read_values(&elf, p)).collect();
        Ok(Self {
            path,
            a2l_path,
            values: original.clone(),
            original,
            elf,
            params,
            measurements,
            if_data: a2l.if_data,
            warnings,
        })
    }

    pub fn changed(&self, i: usize) -> bool {
        self.original[i] != self.values[i]
    }

    pub fn changed_count(&self) -> usize {
        (0..self.params.len()).filter(|&i| self.changed(i)).count()
    }

    pub fn revert_all(&mut self) {
        self.values = self.original.clone();
    }

    /// Apply a DCM file. Returns the number of parameters set and one message per problem.
    pub fn import_dcm(&mut self, text: &str) -> (usize, Vec<String>) {
        let index: HashMap<&str, usize> = self.params.iter().enumerate().map(|(i, p)| (p.name.as_str(), i)).collect();
        let mut applied = 0;
        let mut errors = Vec::new();
        for (name, words) in dcm::parse(text) {
            let Some(&i) = index.get(name.as_str()) else {
                errors.push(format!("{name}: not in this ELF"));
                continue;
            };
            let p = &self.params[i];
            if words.len() != p.count() {
                errors.push(format!("{name}: {} values, expected {}", words.len(), p.count()));
                continue;
            }
            match words.iter().map(|w| Scalar::parse(w, p.ty)).collect::<Result<Vec<_>>>() {
                Ok(v) => {
                    self.values[i] = v;
                    applied += 1;
                }
                Err(e) => errors.push(format!("{name}: {e}")),
            }
        }
        (applied, errors)
    }

    pub fn dcm(&self) -> String {
        let rows: Vec<(&Parameter, &[Scalar])> = self.params.iter().zip(&self.values).map(|(p, v)| (p, v.as_slice())).collect();
        dcm::write(&rows)
    }

    /// Purpose: Write the patched ELF, HEX, S19, A2L, DCM and change report into `dir`.
    /// Rationale: Answer 7 patches the section bytes in place, so every output derives from one patched image.
    /// Reference: plans/20261223_094846_elf-calibration-editor.md
    pub fn export(&self, dir: &Path) -> Result<Vec<PathBuf>> {
        std::fs::create_dir_all(dir)?;
        let mut written = Vec::new();
        for (f, data) in self.outputs()? {
            let p = dir.join(f);
            std::fs::write(&p, data).with_context(|| format!("writing {}", p.display()))?;
            written.push(p);
        }
        Ok(written)
    }

    /// Purpose: Produce every export file (name, bytes) in memory, CHANGES.md last.
    /// Rationale: Shared by the desktop export and the browser download links.
    /// Reference: plans/20261223_182125_wasm-web-editor.md
    pub fn outputs(&self) -> Result<Vec<(String, Vec<u8>)>> {
        let mut out = ElfImage::parse(self.elf.bytes.clone())?;
        for (p, vals) in self.params.iter().zip(&self.values) {
            let bytes: Vec<u8> = vals.iter().flat_map(|v| v.encode(p.ty, out.endian)).collect();
            out.write(p.address, &bytes).with_context(|| format!("patching {}", p.name))?;
        }
        let stem = self.path.file_stem().and_then(|s| s.to_str()).unwrap_or("image").to_string();
        let name = format!("{stem}_cal");
        let blocks = out.load_image();
        let entry = out.object()?.entry();
        let mut objects = self.params.clone();
        objects.extend(self.measurements.iter().cloned());
        let mut files: Vec<(String, Vec<u8>)> = vec![
            (format!("{name}.elf"), out.bytes.clone()),
            (format!("{name}.hex"), hex::intel_hex(&blocks).into_bytes()),
            (format!("{name}.s19"), hex::srec(&name, &blocks, entry).into_bytes()),
            (format!("{name}.a2l"), a2l::write(&name, &out, &objects, &self.if_data).into_bytes()),
            (format!("{name}.dcm"), self.dcm().into_bytes()),
        ];
        let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
        let rows: Vec<(&Parameter, &[Scalar], &[Scalar])> = self
            .params
            .iter()
            .zip(&self.original)
            .zip(&self.values)
            .map(|((p, o), v)| (p, o.as_slice(), v.as_slice()))
            .collect();
        let md = report::write(&self.path.display().to_string(), &names, &rows);
        files.push(("CHANGES.md".to_string(), md.into_bytes()));
        Ok(files)
    }
}

fn read_values(elf: &ElfImage, p: &Parameter) -> Vec<Scalar> {
    let bytes = elf.read(p.address, p.byte_len()).unwrap_or(&[]);
    bytes.chunks_exact(p.ty.size()).map(|c| Scalar::decode(c, p.ty, elf.endian)).collect()
}

/// Type an XCP record: DWARF leaves first, then the A2L object of the same name, then a size guess.
fn typed(name: &str, addr: u64, size: usize, global: Option<&Global>, a2l: &[Parameter]) -> Vec<Parameter> {
    let base = |n: String, address, ty, dims| Parameter {
        name: n,
        address,
        ty,
        dims,
        kind: Kind::Characteristic,
        origin: "",
        event: None,
    };
    if let Some(g) = global {
        let leaves = g.ty.leaves();
        if !leaves.is_empty() {
            return leaves.into_iter().map(|l| base(format!("{name}{}", l.suffix), addr + l.offset, l.ty, l.dims)).collect();
        }
    }
    if let Some(o) = a2l.iter().find(|o| o.name == name) {
        return vec![Parameter { address: addr, ..o.clone() }];
    }
    match BaseType::from_parts(size as u64, false, false) {
        Some(t) => vec![base(name.to_string(), addr, t, vec![])],
        None => vec![base(name.to_string(), addr, BaseType::U8, vec![size.max(1)])],
    }
}
