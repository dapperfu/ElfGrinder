//! Global variables and their types from DWARF debug info.

use std::borrow::Cow;

use anyhow::Result;
use gimli::{AttributeValue, DebuggingInformationEntry, EndianSlice, RunTimeEndian, UnitOffset};
use object::{Object, ObjectSection};

use crate::model::BaseType;

type R<'a> = EndianSlice<'a, RunTimeEndian>;

#[derive(Clone, Debug)]
pub enum TypeDesc {
    Base(BaseType),
    Array { elem: Box<TypeDesc>, dims: Vec<usize> },
    Struct { members: Vec<Member> },
    Unknown,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    pub offset: u64,
    pub ty: TypeDesc,
}

#[derive(Clone, Debug)]
pub struct Global {
    pub name: String,
    pub address: u64,
    pub ty: TypeDesc,
}

/// Leaf element of a flattened type: dotted name suffix, byte offset, base type, array dims.
pub struct Leaf {
    pub suffix: String,
    pub offset: u64,
    pub ty: BaseType,
    pub dims: Vec<usize>,
}

impl TypeDesc {
    /// Purpose: Reduce any DWARF type to addressable leaves with one base type each.
    /// Rationale: A2L and DCM describe base-typed scalars and blocks, so structs become dotted members.
    /// Constraints: Arrays of structs are expanded per element; unions and bitfields are skipped.
    /// Reference: plans/20261223_094846_elf-calibration-editor.md
    pub fn leaves(&self) -> Vec<Leaf> {
        let mut out = Vec::new();
        self.flatten(String::new(), 0, &mut out);
        out
    }

    fn flatten(&self, suffix: String, offset: u64, out: &mut Vec<Leaf>) {
        match self {
            Self::Base(t) => out.push(Leaf { suffix, offset, ty: *t, dims: vec![] }),
            Self::Array { elem, dims } => match elem.as_ref() {
                Self::Base(t) => out.push(Leaf { suffix, offset, ty: *t, dims: dims.clone() }),
                inner => {
                    let stride = inner.size();
                    let count: usize = dims.iter().product();
                    if stride == 0 || count > 4096 {
                        return;
                    }
                    for i in 0..count {
                        inner.flatten(format!("{suffix}[{i}]"), offset + i as u64 * stride, out);
                    }
                }
            },
            Self::Struct { members } => {
                for m in members {
                    m.ty.flatten(format!("{suffix}.{}", m.name), offset + m.offset, out);
                }
            }
            Self::Unknown => {}
        }
    }

    fn size(&self) -> u64 {
        match self {
            Self::Base(t) => t.size() as u64,
            Self::Array { elem, dims } => elem.size() * dims.iter().product::<usize>() as u64,
            Self::Struct { members } => {
                members.iter().map(|m| m.offset + m.ty.size()).max().unwrap_or(0)
            }
            Self::Unknown => 0,
        }
    }
}

/// Purpose: List every global variable that has a static address.
/// Rationale: DWARF gives the full type for each XCP or A2L address, including arrays and structs.
/// Assumptions: Locations are a single DW_OP_addr or DW_OP_addrx (DWARF 2-5).
/// Reference: plans/20261223_094846_elf-calibration-editor.md
pub fn globals(obj: &object::File) -> Result<Vec<Global>> {
    let endian = if obj.is_little_endian() { RunTimeEndian::Little } else { RunTimeEndian::Big };
    let load = |id: gimli::SectionId| -> std::result::Result<Cow<[u8]>, gimli::Error> {
        Ok(obj
            .section_by_name(id.name())
            .and_then(|s| s.uncompressed_data().ok())
            .unwrap_or(Cow::Borrowed(&[])))
    };
    let sections = gimli::DwarfSections::load(load)?;
    let dwarf = sections.borrow(|s| EndianSlice::new(s, endian));
    let mut out = Vec::new();
    let mut units = dwarf.units();
    while let Some(header) = units.next()? {
        let unit = dwarf.unit(header)?;
        let mut cur = unit.entries();
        while let Some(e) = cur.next_dfs()? {
            if e.tag() != gimli::DW_TAG_variable {
                continue;
            }
            let Some(address) = location(&dwarf, &unit, e)? else { continue };
            let mut name = name_of(&dwarf, &unit, e);
            let mut ty = e.attr_value(gimli::DW_AT_type);
            if let Some(AttributeValue::UnitRef(spec)) = e.attr_value(gimli::DW_AT_specification) {
                let s = unit.entry(spec)?;
                name = name.or_else(|| name_of(&dwarf, &unit, &s));
                ty = ty.or_else(|| s.attr_value(gimli::DW_AT_type));
            }
            let (Some(name), Some(AttributeValue::UnitRef(t))) = (name, ty) else { continue };
            let ty = resolve(&dwarf, &unit, t, 0)?;
            out.push(Global { name, address, ty });
        }
    }
    Ok(out)
}

fn location(
    dwarf: &gimli::Dwarf<R>,
    unit: &gimli::Unit<R>,
    e: &DebuggingInformationEntry<R>,
) -> gimli::Result<Option<u64>> {
    let Some(AttributeValue::Exprloc(expr)) = e.attr_value(gimli::DW_AT_location) else {
        return Ok(None);
    };
    let mut ops = expr.operations(unit.encoding());
    let addr = match ops.next()? {
        Some(gimli::Operation::Address { address }) => address,
        Some(gimli::Operation::AddressIndex { index }) => dwarf.address(unit, index)?,
        _ => return Ok(None),
    };
    Ok(ops.next()?.is_none().then_some(addr))
}

fn name_of(dwarf: &gimli::Dwarf<R>, unit: &gimli::Unit<R>, e: &DebuggingInformationEntry<R>) -> Option<String> {
    let v = e.attr_value(gimli::DW_AT_name)?;
    Some(dwarf.attr_string(unit, v).ok()?.to_string_lossy().into_owned())
}

fn type_ref(e: &DebuggingInformationEntry<R>) -> Option<UnitOffset> {
    match e.attr_value(gimli::DW_AT_type) {
        Some(AttributeValue::UnitRef(o)) => Some(o),
        _ => None,
    }
}

fn udata(e: &DebuggingInformationEntry<R>, at: gimli::DwAt) -> Option<u64> {
    e.attr_value(at).and_then(|v| v.udata_value())
}

fn children<'a>(unit: &'a gimli::Unit<R<'a>>, off: UnitOffset) -> gimli::Result<Vec<DebuggingInformationEntry<R<'a>>>> {
    let mut cur = unit.entries_at_offset(off)?;
    let Some(first) = cur.next_dfs()? else { return Ok(vec![]) };
    let base = first.depth();
    let mut out = Vec::new();
    while let Some(c) = cur.next_dfs()? {
        if c.depth() <= base {
            break;
        }
        if c.depth() == base + 1 {
            out.push(c.clone());
        }
    }
    Ok(out)
}

fn resolve(dwarf: &gimli::Dwarf<R>, unit: &gimli::Unit<R>, off: UnitOffset, depth: u32) -> gimli::Result<TypeDesc> {
    if depth > 32 {
        return Ok(TypeDesc::Unknown);
    }
    let e = unit.entry(off)?;
    let size = udata(&e, gimli::DW_AT_byte_size);
    let follow = |e: &DebuggingInformationEntry<R>| match type_ref(e) {
        Some(o) => resolve(dwarf, unit, o, depth + 1),
        None => Ok(TypeDesc::Unknown),
    };
    let base = |signed, float| {
        Ok(size
            .and_then(|s| BaseType::from_parts(s, signed, float))
            .map(TypeDesc::Base)
            .unwrap_or(TypeDesc::Unknown))
    };
    match e.tag() {
        gimli::DW_TAG_base_type => {
            let enc = match e.attr_value(gimli::DW_AT_encoding) {
                Some(AttributeValue::Encoding(x)) => x,
                _ => gimli::DW_ATE_unsigned,
            };
            let signed = enc == gimli::DW_ATE_signed || enc == gimli::DW_ATE_signed_char;
            base(signed, enc == gimli::DW_ATE_float)
        }
        gimli::DW_TAG_typedef
        | gimli::DW_TAG_const_type
        | gimli::DW_TAG_volatile_type
        | gimli::DW_TAG_restrict_type
        | gimli::DW_TAG_atomic_type => follow(&e),
        gimli::DW_TAG_enumeration_type => match type_ref(&e) {
            Some(_) => follow(&e),
            None => base(false, false),
        },
        gimli::DW_TAG_pointer_type => {
            let s = size.unwrap_or(unit.encoding().address_size as u64);
            Ok(BaseType::from_parts(s, false, false).map(TypeDesc::Base).unwrap_or(TypeDesc::Unknown))
        }
        gimli::DW_TAG_array_type => {
            let elem = follow(&e)?;
            let mut dims = Vec::new();
            for c in children(unit, off)? {
                if c.tag() != gimli::DW_TAG_subrange_type {
                    continue;
                }
                let n = udata(&c, gimli::DW_AT_count)
                    .or_else(|| udata(&c, gimli::DW_AT_upper_bound).map(|u| u + 1))
                    .unwrap_or(0);
                dims.push(n as usize);
            }
            if dims.is_empty() || dims.contains(&0) {
                return Ok(TypeDesc::Unknown);
            }
            Ok(match elem {
                TypeDesc::Array { elem, dims: inner } => {
                    dims.extend(inner);
                    TypeDesc::Array { elem, dims }
                }
                other => TypeDesc::Array { elem: Box::new(other), dims },
            })
        }
        gimli::DW_TAG_structure_type | gimli::DW_TAG_class_type => {
            let mut members = Vec::new();
            for c in children(unit, off)? {
                if c.tag() != gimli::DW_TAG_member || c.attr_value(gimli::DW_AT_bit_size).is_some() {
                    continue;
                }
                let Some(offset) = udata(&c, gimli::DW_AT_data_member_location) else { continue };
                let name = name_of(dwarf, unit, &c).unwrap_or_else(|| format!("_{offset}"));
                let ty = follow(&c)?;
                members.push(Member { name, offset, ty });
            }
            Ok(TypeDesc::Struct { members })
        }
        _ => Ok(TypeDesc::Unknown),
    }
}
