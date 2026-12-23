//! Plain C ABI for the browser build (`docs/elfgrinder.wasm`).
//!
//! JavaScript copies inputs into buffers from `eg_alloc`, calls an `eg_*` action,
//! then reads the result text or bytes at `eg_out_ptr`/`eg_out_len`.
//! Actions return 0 on success and -1 on failure, with the error text as the result.
//!
//! Purpose: Run the whole open, edit and export pipeline in the browser.
//! Rationale: A hand-written ABI needs no wasm-bindgen toolchain or generated JS glue.
//! Reference: plans/20261223_182125_wasm-web-editor.md

use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::PathBuf;

use crate::model::Scalar;
use crate::project::Project;

#[derive(Default)]
struct State {
    project: Option<Project>,
    files: Vec<(String, Vec<u8>)>,
    out: Vec<u8>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn input<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }
}

fn text(ptr: *const u8, len: usize) -> String {
    String::from_utf8_lossy(input(ptr, len)).into_owned()
}

/// Store `r` as the result and turn it into the action's return code.
fn finish(s: &mut State, r: anyhow::Result<Vec<u8>>, ok: i32) -> i32 {
    match r {
        Ok(v) => {
            s.out = v;
            ok
        }
        Err(e) => {
            s.out = format!("{e:#}").into_bytes();
            -1
        }
    }
}

fn json_str(out: &mut String, v: &str) {
    out.push('"');
    for c in v.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn project_json(p: &Project) -> String {
    let mut s = String::from("{\"params\":[");
    for (i, (prm, vals)) in p.params.iter().zip(&p.values).enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str("{\"name\":");
        json_str(&mut s, &prm.name);
        let _ = write!(s, ",\"address\":{},\"type\":\"{}\",\"origin\":\"{}\",\"dims\":{:?},\"changed\":{},\"values\":", prm.address, prm.ty.a2l_name(), prm.origin, prm.dims, p.changed(i));
        let joined: Vec<String> = vals.iter().map(Scalar::to_string).collect();
        json_str(&mut s, &joined.join(" "));
        s.push('}');
    }
    let _ = write!(s, "],\"measurements\":{},\"warnings\":[", p.measurements.len());
    for (i, w) in p.warnings.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        json_str(&mut s, w);
    }
    s.push_str("]}");
    s
}

#[no_mangle]
pub extern "C" fn eg_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// # Safety
/// `ptr` and `len` must come from one `eg_alloc` call.
#[no_mangle]
pub unsafe extern "C" fn eg_free(ptr: *mut u8, len: usize) {
    drop(Vec::from_raw_parts(ptr, 0, len));
}

#[no_mangle]
pub extern "C" fn eg_out_ptr() -> *const u8 {
    STATE.with(|s| s.borrow().out.as_ptr())
}

#[no_mangle]
pub extern "C" fn eg_out_len() -> usize {
    STATE.with(|s| s.borrow().out.len())
}

/// Open an ELF (and optional A2L). The result is the project as JSON.
#[no_mangle]
pub extern "C" fn eg_open(name: *const u8, name_len: usize, elf: *const u8, elf_len: usize, a2l_name: *const u8, a2l_name_len: usize, a2l: *const u8, a2l_len: usize) -> i32 {
    STATE.with(|s| {
        let s = &mut *s.borrow_mut();
        s.files.clear();
        let a2l_src = (a2l_len > 0).then(|| (PathBuf::from(text(a2l_name, a2l_name_len)), text(a2l, a2l_len)));
        let r = Project::from_bytes(PathBuf::from(text(name, name_len)), input(elf, elf_len).to_vec(), a2l_src).map(|p| {
            let j = project_json(&p).into_bytes();
            s.project = Some(p);
            j
        });
        finish(s, r, 0)
    })
}

fn with_project(f: impl FnOnce(&mut Project) -> anyhow::Result<Vec<u8>>) -> i32 {
    STATE.with(|s| {
        let s = &mut *s.borrow_mut();
        let r = match s.project.as_mut() {
            Some(p) => f(p),
            None => Err(anyhow::anyhow!("no ELF is open")),
        };
        finish(s, r, 0)
    })
}

/// Set parameter `index` from whitespace or comma separated values. The result is the stored text.
#[no_mangle]
pub extern "C" fn eg_set(index: usize, ptr: *const u8, len: usize) -> i32 {
    let t = text(ptr, len);
    with_project(|p| {
        let prm = p.params.get(index).ok_or_else(|| anyhow::anyhow!("no parameter {index}"))?;
        let words: Vec<&str> = t.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
        anyhow::ensure!(words.len() == prm.count(), "{}: {} values, expected {}", prm.name, words.len(), prm.count());
        let v = words.iter().map(|w| Scalar::parse(w, prm.ty)).collect::<anyhow::Result<Vec<_>>>()?;
        let shown: Vec<String> = v.iter().map(Scalar::to_string).collect();
        p.values[index] = v;
        Ok(shown.join(" ").into_bytes())
    })
}

/// Revert every parameter. The result is the project as JSON.
#[no_mangle]
pub extern "C" fn eg_revert() -> i32 {
    with_project(|p| {
        p.revert_all();
        Ok(project_json(p).into_bytes())
    })
}

/// Apply a DCM parameter set. The result is the project as JSON plus a `dcm` message list.
#[no_mangle]
pub extern "C" fn eg_import_dcm(ptr: *const u8, len: usize) -> i32 {
    let t = text(ptr, len);
    with_project(|p| {
        let (n, errs) = p.import_dcm(&t);
        let mut j = project_json(p);
        j.pop();
        let _ = write!(j, ",\"dcm_applied\":{n},\"dcm_errors\":[");
        for (i, e) in errs.iter().enumerate() {
            if i > 0 {
                j.push(',');
            }
            json_str(&mut j, e);
        }
        j.push_str("]}");
        Ok(j.into_bytes())
    })
}

/// Build every output file. Returns the file count; fetch each with `eg_file_name` and `eg_file_data`.
#[no_mangle]
pub extern "C" fn eg_export() -> i32 {
    STATE.with(|s| {
        let s = &mut *s.borrow_mut();
        let r = match &s.project {
            Some(p) => p.outputs(),
            None => Err(anyhow::anyhow!("no ELF is open")),
        };
        match r {
            Ok(f) => {
                let n = f.len() as i32;
                s.files = f;
                s.out.clear();
                n
            }
            Err(e) => finish(s, Err(e), 0),
        }
    })
}

fn file_part(i: usize, data: bool) -> i32 {
    STATE.with(|s| {
        let s = &mut *s.borrow_mut();
        let r = s
            .files
            .get(i)
            .map(|(n, d)| if data { d.clone() } else { n.clone().into_bytes() })
            .ok_or_else(|| anyhow::anyhow!("no output file {i}"));
        finish(s, r, 0)
    })
}

#[no_mangle]
pub extern "C" fn eg_file_name(i: usize) -> i32 {
    file_part(i, false)
}

#[no_mangle]
pub extern "C" fn eg_file_data(i: usize) -> i32 {
    file_part(i, true)
}
