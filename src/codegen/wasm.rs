//! Zero-dependency WebAssembly 1.0 binary compiler (`--target wasm`).
//!
//! Emits:
//! - `module.wasm`: spec-compliant binary WebAssembly exporting all pure Smoke
//!   scalar functions (`Int` -> i64, `Float` -> f64, `Bool` -> i32) plus linear
//!   memory vector kernels (`__ae_sum_f64`, `__ae_dot_f64`, `__ae_sum_i64`).
//! - `module.mjs`: universal ESM loader for Browser, Edge Workers, Bun and Node.
//! - `module.d.ts`: generated TypeScript declarations.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::ast::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WTy {
    I32,
    I64,
    F64,
    Void,
}

impl WTy {
    fn byte(self) -> u8 {
        match self {
            WTy::I32 => 0x7F,
            WTy::I64 => 0x7E,
            WTy::F64 => 0x7C,
            WTy::Void => 0x40,
        }
    }
}

fn map_type(ty: &TypeExpr) -> Option<WTy> {
    match ty.name.as_str() {
        "Int" => Some(WTy::I64),
        "Float" => Some(WTy::F64),
        "Bool" => Some(WTy::I32),
        "Void" => Some(WTy::Void),
        _ => None,
    }
}

fn uleb(out: &mut Vec<u8>, mut v: u32) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn sleb(out: &mut Vec<u8>, mut v: i64) {
    loop {
        let mut b = (v & 0x7F) as u8;
        v >>= 7;
        let done = (v == 0 && (b & 0x40) == 0) || (v == -1 && (b & 0x40) != 0);
        if !done {
            b |= 0x80;
        }
        out.push(b);
        if done {
            break;
        }
    }
}

fn section(out: &mut Vec<u8>, id: u8, payload: &[u8]) {
    out.push(id);
    uleb(out, payload.len() as u32);
    out.extend_from_slice(payload);
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    uleb(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

struct FnSig {
    idx: u32,
    params: Vec<WTy>,
    ret: WTy,
}

pub struct WasmBundle {
    pub wasm: Vec<u8>,
    pub loader_mjs: String,
    pub types_dts: String,
}

pub fn emit_wasm(program: &Program) -> Result<WasmBundle, String> {
    // Collect pure scalar functions eligible for WASM compilation.
    let mut fns: Vec<&FnDecl> = Vec::new();
    let mut sig_map: HashMap<String, FnSig> = HashMap::new();
    let mut consts: HashMap<String, (ExprKind, WTy)> = HashMap::new();

    for item in &program.items {
        if let Item::Const(c) = item {
            match &c.value.kind {
                ExprKind::Int(_) => {
                    consts.insert(c.name.clone(), (c.value.kind.clone(), WTy::I64));
                }
                ExprKind::Float(_) => {
                    consts.insert(c.name.clone(), (c.value.kind.clone(), WTy::F64));
                }
                ExprKind::Bool(_) => {
                    consts.insert(c.name.clone(), (c.value.kind.clone(), WTy::I32));
                }
                _ => {}
            }
        }
    }

    for item in &program.items {
        let Item::Fn(f) = item else { continue };
        if f.extern_from.is_some()
            || !f.uses.is_empty()
            || !f.type_params.is_empty()
            || f.name == "main"
        {
            continue;
        }
        let mut params = Vec::with_capacity(f.params.len());
        let mut ok = true;
        for p in &f.params {
            match map_type(&p.ty) {
                Some(t) if t != WTy::Void => params.push(t),
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            continue;
        }
        let ret = match &f.return_type {
            Some(t) => match map_type(t) {
                Some(wt) => wt,
                None => continue,
            },
            None => WTy::Void,
        };
        let idx = fns.len() as u32;
        sig_map.insert(f.name.clone(), FnSig { idx, params, ret });
        fns.push(f);
    }

    // Compile each eligible function body; skip any fn that uses non-scalar features (e.g. strings/print).
    let mut compiled: Vec<(&FnDecl, Vec<WTy>, WTy, Vec<u8>)> = Vec::new();
    // Re-index only functions whose bodies successfully compile so indices stay dense.
    let mut valid_indices: Vec<usize> = Vec::new();
    for (i, f) in fns.iter().enumerate() {
        let sig = &sig_map[&f.name];
        let mut emitter = FnEmitter::new(&sig_map, &consts, sig.ret);
        if emitter.compile_fn(f).is_ok() {
            valid_indices.push(i);
        }
    }
    if valid_indices.len() != fns.len() {
        // Rebuild dense index map for only compilable functions.
        let kept: Vec<&FnDecl> = valid_indices.iter().map(|&i| fns[i]).collect();
        fns = kept;
        sig_map.clear();
        for (i, f) in fns.iter().enumerate() {
            let params: Vec<WTy> = f.params.iter().map(|p| map_type(&p.ty).unwrap()).collect();
            let ret = f
                .return_type
                .as_ref()
                .and_then(map_type)
                .unwrap_or(WTy::Void);
            sig_map.insert(
                f.name.clone(),
                FnSig {
                    idx: i as u32,
                    params,
                    ret,
                },
            );
        }
    }

    for f in &fns {
        let sig = &sig_map[&f.name];
        let mut emitter = FnEmitter::new(&sig_map, &consts, sig.ret);
        let body = emitter.compile_fn(f)?;
        compiled.push((f, sig.params.clone(), sig.ret, body));
    }

    // Built-in zero-copy linear-memory vector kernels appended after user functions:
    // 1. __ae_sum_f64(ptr: i32, len: i32) -> f64
    // 2. __ae_dot_f64(a: i32, b: i32, len: i32) -> f64
    // 3. __ae_sum_i64(ptr: i32, len: i32) -> i64
    let builtins: Vec<(&str, Vec<WTy>, WTy, Vec<u8>)> = vec![
        (
            "__ae_sum_f64",
            vec![WTy::I32, WTy::I32],
            WTy::F64,
            emit_kernel_sum_f64(),
        ),
        (
            "__ae_dot_f64",
            vec![WTy::I32, WTy::I32, WTy::I32],
            WTy::F64,
            emit_kernel_dot_f64(),
        ),
        (
            "__ae_sum_i64",
            vec![WTy::I32, WTy::I32],
            WTy::I64,
            emit_kernel_sum_i64(),
        ),
    ];

    let total_fns = compiled.len() + builtins.len();

    // Assemble WebAssembly 1.0 binary
    let mut wasm = vec![0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00];

    // Section 1: Type section
    let mut type_sec = Vec::new();
    uleb(&mut type_sec, total_fns as u32);
    for (_, params, ret, _) in &compiled {
        type_sec.push(0x60);
        uleb(&mut type_sec, params.len() as u32);
        for p in params {
            type_sec.push(p.byte());
        }
        if *ret == WTy::Void {
            type_sec.push(0);
        } else {
            type_sec.push(1);
            type_sec.push(ret.byte());
        }
    }
    for (_, params, ret, _) in &builtins {
        type_sec.push(0x60);
        uleb(&mut type_sec, params.len() as u32);
        for p in params {
            type_sec.push(p.byte());
        }
        type_sec.push(1);
        type_sec.push(ret.byte());
    }
    section(&mut wasm, 1, &type_sec);

    // Section 3: Function section (1:1 with type indices)
    let mut fn_sec = Vec::new();
    uleb(&mut fn_sec, total_fns as u32);
    for i in 0..total_fns {
        uleb(&mut fn_sec, i as u32);
    }
    section(&mut wasm, 3, &fn_sec);

    // Section 5: Memory section (1 memory, min 16 pages = 1 MiB)
    let mut mem_sec = Vec::new();
    uleb(&mut mem_sec, 1);
    mem_sec.push(0x00); // no max limit
    uleb(&mut mem_sec, 16);
    section(&mut wasm, 5, &mem_sec);

    // Section 7: Export section (memory + all functions)
    let mut exp_sec = Vec::new();
    uleb(&mut exp_sec, (1 + total_fns) as u32);
    write_str(&mut exp_sec, "memory");
    exp_sec.push(0x02); // memory
    uleb(&mut exp_sec, 0);
    for (i, (f, _, _, _)) in compiled.iter().enumerate() {
        write_str(&mut exp_sec, &f.name);
        exp_sec.push(0x00); // func
        uleb(&mut exp_sec, i as u32);
    }
    for (j, (name, _, _, _)) in builtins.iter().enumerate() {
        write_str(&mut exp_sec, name);
        exp_sec.push(0x00);
        uleb(&mut exp_sec, (compiled.len() + j) as u32);
    }
    section(&mut wasm, 7, &exp_sec);

    // Section 10: Code section
    let mut code_sec = Vec::new();
    uleb(&mut code_sec, total_fns as u32);
    for (_, _, _, body) in &compiled {
        uleb(&mut code_sec, body.len() as u32);
        code_sec.extend_from_slice(body);
    }
    for (_, _, _, body) in &builtins {
        uleb(&mut code_sec, body.len() as u32);
        code_sec.extend_from_slice(body);
    }
    section(&mut wasm, 10, &code_sec);

    // Emit universal ESM loader + TypeScript types
    let mut wrappers = String::new();
    let mut dts = String::from("// Generated by Smoke WASM target\nexport interface SmokeWasmModule {\n  memory: WebAssembly.Memory;\n  raw: Record<string, Function>;\n  sumF64(values: Float64Array): number;\n  dotF64(a: Float64Array, b: Float64Array): number;\n  sumI64(values: BigInt64Array): bigint;\n");
    for (f, params, ret, _) in &compiled {
        let js_params: Vec<String> = f.params.iter().map(|p| p.name.clone()).collect();
        let call_args: Vec<String> = f
            .params
            .iter()
            .zip(params.iter())
            .map(|(p, t)| match t {
                WTy::I64 => format!("BigInt(Math.trunc({}))", p.name),
                WTy::I32 => format!("({} ? 1 : 0)", p.name),
                WTy::F64 => format!("Number({})", p.name),
                WTy::Void => p.name.clone(),
            })
            .collect();
        let call = format!("raw.{}({})", f.name, call_args.join(", "));
        let wrapped_ret = match ret {
            WTy::I64 => format!("Number({call})"),
            WTy::I32 => format!("Boolean({call})"),
            WTy::F64 => call,
            WTy::Void => call,
        };
        wrappers.push_str(&format!(
            "    {}({}) {{ return {}; }},\n",
            f.name,
            js_params.join(", "),
            wrapped_ret
        ));
        let ts_params: Vec<String> = f
            .params
            .iter()
            .zip(params.iter())
            .map(|(p, t)| {
                let ts_t = match t {
                    WTy::I32 => "boolean",
                    WTy::I64 | WTy::F64 => "number",
                    WTy::Void => "void",
                };
                format!("{}: {ts_t}", p.name)
            })
            .collect();
        let ts_ret = match ret {
            WTy::I32 => "boolean",
            WTy::I64 | WTy::F64 => "number",
            WTy::Void => "void",
        };
        dts.push_str(&format!(
            "  {}({}): {ts_ret};\n",
            f.name,
            ts_params.join(", ")
        ));
    }
    dts.push_str("}\nexport function loadWasm(source?: BufferSource | URL | string): Promise<SmokeWasmModule>;\n");

    let loader_mjs = format!(
        r#"// Generated by Smoke WebAssembly compiler (0 external dependencies)
async function readBytes(source) {{
  if (source instanceof Uint8Array || source instanceof ArrayBuffer) return source;
  const target = source ?? new URL("./module.wasm", import.meta.url);
  if (typeof process !== "undefined" && process.versions?.node && (target instanceof URL ? target.protocol === "file:" : !String(target).startsWith("http"))) {{
    const fs = await import("node:fs/promises");
    return fs.readFile(target);
  }}
  const res = await fetch(target);
  if (!res.ok) throw new Error(`Failed to fetch WASM module: ${{res.status}}`);
  return res.arrayBuffer();
}}

export async function loadWasm(source) {{
  const bytes = await readBytes(source);
  const {{ instance }} = await WebAssembly.instantiate(bytes, {{}});
  const raw = instance.exports;
  const memory = raw.memory;
  function ensureBytes(needed) {{
    if (memory.buffer.byteLength < needed) {{
      const pages = Math.ceil((needed - memory.buffer.byteLength) / 65536);
      memory.grow(pages);
    }}
  }}
  return {{
    memory,
    raw,
    sumF64(values) {{
      const n = values.length;
      ensureBytes(n * 8);
      new Float64Array(memory.buffer, 0, n).set(values);
      return raw.__ae_sum_f64(0, n);
    }},
    dotF64(a, b) {{
      const n = Math.min(a.length, b.length);
      ensureBytes(n * 16);
      new Float64Array(memory.buffer, 0, n).set(a.subarray(0, n));
      new Float64Array(memory.buffer, n * 8, n).set(b.subarray(0, n));
      return raw.__ae_dot_f64(0, n * 8, n);
    }},
    sumI64(values) {{
      const n = values.length;
      ensureBytes(n * 8);
      new BigInt64Array(memory.buffer, 0, n).set(values);
      return raw.__ae_sum_i64(0, n);
    }},
{wrappers}  }};
}}
"#
    );

    Ok(WasmBundle {
        wasm,
        loader_mjs,
        types_dts: dts,
    })
}

pub fn build_wasm(program: &Program, out_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let bundle = emit_wasm(program)?;
    let dir = out_dir.join("wasm");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let wasm_path = dir.join("module.wasm");
    let loader_path = dir.join("module.mjs");
    let dts_path = dir.join("module.d.ts");
    fs::write(&wasm_path, &bundle.wasm).map_err(|e| e.to_string())?;
    fs::write(&loader_path, &bundle.loader_mjs).map_err(|e| e.to_string())?;
    fs::write(&dts_path, &bundle.types_dts).map_err(|e| e.to_string())?;
    Ok(vec![wasm_path, loader_path, dts_path])
}

/// Built-in kernel: `__ae_sum_f64(ptr: i32, len: i32) -> f64`
fn emit_kernel_sum_f64() -> Vec<u8> {
    // locals: 0=ptr(i32), 1=len(i32), 2=i(i32), 3=acc(f64)
    let mut b = Vec::new();
    uleb(&mut b, 2); // 2 local decl groups
    uleb(&mut b, 1);
    b.push(WTy::I32.byte());
    uleb(&mut b, 1);
    b.push(WTy::F64.byte());

    b.push(0x02);
    b.push(0x40); // block
    b.push(0x03);
    b.push(0x40); // loop
    b.push(0x20);
    uleb(&mut b, 2); // local.get i
    b.push(0x20);
    uleb(&mut b, 1); // local.get len
    b.push(0x4E); // i32.ge_s
    b.push(0x0D);
    uleb(&mut b, 1); // br_if 1 (break)
    b.push(0x20);
    uleb(&mut b, 3); // local.get acc
    b.push(0x20);
    uleb(&mut b, 0); // local.get ptr
    b.push(0x20);
    uleb(&mut b, 2); // local.get i
    b.push(0x41);
    sleb(&mut b, 3); // i32.const 3
    b.push(0x74); // i32.shl (i * 8)
    b.push(0x6A); // i32.add
    b.push(0x2B);
    uleb(&mut b, 3);
    uleb(&mut b, 0); // f64.load align=3 offset=0
    b.push(0xA0); // f64.add
    b.push(0x21);
    uleb(&mut b, 3); // local.set acc
    b.push(0x20);
    uleb(&mut b, 2);
    b.push(0x41);
    sleb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    uleb(&mut b, 2);
    b.push(0x0C);
    uleb(&mut b, 0); // br 0
    b.push(0x0B); // end loop
    b.push(0x0B); // end block
    b.push(0x20);
    uleb(&mut b, 3); // local.get acc
    b.push(0x0B); // end func
    b
}

/// Built-in kernel: `__ae_dot_f64(a: i32, b: i32, len: i32) -> f64`
fn emit_kernel_dot_f64() -> Vec<u8> {
    // locals: 0=a(i32), 1=b(i32), 2=len(i32), 3=i(i32), 4=acc(f64)
    let mut b = Vec::new();
    uleb(&mut b, 2);
    uleb(&mut b, 1);
    b.push(WTy::I32.byte());
    uleb(&mut b, 1);
    b.push(WTy::F64.byte());

    b.push(0x02);
    b.push(0x40);
    b.push(0x03);
    b.push(0x40);
    b.push(0x20);
    uleb(&mut b, 3);
    b.push(0x20);
    uleb(&mut b, 2);
    b.push(0x4E);
    b.push(0x0D);
    uleb(&mut b, 1);
    b.push(0x20);
    uleb(&mut b, 4); // acc
                     // load a[i]
    b.push(0x20);
    uleb(&mut b, 0);
    b.push(0x20);
    uleb(&mut b, 3);
    b.push(0x41);
    sleb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x2B);
    uleb(&mut b, 3);
    uleb(&mut b, 0);
    // load b[i]
    b.push(0x20);
    uleb(&mut b, 1);
    b.push(0x20);
    uleb(&mut b, 3);
    b.push(0x41);
    sleb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x2B);
    uleb(&mut b, 3);
    uleb(&mut b, 0);
    b.push(0xA2); // f64.mul
    b.push(0xA0); // f64.add
    b.push(0x21);
    uleb(&mut b, 4);
    b.push(0x20);
    uleb(&mut b, 3);
    b.push(0x41);
    sleb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    uleb(&mut b, 3);
    b.push(0x0C);
    uleb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x20);
    uleb(&mut b, 4);
    b.push(0x0B);
    b
}

/// Built-in kernel: `__ae_sum_i64(ptr: i32, len: i32) -> i64`
fn emit_kernel_sum_i64() -> Vec<u8> {
    // locals: 0=ptr(i32), 1=len(i32), 2=i(i32), 3=acc(i64)
    let mut b = Vec::new();
    uleb(&mut b, 2);
    uleb(&mut b, 1);
    b.push(WTy::I32.byte());
    uleb(&mut b, 1);
    b.push(WTy::I64.byte());

    b.push(0x02);
    b.push(0x40);
    b.push(0x03);
    b.push(0x40);
    b.push(0x20);
    uleb(&mut b, 2);
    b.push(0x20);
    uleb(&mut b, 1);
    b.push(0x4E);
    b.push(0x0D);
    uleb(&mut b, 1);
    b.push(0x20);
    uleb(&mut b, 3);
    b.push(0x20);
    uleb(&mut b, 0);
    b.push(0x20);
    uleb(&mut b, 2);
    b.push(0x41);
    sleb(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    b.push(0x29);
    uleb(&mut b, 3);
    uleb(&mut b, 0); // i64.load
    b.push(0x7C); // i64.add
    b.push(0x21);
    uleb(&mut b, 3);
    b.push(0x20);
    uleb(&mut b, 2);
    b.push(0x41);
    sleb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    uleb(&mut b, 2);
    b.push(0x0C);
    uleb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);
    b.push(0x20);
    uleb(&mut b, 3);
    b.push(0x0B);
    b
}

struct FnEmitter<'a> {
    sigs: &'a HashMap<String, FnSig>,
    consts: &'a HashMap<String, (ExprKind, WTy)>,
    locals: HashMap<String, (u32, WTy)>,
    extra_locals: Vec<WTy>,
    param_count: u32,
    code: Vec<u8>,
    ctrl_depth: usize,
    loops: Vec<(usize, usize)>, // (break_target_depth, continue_target_depth)
    ret_ty: WTy,
}

impl<'a> FnEmitter<'a> {
    fn new(
        sigs: &'a HashMap<String, FnSig>,
        consts: &'a HashMap<String, (ExprKind, WTy)>,
        ret_ty: WTy,
    ) -> Self {
        Self {
            sigs,
            consts,
            locals: HashMap::new(),
            extra_locals: Vec::new(),
            param_count: 0,
            code: Vec::new(),
            ctrl_depth: 0,
            loops: Vec::new(),
            ret_ty,
        }
    }

    fn alloc_local(&mut self, name: Option<&str>, ty: WTy) -> u32 {
        let idx = self.param_count + self.extra_locals.len() as u32;
        self.extra_locals.push(ty);
        if let Some(n) = name {
            self.locals.insert(n.to_string(), (idx, ty));
        }
        idx
    }

    fn compile_fn(&mut self, f: &FnDecl) -> Result<Vec<u8>, String> {
        for (i, p) in f.params.iter().enumerate() {
            let wt = map_type(&p.ty).ok_or_else(|| format!("unsupported wasm param {}", p.name))?;
            self.locals.insert(p.name.clone(), (i as u32, wt));
        }
        self.param_count = f.params.len() as u32;

        let produced = self.emit_block(&f.body, self.ret_ty != WTy::Void)?;
        if self.ret_ty != WTy::Void && !produced {
            // Unreachable fallback value so WASM validator is satisfied if all paths returned
            match self.ret_ty {
                WTy::I64 => {
                    self.code.push(0x42);
                    sleb(&mut self.code, 0);
                }
                WTy::F64 => {
                    self.code.push(0x44);
                    self.code.extend_from_slice(&0.0f64.to_le_bytes());
                }
                WTy::I32 => {
                    self.code.push(0x41);
                    sleb(&mut self.code, 0);
                }
                WTy::Void => {}
            }
        }
        self.code.push(0x0B); // end function

        let mut body = Vec::new();
        uleb(&mut body, self.extra_locals.len() as u32);
        for ty in &self.extra_locals {
            uleb(&mut body, 1);
            body.push(ty.byte());
        }
        body.extend_from_slice(&self.code);
        Ok(body)
    }

    fn emit_block(&mut self, block: &Block, want_tail: bool) -> Result<bool, String> {
        let saved = self.locals.clone();
        let mut produced_tail = false;
        let last = block.stmts.len().saturating_sub(1);
        for (pos, stmt) in block.stmts.iter().enumerate() {
            let is_tail = want_tail && pos == last;
            match stmt {
                Stmt::Let { name, value, .. } => {
                    let ty = self.emit_expr(value)?;
                    if ty == WTy::Void {
                        return Err("void let binding".into());
                    }
                    let idx = self.alloc_local(Some(name), ty);
                    self.code.push(0x21); // local.set
                    uleb(&mut self.code, idx);
                }
                Stmt::Assign { target, value, .. } => {
                    let ExprKind::Ident(name) = &target.kind else {
                        return Err("unsupported assign target".into());
                    };
                    let (idx, expected) = *self
                        .locals
                        .get(name.as_str())
                        .ok_or_else(|| format!("unknown local {name}"))?;
                    let got = self.emit_expr(value)?;
                    self.coerce(got, expected)?;
                    self.code.push(0x21);
                    uleb(&mut self.code, idx);
                }
                Stmt::While { cond, body, .. } => {
                    // block { loop { !cond -> br_if 1; body; br 0 } }
                    self.code.push(0x02);
                    self.code.push(0x40);
                    let break_depth = self.ctrl_depth;
                    self.ctrl_depth += 1;

                    self.code.push(0x03);
                    self.code.push(0x40);
                    let cont_depth = self.ctrl_depth;
                    self.ctrl_depth += 1;
                    self.loops.push((break_depth, cont_depth));

                    let ct = self.emit_expr(cond)?;
                    if ct != WTy::I32 {
                        return Err("while cond must be Bool".into());
                    }
                    self.code.push(0x45); // i32.eqz
                    self.code.push(0x0D); // br_if
                    uleb(&mut self.code, 1);

                    let _ = self.emit_block(body, false)?;
                    self.code.push(0x0C); // br 0 (loop)
                    uleb(&mut self.code, 0);

                    self.loops.pop();
                    self.ctrl_depth -= 2;
                    self.code.push(0x0B); // end loop
                    self.code.push(0x0B); // end block
                }
                Stmt::For {
                    var, iter, body, ..
                } => {
                    let ExprKind::Binary { left, op, right } = &iter.kind else {
                        return Err("wasm for supports ranges".into());
                    };
                    let inclusive = match op {
                        BinaryOp::Range => false,
                        BinaryOp::RangeInclusive => true,
                        _ => return Err("wasm for supports ranges".into()),
                    };
                    let lt = self.emit_expr(left)?;
                    self.coerce(lt, WTy::I64)?;
                    let var_idx = self.alloc_local(Some(var), WTy::I64);
                    self.code.push(0x21);
                    uleb(&mut self.code, var_idx);

                    let rt = self.emit_expr(right)?;
                    self.coerce(rt, WTy::I64)?;
                    let end_idx = self.alloc_local(None, WTy::I64);
                    self.code.push(0x21);
                    uleb(&mut self.code, end_idx);

                    // block { loop { cond_exit; block { body }; var += 1; br 0 } }
                    self.code.push(0x02);
                    self.code.push(0x40);
                    let break_depth = self.ctrl_depth;
                    self.ctrl_depth += 1;

                    self.code.push(0x03);
                    self.code.push(0x40);
                    self.ctrl_depth += 1;

                    self.code.push(0x20);
                    uleb(&mut self.code, var_idx);
                    self.code.push(0x20);
                    uleb(&mut self.code, end_idx);
                    self.code.push(if inclusive { 0x55 } else { 0x59 }); // gt_s / ge_s
                    self.code.push(0x0D);
                    uleb(&mut self.code, 1);

                    // Inner block so `continue` jumps to increment step
                    self.code.push(0x02);
                    self.code.push(0x40);
                    let cont_depth = self.ctrl_depth;
                    self.ctrl_depth += 1;
                    self.loops.push((break_depth, cont_depth));

                    let _ = self.emit_block(body, false)?;

                    self.loops.pop();
                    self.ctrl_depth -= 1;
                    self.code.push(0x0B); // end continue-block

                    // var = var + 1
                    self.code.push(0x20);
                    uleb(&mut self.code, var_idx);
                    self.code.push(0x42);
                    sleb(&mut self.code, 1);
                    self.code.push(0x7C); // i64.add
                    self.code.push(0x21);
                    uleb(&mut self.code, var_idx);

                    self.code.push(0x0C);
                    uleb(&mut self.code, 0);
                    self.ctrl_depth -= 2;
                    self.code.push(0x0B);
                    self.code.push(0x0B);
                }
                Stmt::Break(_) => {
                    let &(break_depth, _) = self.loops.last().ok_or("break outside loop")?;
                    let rel = (self.ctrl_depth - 1 - break_depth) as u32;
                    self.code.push(0x0C);
                    uleb(&mut self.code, rel);
                }
                Stmt::Continue(_) => {
                    let &(_, cont_depth) = self.loops.last().ok_or("continue outside loop")?;
                    let rel = (self.ctrl_depth - 1 - cont_depth) as u32;
                    self.code.push(0x0C);
                    uleb(&mut self.code, rel);
                }
                Stmt::Return { value, .. } => {
                    if let Some(v) = value {
                        let got = self.emit_expr(v)?;
                        self.coerce(got, self.ret_ty)?;
                    }
                    self.code.push(0x0F); // return
                }
                Stmt::Expr(e) => {
                    let ty = self.emit_expr(e)?;
                    if is_tail && ty != WTy::Void {
                        self.coerce(ty, self.ret_ty)?;
                        produced_tail = true;
                    } else if ty != WTy::Void {
                        self.code.push(0x1A); // drop
                    }
                }
                _ => return Err("unsupported wasm statement".into()),
            }
        }
        self.locals = saved;
        Ok(produced_tail)
    }

    fn coerce(&mut self, got: WTy, expected: WTy) -> Result<(), String> {
        if got == expected {
            return Ok(());
        }
        if got == WTy::I64 && expected == WTy::F64 {
            self.code.push(0xB9); // f64.convert_i64_s
            return Ok(());
        }
        Err(format!(
            "type mismatch in wasm: got {got:?}, expected {expected:?}"
        ))
    }

    fn infer_expr_ty(&self, expr: &Expr) -> Result<WTy, String> {
        match &expr.kind {
            ExprKind::Int(_) => Ok(WTy::I64),
            ExprKind::Float(_) => Ok(WTy::F64),
            ExprKind::Bool(_) => Ok(WTy::I32),
            ExprKind::Ident(n) => {
                if let Some(&(_, ty)) = self.locals.get(n.as_str()) {
                    Ok(ty)
                } else if let Some(&(_, ty)) = self.consts.get(n.as_str()) {
                    Ok(ty)
                } else {
                    Err(format!("unknown ident {n}"))
                }
            }
            ExprKind::Unary { op, expr } => match op {
                UnaryOp::Not => Ok(WTy::I32),
                UnaryOp::Neg => self.infer_expr_ty(expr),
            },
            ExprKind::Binary { left, op, right } => match op {
                BinaryOp::Eq
                | BinaryOp::Neq
                | BinaryOp::Lt
                | BinaryOp::LtEq
                | BinaryOp::Gt
                | BinaryOp::GtEq
                | BinaryOp::And
                | BinaryOp::Or => Ok(WTy::I32),
                BinaryOp::Div => Ok(WTy::F64),
                _ => {
                    let lt = self.infer_expr_ty(left)?;
                    let rt = self.infer_expr_ty(right)?;
                    if lt == WTy::F64 || rt == WTy::F64 {
                        Ok(WTy::F64)
                    } else {
                        Ok(WTy::I64)
                    }
                }
            },
            ExprKind::Call { callee, .. } => {
                let ExprKind::Ident(n) = &callee.kind else {
                    return Err("unsupported call".into());
                };
                Ok(self
                    .sigs
                    .get(n)
                    .ok_or_else(|| format!("unknown fn {n}"))?
                    .ret)
            }
            ExprKind::If {
                then_block,
                else_block,
                ..
            } => {
                if else_block.is_some() {
                    if let Some(Stmt::Expr(e)) = then_block.stmts.last() {
                        return self.infer_expr_ty(e);
                    }
                }
                Ok(WTy::Void)
            }
            _ => Err("unsupported wasm expr".into()),
        }
    }

    fn emit_expr(&mut self, expr: &Expr) -> Result<WTy, String> {
        match &expr.kind {
            ExprKind::Int(n) => {
                self.code.push(0x42);
                sleb(&mut self.code, *n);
                Ok(WTy::I64)
            }
            ExprKind::Float(f) => {
                self.code.push(0x44);
                self.code.extend_from_slice(&f.to_le_bytes());
                Ok(WTy::F64)
            }
            ExprKind::Bool(b) => {
                self.code.push(0x41);
                sleb(&mut self.code, if *b { 1 } else { 0 });
                Ok(WTy::I32)
            }
            ExprKind::Ident(name) => {
                if let Some(&(idx, ty)) = self.locals.get(name.as_str()) {
                    self.code.push(0x20); // local.get
                    uleb(&mut self.code, idx);
                    Ok(ty)
                } else if let Some((lit, _)) = self.consts.get(name.as_str()) {
                    let fake = Expr {
                        kind: lit.clone(),
                        span: expr.span,
                    };
                    self.emit_expr(&fake)
                } else {
                    Err(format!("unknown ident {name}"))
                }
            }
            ExprKind::Unary { op, expr: inner } => match op {
                UnaryOp::Not => {
                    let t = self.emit_expr(inner)?;
                    if t != WTy::I32 {
                        return Err("not expects Bool".into());
                    }
                    self.code.push(0x45); // i32.eqz
                    Ok(WTy::I32)
                }
                UnaryOp::Neg => {
                    let ty = self.infer_expr_ty(inner)?;
                    if ty == WTy::F64 {
                        self.emit_expr(inner)?;
                        self.code.push(0x9A); // f64.neg
                        Ok(WTy::F64)
                    } else {
                        self.code.push(0x42);
                        sleb(&mut self.code, 0);
                        let t = self.emit_expr(inner)?;
                        self.coerce(t, WTy::I64)?;
                        self.code.push(0x7D); // i64.sub
                        Ok(WTy::I64)
                    }
                }
            },
            ExprKind::Binary { left, op, right } => {
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    // Short-circuit boolean evaluation using WASM if/else
                    let lt = self.emit_expr(left)?;
                    if lt != WTy::I32 {
                        return Err("logical op expects Bool".into());
                    }
                    self.code.push(0x04);
                    self.code.push(WTy::I32.byte());
                    self.ctrl_depth += 1;
                    if *op == BinaryOp::And {
                        let rt = self.emit_expr(right)?;
                        if rt != WTy::I32 {
                            return Err("logical op expects Bool".into());
                        }
                        self.code.push(0x05);
                        self.code.push(0x41);
                        sleb(&mut self.code, 0);
                    } else {
                        self.code.push(0x41);
                        sleb(&mut self.code, 1);
                        self.code.push(0x05);
                        let rt = self.emit_expr(right)?;
                        if rt != WTy::I32 {
                            return Err("logical op expects Bool".into());
                        }
                    }
                    self.ctrl_depth -= 1;
                    self.code.push(0x0B);
                    return Ok(WTy::I32);
                }

                let lt_guess = self.infer_expr_ty(left)?;
                let rt_guess = self.infer_expr_ty(right)?;
                // Dividing always gives a Float: 7 / 2 is 3.5.
                let op_ty = if lt_guess == WTy::F64 || rt_guess == WTy::F64 || *op == BinaryOp::Div
                {
                    WTy::F64
                } else if lt_guess == WTy::I32 && rt_guess == WTy::I32 {
                    WTy::I32
                } else {
                    WTy::I64
                };

                let lt = self.emit_expr(left)?;
                self.coerce(lt, op_ty)?;
                let rt = self.emit_expr(right)?;
                self.coerce(rt, op_ty)?;

                let (opcode, res_ty) = match (op_ty, op) {
                    (WTy::I64, BinaryOp::Add) => (0x7C, WTy::I64),
                    (WTy::I64, BinaryOp::Sub) => (0x7D, WTy::I64),
                    (WTy::I64, BinaryOp::Mul) => (0x7E, WTy::I64),
                    (WTy::I64, BinaryOp::Mod) => (0x81, WTy::I64),
                    (WTy::I64, BinaryOp::Eq) => (0x51, WTy::I32),
                    (WTy::I64, BinaryOp::Neq) => (0x52, WTy::I32),
                    (WTy::I64, BinaryOp::Lt) => (0x53, WTy::I32),
                    (WTy::I64, BinaryOp::Gt) => (0x55, WTy::I32),
                    (WTy::I64, BinaryOp::LtEq) => (0x57, WTy::I32),
                    (WTy::I64, BinaryOp::GtEq) => (0x59, WTy::I32),
                    (WTy::F64, BinaryOp::Add) => (0xA0, WTy::F64),
                    (WTy::F64, BinaryOp::Sub) => (0xA1, WTy::F64),
                    (WTy::F64, BinaryOp::Mul) => (0xA2, WTy::F64),
                    (WTy::F64, BinaryOp::Div) => (0xA3, WTy::F64),
                    (WTy::F64, BinaryOp::Eq) => (0x61, WTy::I32),
                    (WTy::F64, BinaryOp::Neq) => (0x62, WTy::I32),
                    (WTy::F64, BinaryOp::Lt) => (0x63, WTy::I32),
                    (WTy::F64, BinaryOp::Gt) => (0x64, WTy::I32),
                    (WTy::F64, BinaryOp::LtEq) => (0x65, WTy::I32),
                    (WTy::F64, BinaryOp::GtEq) => (0x66, WTy::I32),
                    (WTy::I32, BinaryOp::Eq) => (0x46, WTy::I32),
                    (WTy::I32, BinaryOp::Neq) => (0x47, WTy::I32),
                    _ => return Err(format!("unsupported wasm binary op {op:?} on {op_ty:?}")),
                };
                self.code.push(opcode);
                Ok(res_ty)
            }
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let res_ty = self.infer_expr_ty(expr)?;
                let ct = self.emit_expr(cond)?;
                if ct != WTy::I32 {
                    return Err("if cond must be Bool".into());
                }
                self.code.push(0x04); // if
                self.code.push(res_ty.byte());
                self.ctrl_depth += 1;

                let want_val = res_ty != WTy::Void;
                let saved_ret = self.ret_ty;
                if want_val {
                    self.ret_ty = res_ty;
                }
                let _ = self.emit_block(then_block, want_val)?;
                if let Some(eb) = else_block {
                    self.code.push(0x05); // else
                    let _ = self.emit_block(eb, want_val)?;
                }
                self.ret_ty = saved_ret;

                self.ctrl_depth -= 1;
                self.code.push(0x0B); // end if
                Ok(res_ty)
            }
            ExprKind::Call { callee, args } => {
                let ExprKind::Ident(fn_name) = &callee.kind else {
                    return Err("unsupported wasm call".into());
                };
                if args.iter().any(|a| a.name.is_some()) {
                    return Err("named args unsupported in wasm".into());
                }
                let sig = self
                    .sigs
                    .get(fn_name)
                    .ok_or_else(|| format!("unknown wasm fn {fn_name}"))?;
                if sig.params.len() != args.len() {
                    return Err("arity mismatch".into());
                }
                for (a, &expected) in args.iter().zip(sig.params.iter()) {
                    let got = self.emit_expr(&a.value)?;
                    self.coerce(got, expected)?;
                }
                self.code.push(0x10); // call
                uleb(&mut self.code, sig.idx);
                Ok(sig.ret)
            }
            _ => Err("unsupported wasm expression".into()),
        }
    }
}
