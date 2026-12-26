//! Zero-toolchain direct native machine-code compiler (`--target bin`).
//!
//! Compiles Smoke `.smoke` AST directly into standalone native executable binaries
//! with **ZERO external toolchain** (no `clang`, no `gcc`, no `rustc`, no `ld`, no `codesign`):
//! - macOS Apple Silicon (`aarch64-apple-darwin`): ARM64 Mach-O with pure-Rust SHA-256 ad-hoc
//!   `LC_CODE_SIGNATURE` (`CS_ADHOC | CS_LINKER_SIGNED`).
//! - Linux x86_64 (`x86_64-unknown-linux-gnu`): Static x86_64 ELF64 executable using raw Linux syscalls.
//! - Linux ARM64 (`aarch64-unknown-linux-gnu`): Static ARM64 ELF64 executable using raw Linux syscalls.
//! - Windows x86_64 (`x86_64-pc-windows-msvc`/`gnu`): Minimal PE32+ `.exe` importing only
//!   `KERNEL32.dll` (`GetStdHandle`, `WriteFile`, `ExitProcess`).
//!
//! Supports pure console/compute programs with `Int`, `Float`, `Bool`, `String` literals,
//! top-level `let` constants, recursion, multi-function calls (up to 6 args), `let`/`let mut`
//! (register-allocated in callee-saved hardware registers), arithmetic (`+ - * / %`) with
//! constant-divisor magic-number strength reduction, FP math (`floor()`, `ceil()`, `math.sqrt()`,
//! `abs()`, `min()`, `max()`), comparisons with fused branch emission, short-circuit `&&`/`||`, `if`/`else`,
//! `while`, `for i in a..b` / `a..=b`, `break`/`continue`, `return`, and `print(...)`.

use super::console;
use super::refused;
use super::whole::may_overflow;
use crate::ast::{
    BinaryOp, Block, CallArg, ConstDecl, Expr, ExprKind, FnDecl, Item, Program, Stmt, TypeExpr,
    UnaryOp,
};
use crate::span::Span;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// The refused place says the rest: see `refused`.
const BIN_LIMIT: &str = "The bin target compiles console programs made of functions with Int, Float and Bool values. Use --target c, --target native or --target console for the rest of the language.";

/// Every variable of a function has its own place, and there are not that many.
fn crowded(span: Span) -> &'static str {
    let why = "this function has too many variables for this target";
    refused::because(span, why.to_string());
    BIN_LIMIT
}

/// A statement this target cannot compile.
fn refuse(stmt: &Stmt) -> &'static str {
    refused::because(crate::constants::stmt_span(stmt), String::new());
    BIN_LIMIT
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeArch {
    MacOsArm64,
    LinuxX86_64,
    LinuxArm64,
    WindowsX86_64,
}

impl NativeArch {
    pub fn host() -> Result<Self, &'static str> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            Ok(NativeArch::MacOsArm64)
        }
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        {
            Ok(NativeArch::LinuxX86_64)
        }
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        {
            Ok(NativeArch::LinuxArm64)
        }
        #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
        {
            Ok(NativeArch::WindowsX86_64)
        }
        #[cfg(not(any(
            all(target_os = "macos", target_arch = "aarch64"),
            all(target_os = "linux", target_arch = "x86_64"),
            all(target_os = "linux", target_arch = "aarch64"),
            all(target_os = "windows", target_arch = "x86_64"),
        )))]
        {
            Err("The bin target makes programs for macOS on Apple chips, Linux on x86-64 and ARM64, and Windows on x86-64. Use --target c on this machine.")
        }
    }

    pub fn exe_name(self) -> &'static str {
        match self {
            NativeArch::WindowsX86_64 => "main.exe",
            _ => "main",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BTy {
    Int,
    Float,
    Bool,
    Str,
    Void,
}

/// How a function is called: its place in the program, its parameters and its result.
struct Sig {
    index: usize,
    params: Vec<BTy>,
    ret: BTy,
}

/// The printer of Float values, written in Smoke. See the file for the method.
const NUMBER: &str = include_str!("direct_native/number.smoke");
const PRINT_FLOAT: &str = "__ae_print_float";
/// Scratch memory for it, on the stack.
const NUMBER_BYTES: u32 = 1152;

/// Why a program ends before its last line. The other targets say the same.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    Remainder,
    TooLarge,
}

impl Stop {
    const ALL: [Stop; 2] = [Stop::Remainder, Stop::TooLarge];

    fn message(self) -> &'static str {
        match self {
            Stop::Remainder => "error: the remainder of a division by 0 has no value\n",
            Stop::TooLarge => "error: this number does not fit in an Int\n",
        }
    }
}

/// 2^63 as a Float: `floor` and `ceil` need a smaller one.
const INT_END: i64 = 0x43E0_0000_0000_0000;

fn map_bty(t: &TypeExpr) -> Result<BTy, &'static str> {
    match t.name.as_str() {
        "Int" => Ok(BTy::Int),
        "Float" => Ok(BTy::Float),
        "Bool" => Ok(BTy::Bool),
        "String" => Ok(BTy::Str),
        "Void" => Ok(BTy::Void),
        _ => refused::watch(t.span, Err(BIN_LIMIT)),
    }
}

/// Hacker's Delight (Fig. 10-1) signed 64-bit division by constant `d >= 2`.
/// Returns `(magic, shift, add_needed)` so `n / d` executes with a single high-multiply + shift
/// (zero hardware `sdiv`/`idiv` latency).
pub(crate) fn signed_div_magic(d: i64) -> (i64, u32, bool) {
    debug_assert!(d >= 2);
    let two63: u128 = 1u128 << 63;
    let ad = d as u128;
    let anc = two63 - 1 - (two63 % ad);
    let mut p: u32 = 63;
    let mut q1 = two63 / anc;
    let mut r1 = two63 - q1 * anc;
    let mut q2 = two63 / ad;
    let mut r2 = two63 - q2 * ad;
    loop {
        p += 1;
        q1 <<= 1;
        r1 <<= 1;
        if r1 >= anc {
            q1 += 1;
            r1 -= anc;
        }
        q2 <<= 1;
        r2 <<= 1;
        if r2 >= ad {
            q2 += 1;
            r2 -= ad;
        }
        let delta = ad - r2;
        if q1 < delta || (q1 == delta && r1 == 0) {
            continue;
        }
        break;
    }
    let m_u128 = q2 + 1;
    let magic = m_u128 as u64 as i64;
    let shift = p - 64;
    let add_needed = m_u128 >= two63;
    (magic, shift, add_needed)
}

/// What both processors compile.
struct Code<'a> {
    fns: &'a [&'a FnDecl],
    /// Functions from here on are the Float printer.
    helpers: usize,
    consts: &'a [&'a ConstDecl],
    sigs: &'a HashMap<String, Sig>,
    main: usize,
}

/// Two branches that leave a different kind of number in the same register.
fn mixed(a: BTy, b: BTy) -> bool {
    matches!((a, b), (BTy::Int, BTy::Float) | (BTy::Float, BTy::Int))
}

pub fn can_compile(program: &Program) -> bool {
    NativeArch::host()
        .and_then(|arch| emit_executable(program, arch))
        .is_ok()
}

pub fn build_bin(program: &Program, out_dir: &Path) -> Result<PathBuf, String> {
    let arch = NativeArch::host().map_err(String::from)?;
    let bytes = emit_executable(program, arch).map_err(String::from)?;
    let dir = out_dir.join("bin");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let bin_path = dir.join(arch.exe_name());
    fs::write(&bin_path, &bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&bin_path)
            .map_err(|e| e.to_string())?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&bin_path, perms).map_err(|e| e.to_string())?;
    }
    Ok(bin_path)
}

pub fn emit_executable(program: &Program, arch: NativeArch) -> Result<Vec<u8>, &'static str> {
    refused::take();
    let specialized = crate::traits::native_console(program)?;
    let program = specialized.as_ref();
    let mut fns: Vec<&FnDecl> = Vec::new();
    let mut consts: Vec<&ConstDecl> = Vec::new();
    for item in &program.items {
        match item {
            Item::Fn(f)
                if f.extern_from.is_none()
                    && f.uses.is_empty()
                    && f.requires.is_empty()
                    && f.ensures.is_empty()
                    && f.type_params.is_empty() =>
            {
                if let Some(param) = f.params.get(6) {
                    let why = "this target takes up to 6 parameters in a function";
                    refused::because(param.span, why.to_string());
                    return Err(BIN_LIMIT);
                }
                fns.push(f);
            }
            Item::Const(c) => consts.push(c),
            Item::Test(_) | Item::Import(_) => {}
            _ => return Err(refused::item(item, BIN_LIMIT)),
        }
    }
    let main_fn = console::entry(program).ok_or(console::NO_MAIN)?;
    if !main_fn.params.is_empty() || main_fn.return_type.is_some() {
        return Err(BIN_LIMIT);
    }

    // Only used when the program prints a Float; `compile_program` leaves it out otherwise.
    let (number, _) = crate::parser::parse(NUMBER);
    let helpers = fns.len();
    fns.extend(number.items.iter().filter_map(|item| match item {
        Item::Fn(f) => Some(f.as_ref()),
        _ => None,
    }));

    let mut fn_sigs: HashMap<String, Sig> = HashMap::new();
    for (idx, f) in fns.iter().enumerate() {
        let ret = match &f.return_type {
            Some(t) => map_bty(t)?,
            None => BTy::Void,
        };
        let mut params = Vec::with_capacity(f.params.len());
        for p in &f.params {
            let pt = map_bty(&p.ty)?;
            if pt == BTy::Str || pt == BTy::Void {
                refused::because(p.span, String::new());
                return Err(BIN_LIMIT);
            }
            params.push(pt);
        }
        let index = idx;
        fn_sigs.insert(f.name.clone(), Sig { index, params, ret });
    }
    let code = Code {
        fns: &fns,
        helpers,
        consts: &consts,
        sigs: &fn_sigs,
        main: fn_sigs.get("main").ok_or(BIN_LIMIT)?.index,
    };

    match arch {
        NativeArch::MacOsArm64 => {
            let bytes = arm64::compile_program(&code, true)?;
            Ok(emit_macho_arm64(&bytes))
        }
        NativeArch::LinuxArm64 => {
            let bytes = arm64::compile_program(&code, false)?;
            Ok(emit_elf64(&bytes, 183))
        }
        NativeArch::LinuxX86_64 => {
            let out = x86_64::compile_program(&code, false)?;
            Ok(emit_elf64(&out.code, 62))
        }
        NativeArch::WindowsX86_64 => {
            let out = x86_64::compile_program(&code, true)?;
            Ok(emit_pe64_x86_64(out))
        }
    }
}

// ============================================================================
// Pure-Rust SHA-256 + Mach-O ARM64 + Static ELF64 + Windows PE32+ Containers
// ============================================================================

fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn push_u16_le(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn push_u32_le(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn push_u64_le(v: &mut Vec<u8>, x: u64) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn push_u32_be(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_be_bytes());
}
fn push_u64_be(v: &mut Vec<u8>, x: u64) {
    v.extend_from_slice(&x.to_be_bytes());
}
fn push_fixed16(v: &mut Vec<u8>, s: &[u8]) {
    let mut buf = [0u8; 16];
    let n = s.len().min(16);
    buf[..n].copy_from_slice(&s[..n]);
    v.extend_from_slice(&buf);
}
fn align_up_u32(val: u32, align: u32) -> u32 {
    val.div_ceil(align) * align
}

fn emit_macho_arm64(code: &[u8]) -> Vec<u8> {
    const PAGE: usize = 0x4000;
    const CODE_OFF: usize = 0x1000;
    const TEXT_VMADDR: u64 = 0x1_0000_0000;
    const CS_PAGE: usize = 4096;

    let text_seg_size = (CODE_OFF + code.len()).div_ceil(PAGE) * PAGE;
    let linkedit_vmaddr = TEXT_VMADDR + text_seg_size as u64;
    let ident = b"smoke-bin\0";
    let n_code_slots = text_seg_size / CS_PAGE;
    let cd_hdr_size: u32 = 88;
    let ident_off = cd_hdr_size;
    let hash_off = ident_off + ident.len() as u32;
    let cd_len = hash_off + (n_code_slots as u32) * 32;
    let super_len = 12 + 8 + cd_len;

    let mut lcs = Vec::new();
    // 1. LC_SEGMENT_64 __PAGEZERO
    push_u32_le(&mut lcs, 0x19);
    push_u32_le(&mut lcs, 72);
    push_fixed16(&mut lcs, b"__PAGEZERO");
    push_u64_le(&mut lcs, 0);
    push_u64_le(&mut lcs, TEXT_VMADDR);
    push_u64_le(&mut lcs, 0);
    push_u64_le(&mut lcs, 0);
    push_u32_le(&mut lcs, 0);
    push_u32_le(&mut lcs, 0);
    push_u32_le(&mut lcs, 0);
    push_u32_le(&mut lcs, 0);

    // 2. LC_SEGMENT_64 __TEXT + __text section
    push_u32_le(&mut lcs, 0x19);
    push_u32_le(&mut lcs, 72 + 80);
    push_fixed16(&mut lcs, b"__TEXT");
    push_u64_le(&mut lcs, TEXT_VMADDR);
    push_u64_le(&mut lcs, text_seg_size as u64);
    push_u64_le(&mut lcs, 0);
    push_u64_le(&mut lcs, text_seg_size as u64);
    push_u32_le(&mut lcs, 7);
    push_u32_le(&mut lcs, 5);
    push_u32_le(&mut lcs, 1);
    push_u32_le(&mut lcs, 0);
    // __text section
    push_fixed16(&mut lcs, b"__text");
    push_fixed16(&mut lcs, b"__TEXT");
    push_u64_le(&mut lcs, TEXT_VMADDR + CODE_OFF as u64);
    push_u64_le(&mut lcs, code.len() as u64);
    push_u32_le(&mut lcs, CODE_OFF as u32);
    push_u32_le(&mut lcs, 2);
    push_u32_le(&mut lcs, 0);
    push_u32_le(&mut lcs, 0);
    push_u32_le(&mut lcs, 0x8000_0400);
    push_u32_le(&mut lcs, 0);
    push_u32_le(&mut lcs, 0);
    push_u32_le(&mut lcs, 0);

    // 3. LC_SEGMENT_64 __LINKEDIT
    let linkedit_vmsize = (super_len as usize).div_ceil(PAGE) * PAGE;
    push_u32_le(&mut lcs, 0x19);
    push_u32_le(&mut lcs, 72);
    push_fixed16(&mut lcs, b"__LINKEDIT");
    push_u64_le(&mut lcs, linkedit_vmaddr);
    push_u64_le(&mut lcs, linkedit_vmsize as u64);
    push_u64_le(&mut lcs, text_seg_size as u64);
    push_u64_le(&mut lcs, super_len as u64);
    push_u32_le(&mut lcs, 1);
    push_u32_le(&mut lcs, 1);
    push_u32_le(&mut lcs, 0);
    push_u32_le(&mut lcs, 0);

    // 4. LC_LOAD_DYLINKER /usr/lib/dyld
    let dyld = b"/usr/lib/dyld\0\0\0";
    push_u32_le(&mut lcs, 0x0E);
    push_u32_le(&mut lcs, 12 + dyld.len() as u32);
    push_u32_le(&mut lcs, 12);
    lcs.extend_from_slice(dyld);

    // 5. LC_LOAD_DYLIB /usr/lib/libSystem.B.dylib
    let libsys = b"/usr/lib/libSystem.B.dylib\0\0\0\0\0\0";
    push_u32_le(&mut lcs, 0x0C);
    push_u32_le(&mut lcs, 24 + libsys.len() as u32);
    push_u32_le(&mut lcs, 24);
    push_u32_le(&mut lcs, 2);
    push_u32_le(&mut lcs, 0x0527_0000);
    push_u32_le(&mut lcs, 0x0001_0000);
    lcs.extend_from_slice(libsys);

    // 6. LC_MAIN
    push_u32_le(&mut lcs, 0x8000_0028);
    push_u32_le(&mut lcs, 24);
    push_u64_le(&mut lcs, CODE_OFF as u64);
    push_u64_le(&mut lcs, 0);

    // 7. LC_BUILD_VERSION (macOS 14.0)
    push_u32_le(&mut lcs, 0x32);
    push_u32_le(&mut lcs, 24);
    push_u32_le(&mut lcs, 1);
    push_u32_le(&mut lcs, 0x000E_0000);
    push_u32_le(&mut lcs, 0x000E_0000);
    push_u32_le(&mut lcs, 0);

    // 8. LC_CODE_SIGNATURE
    push_u32_le(&mut lcs, 0x1D);
    push_u32_le(&mut lcs, 16);
    push_u32_le(&mut lcs, text_seg_size as u32);
    push_u32_le(&mut lcs, super_len);

    // Mach-O 64 header (32 bytes)
    let mut mh = Vec::with_capacity(32);
    push_u32_le(&mut mh, 0xFEED_FACF);
    push_u32_le(&mut mh, 0x0100_000C);
    push_u32_le(&mut mh, 0);
    push_u32_le(&mut mh, 2);
    push_u32_le(&mut mh, 8);
    push_u32_le(&mut mh, lcs.len() as u32);
    push_u32_le(&mut mh, 0x0020_0085);
    push_u32_le(&mut mh, 0);

    let mut out = vec![0u8; text_seg_size];
    out[0..32].copy_from_slice(&mh);
    out[32..32 + lcs.len()].copy_from_slice(&lcs);
    out[CODE_OFF..CODE_OFF + code.len()].copy_from_slice(code);

    // Ad-hoc CodeSignature SuperBlob
    let mut sig = Vec::with_capacity(super_len as usize);
    push_u32_be(&mut sig, 0xFADE_0CC0);
    push_u32_be(&mut sig, super_len);
    push_u32_be(&mut sig, 1);
    push_u32_be(&mut sig, 0);
    push_u32_be(&mut sig, 20);
    push_u32_be(&mut sig, 0xFADE_0C02);
    push_u32_be(&mut sig, cd_len);
    push_u32_be(&mut sig, 0x0002_0400);
    push_u32_be(&mut sig, 0x0002_0002);
    push_u32_be(&mut sig, hash_off);
    push_u32_be(&mut sig, ident_off);
    push_u32_be(&mut sig, 0);
    push_u32_be(&mut sig, n_code_slots as u32);
    push_u32_be(&mut sig, text_seg_size as u32);
    sig.push(32);
    sig.push(2);
    sig.push(0);
    sig.push(12);
    push_u32_be(&mut sig, 0);
    push_u32_be(&mut sig, 0);
    push_u32_be(&mut sig, 0);
    push_u32_be(&mut sig, 0);
    push_u64_be(&mut sig, 0);
    push_u64_be(&mut sig, 0);
    push_u64_be(&mut sig, text_seg_size as u64);
    push_u64_be(&mut sig, 1);
    sig.extend_from_slice(ident);
    for i in 0..n_code_slots {
        let h = sha256(&out[i * CS_PAGE..(i + 1) * CS_PAGE]);
        sig.extend_from_slice(&h);
    }
    out.extend_from_slice(&sig);
    out
}

fn emit_elf64(code: &[u8], e_machine: u16) -> Vec<u8> {
    const BASE: u64 = 0x40_0000;
    const HDR_LEN: usize = 64 + 56;
    let total_len = HDR_LEN + code.len();
    let mut out = Vec::with_capacity(total_len);
    out.extend_from_slice(&[0x7F, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    push_u16_le(&mut out, 2);
    push_u16_le(&mut out, e_machine);
    push_u32_le(&mut out, 1);
    push_u64_le(&mut out, BASE + HDR_LEN as u64);
    push_u64_le(&mut out, 64);
    push_u64_le(&mut out, 0);
    push_u32_le(&mut out, 0);
    push_u16_le(&mut out, 64);
    push_u16_le(&mut out, 56);
    push_u16_le(&mut out, 1);
    push_u16_le(&mut out, 0);
    push_u16_le(&mut out, 0);
    push_u16_le(&mut out, 0);
    push_u32_le(&mut out, 1);
    push_u32_le(&mut out, 5);
    push_u64_le(&mut out, 0);
    push_u64_le(&mut out, BASE);
    push_u64_le(&mut out, BASE);
    push_u64_le(&mut out, total_len as u64);
    push_u64_le(&mut out, total_len as u64);
    push_u64_le(&mut out, 0x1000);
    out.extend_from_slice(code);
    out
}

fn emit_pe64_x86_64(mut compiled: x86_64::Compiled) -> Vec<u8> {
    const IMAGE_BASE: u64 = 0x0000_0001_4000_0000;
    const SECT_ALIGN: u32 = 0x1000;
    const FILE_ALIGN: u32 = 0x200;
    const HEADERS_RAW_SIZE: u32 = 0x200;
    const TEXT_RVA: u32 = 0x1000;
    const TEXT_RAW_PTR: u32 = 0x200;

    let text_vsize = compiled.code.len().max(1) as u32;
    let text_raw_size = align_up_u32(text_vsize, FILE_ALIGN);
    let idata_rva = TEXT_RVA + align_up_u32(text_vsize, SECT_ALIGN);
    let idata_raw_ptr = TEXT_RAW_PTR + text_raw_size;

    // .idata layout (relative to idata_rva):
    // 0x00..0x28: 2 IMAGE_IMPORT_DESCRIPTOR (KERNEL32.dll + null terminator)
    // 0x28..0x48: ILT (4 u64s)
    // 0x48..0x68: IAT (4 u64s) -> slots at +0x48 (GetStdHandle), +0x50 (WriteFile), +0x58 (ExitProcess)
    // 0x68..0x78: "KERNEL32.dll\0\0\0\0"
    // 0x78..0x88: Hint(0) + "GetStdHandle\0\0"
    // 0x88..0x96: Hint(0) + "WriteFile\0\0\0"
    // 0x96..0xA4: Hint(0) + "ExitProcess\0"
    const ILT_OFF: u32 = 0x28;
    const IAT_OFF: u32 = 0x48;
    const DLL_OFF: u32 = 0x68;
    const HN_GET_STD: u32 = 0x78;
    const HN_WRITE_FILE: u32 = 0x88;
    const HN_EXIT_PROC: u32 = 0x96;
    const IDATA_VSIZE: u32 = 0xA4;
    let idata_raw_size = align_up_u32(IDATA_VSIZE, FILE_ALIGN);
    let size_of_image = idata_rva + SECT_ALIGN;

    // Patch RIP-relative IAT calls in .text (`call qword ptr [rip + disp32]`)
    let patch_iat = |code: &mut [u8], patches: &[usize], slot_rva: u32| {
        for &at in patches {
            let next_rva = TEXT_RVA + (at as u32) + 4;
            let disp = (slot_rva as i64 - next_rva as i64) as i32;
            code[at..at + 4].copy_from_slice(&disp.to_le_bytes());
        }
    };
    patch_iat(
        &mut compiled.code,
        &compiled.iat_get_std_handle,
        idata_rva + IAT_OFF,
    );
    patch_iat(
        &mut compiled.code,
        &compiled.iat_write_file,
        idata_rva + IAT_OFF + 8,
    );
    patch_iat(
        &mut compiled.code,
        &compiled.iat_exit_process,
        idata_rva + IAT_OFF + 16,
    );

    let mut hdr = Vec::with_capacity(HEADERS_RAW_SIZE as usize);
    // DOS Header (64 bytes): "MZ" ... e_lfanew = 0x40
    hdr.extend_from_slice(b"MZ");
    hdr.resize(0x3C, 0);
    push_u32_le(&mut hdr, 0x40);

    // PE Signature + COFF Header (24 bytes)
    hdr.extend_from_slice(b"PE\0\0");
    push_u16_le(&mut hdr, 0x8664); // IMAGE_FILE_MACHINE_AMD64
    push_u16_le(&mut hdr, 2); // NumberOfSections (.text, .idata)
    push_u32_le(&mut hdr, 0); // TimeDateStamp
    push_u32_le(&mut hdr, 0); // PointerToSymbolTable
    push_u32_le(&mut hdr, 0); // NumberOfSymbols
    push_u16_le(&mut hdr, 0xF0); // SizeOfOptionalHeader (PE32+)
    push_u16_le(&mut hdr, 0x0023); // RELOCS_STRIPPED | EXECUTABLE_IMAGE | LARGE_ADDRESS_AWARE

    // Optional Header PE32+ (240 bytes)
    push_u16_le(&mut hdr, 0x020B); // PE32+ magic
    hdr.push(14); // MajorLinkerVersion
    hdr.push(0); // MinorLinkerVersion
    push_u32_le(&mut hdr, text_raw_size); // SizeOfCode
    push_u32_le(&mut hdr, idata_raw_size); // SizeOfInitializedData
    push_u32_le(&mut hdr, 0); // SizeOfUninitializedData
    push_u32_le(&mut hdr, TEXT_RVA); // AddressOfEntryPoint
    push_u32_le(&mut hdr, TEXT_RVA); // BaseOfCode
    push_u64_le(&mut hdr, IMAGE_BASE);
    push_u32_le(&mut hdr, SECT_ALIGN);
    push_u32_le(&mut hdr, FILE_ALIGN);
    push_u16_le(&mut hdr, 6); // MajorOperatingSystemVersion
    push_u16_le(&mut hdr, 0);
    push_u16_le(&mut hdr, 0);
    push_u16_le(&mut hdr, 0);
    push_u16_le(&mut hdr, 6); // MajorSubsystemVersion
    push_u16_le(&mut hdr, 0);
    push_u32_le(&mut hdr, 0); // Win32VersionValue
    push_u32_le(&mut hdr, size_of_image);
    push_u32_le(&mut hdr, HEADERS_RAW_SIZE);
    push_u32_le(&mut hdr, 0); // CheckSum
    push_u16_le(&mut hdr, 3); // IMAGE_SUBSYSTEM_WINDOWS_CUI
    push_u16_le(&mut hdr, 0x8100); // NX_COMPAT | TERMINAL_SERVER_AWARE
    push_u64_le(&mut hdr, 0x10_0000); // SizeOfStackReserve (1 MB)
    push_u64_le(&mut hdr, 0x1000); // SizeOfStackCommit
    push_u64_le(&mut hdr, 0x10_0000); // SizeOfHeapReserve
    push_u64_le(&mut hdr, 0x1000); // SizeOfHeapCommit
    push_u32_le(&mut hdr, 0); // LoaderFlags
    push_u32_le(&mut hdr, 16); // NumberOfRvaAndSizes

    // 16 Data Directories (128 bytes)
    for idx in 0..16 {
        match idx {
            1 => {
                // Import Table
                push_u32_le(&mut hdr, idata_rva);
                push_u32_le(&mut hdr, 40);
            }
            12 => {
                // IAT
                push_u32_le(&mut hdr, idata_rva + IAT_OFF);
                push_u32_le(&mut hdr, 32);
            }
            _ => {
                push_u32_le(&mut hdr, 0);
                push_u32_le(&mut hdr, 0);
            }
        }
    }

    // Section 1: .text (40 bytes)
    hdr.extend_from_slice(b".text\0\0\0");
    push_u32_le(&mut hdr, text_vsize);
    push_u32_le(&mut hdr, TEXT_RVA);
    push_u32_le(&mut hdr, text_raw_size);
    push_u32_le(&mut hdr, TEXT_RAW_PTR);
    push_u32_le(&mut hdr, 0);
    push_u32_le(&mut hdr, 0);
    push_u16_le(&mut hdr, 0);
    push_u16_le(&mut hdr, 0);
    push_u32_le(&mut hdr, 0x6000_0020); // CNT_CODE | MEM_EXECUTE | MEM_READ

    // Section 2: .idata (40 bytes)
    hdr.extend_from_slice(b".idata\0\0");
    push_u32_le(&mut hdr, IDATA_VSIZE);
    push_u32_le(&mut hdr, idata_rva);
    push_u32_le(&mut hdr, idata_raw_size);
    push_u32_le(&mut hdr, idata_raw_ptr);
    push_u32_le(&mut hdr, 0);
    push_u32_le(&mut hdr, 0);
    push_u16_le(&mut hdr, 0);
    push_u16_le(&mut hdr, 0);
    push_u32_le(&mut hdr, 0xC000_0040); // CNT_INITIALIZED_DATA | MEM_READ | MEM_WRITE

    debug_assert!(hdr.len() <= HEADERS_RAW_SIZE as usize);
    hdr.resize(HEADERS_RAW_SIZE as usize, 0);

    // Build .idata section bytes
    let mut idata = Vec::with_capacity(idata_raw_size as usize);
    // Import descriptor 0
    push_u32_le(&mut idata, idata_rva + ILT_OFF);
    push_u32_le(&mut idata, 0);
    push_u32_le(&mut idata, 0);
    push_u32_le(&mut idata, idata_rva + DLL_OFF);
    push_u32_le(&mut idata, idata_rva + IAT_OFF);
    // Null descriptor
    idata.resize(ILT_OFF as usize, 0);
    // ILT
    push_u64_le(&mut idata, (idata_rva + HN_GET_STD) as u64);
    push_u64_le(&mut idata, (idata_rva + HN_WRITE_FILE) as u64);
    push_u64_le(&mut idata, (idata_rva + HN_EXIT_PROC) as u64);
    push_u64_le(&mut idata, 0);
    // IAT
    push_u64_le(&mut idata, (idata_rva + HN_GET_STD) as u64);
    push_u64_le(&mut idata, (idata_rva + HN_WRITE_FILE) as u64);
    push_u64_le(&mut idata, (idata_rva + HN_EXIT_PROC) as u64);
    push_u64_le(&mut idata, 0);
    // DLL name
    idata.extend_from_slice(b"KERNEL32.dll\0\0\0\0");
    // Hint/Name entries
    push_u16_le(&mut idata, 0);
    idata.extend_from_slice(b"GetStdHandle\0\0");
    push_u16_le(&mut idata, 0);
    idata.extend_from_slice(b"WriteFile\0\0\0");
    push_u16_le(&mut idata, 0);
    idata.extend_from_slice(b"ExitProcess\0");
    debug_assert_eq!(idata.len(), IDATA_VSIZE as usize);
    idata.resize(idata_raw_size as usize, 0);

    let mut out = Vec::with_capacity((idata_raw_ptr + idata_raw_size) as usize);
    out.extend_from_slice(&hdr);
    out.extend_from_slice(&compiled.code);
    out.resize((TEXT_RAW_PTR + text_raw_size) as usize, 0);
    out.extend_from_slice(&idata);
    out
}

// ============================================================================
// Direct ARM64 Code Generator (macOS Darwin & Linux AArch64)
// ============================================================================

mod arm64 {
    use super::*;

    #[derive(Clone, Copy)]
    enum Loc {
        Reg(u32),   // callee-saved x19..x24
        Stack(i32), // [x29, #-off] (off in 8..=248)
    }

    struct LoopCtx {
        break_patches: Vec<usize>,
        cont_patches: Vec<usize>,
    }

    struct Asm {
        insns: Vec<u32>,
        strings: Vec<Vec<u8>>,
        str_patches: Vec<(usize, usize, u32)>,
        call_patches: Vec<(usize, usize)>,
        print_i64_patches: Vec<usize>,
        print_f64_patches: Vec<usize>,
        /// Branches out of the program when a value makes no sense.
        stops: Vec<(BranchPatch, Stop)>,
        darwin: bool,
    }

    impl Asm {
        fn new(darwin: bool) -> Self {
            Self {
                insns: Vec::new(),
                strings: Vec::new(),
                str_patches: Vec::new(),
                call_patches: Vec::new(),
                print_i64_patches: Vec::new(),
                print_f64_patches: Vec::new(),
                stops: Vec::new(),
                darwin,
            }
        }
        fn pos(&self) -> usize {
            self.insns.len()
        }
        fn emit(&mut self, w: u32) {
            self.insns.push(w);
        }
        fn add_string(&mut self, bytes: Vec<u8>) -> usize {
            let id = self.strings.len();
            self.strings.push(bytes);
            id
        }
        fn mov_reg(&mut self, d: u32, s: u32) {
            if d != s {
                self.emit(0xAA00_03E0 | (s << 16) | d);
            }
        }
        fn mov_imm64(&mut self, d: u32, v: i64) {
            let u = v as u64;
            if u <= 0xFFFF {
                self.emit(0xD280_0000 | ((u as u32) << 5) | d);
                return;
            }
            if v < 0 && (!u) <= 0xFFFF {
                self.emit(0x9280_0000 | (((!u) as u32) << 5) | d);
                return;
            }
            self.emit(0xD280_0000 | (((u & 0xFFFF) as u32) << 5) | d);
            for sh in 1u32..4 {
                let part = ((u >> (sh * 16)) & 0xFFFF) as u32;
                if part != 0 {
                    self.emit(0xF280_0000 | (sh << 21) | (part << 5) | d);
                }
            }
        }
        fn push_x0(&mut self) {
            self.emit(0xF81F_0FE0);
        }
        fn pop_reg(&mut self, r: u32) {
            self.emit(0xF841_07E0 | r);
        }
        fn load_loc(&mut self, dst: u32, loc: Loc) {
            match loc {
                Loc::Reg(r) => self.mov_reg(dst, r),
                Loc::Stack(off) => {
                    let imm9 = ((-off) as u32) & 0x1FF;
                    self.emit(0xF840_0000 | (imm9 << 12) | (29 << 5) | dst);
                }
            }
        }
        fn store_loc(&mut self, src: u32, loc: Loc) {
            match loc {
                Loc::Reg(r) => self.mov_reg(r, src),
                Loc::Stack(off) => {
                    let imm9 = ((-off) as u32) & 0x1FF;
                    self.emit(0xF800_0000 | (imm9 << 12) | (29 << 5) | src);
                }
            }
        }
        fn patch_b(&mut self, at: usize, target: usize) {
            let delta = (target as isize - at as isize) as i32;
            self.insns[at] = 0x1400_0000 | ((delta as u32) & 0x03FF_FFFF);
        }
        fn patch_bl(&mut self, at: usize, target: usize) {
            let delta = (target as isize - at as isize) as i32;
            self.insns[at] = 0x9400_0000 | ((delta as u32) & 0x03FF_FFFF);
        }
        fn patch_bcond(&mut self, at: usize, cond: u32, target: usize) {
            let delta = (target as isize - at as isize) as i32;
            self.insns[at] = 0x5400_0000 | (((delta as u32) & 0x7FFFF) << 5) | (cond & 0xF);
        }
        fn patch_cbz(&mut self, at: usize, reg: u32, target: usize) {
            let delta = (target as isize - at as isize) as i32;
            self.insns[at] = 0xB400_0000 | (((delta as u32) & 0x7FFFF) << 5) | reg;
        }
        fn patch_cbnz(&mut self, at: usize, reg: u32, target: usize) {
            let delta = (target as isize - at as isize) as i32;
            self.insns[at] = 0xB500_0000 | (((delta as u32) & 0x7FFFF) << 5) | reg;
        }
        fn emit_syscall_write(&mut self) {
            if self.darwin {
                self.mov_imm64(16, 4);
                self.emit(0xD400_1001);
            } else {
                self.mov_imm64(8, 64);
                self.emit(0xD400_0001);
            }
        }
        fn emit_syscall_exit(&mut self) {
            if self.darwin {
                self.mov_imm64(16, 1);
                self.emit(0xD400_1001);
            } else {
                self.mov_imm64(8, 93);
                self.emit(0xD400_0001);
            }
        }
        /// Emits constant signed division/mod of `dividend_reg` by positive `d >= 2`.
        /// Result is left in `x0`. Clobbers `x2, x3, x4`.
        fn emit_const_sdiv_or_mod(&mut self, dividend_reg: u32, d: i64, is_mod: bool) {
            let du = d as u64;
            // Fast path: power of two
            if du.is_power_of_two() {
                let k = du.trailing_zeros();
                // q = (n + ((n >> 63) & (d - 1))) >> k
                // ARM64: asr x2, n, #63; and/or add with mask
                // Use: add x2, n, #(d-1) if d-1 <= 4095 else mov_imm64 + add; cmp n, #0; csel x2, x2, n, lt; asr x2, x2, #k
                if du - 1 <= 0xFFF {
                    self.emit(0x9100_0002 | (((du - 1) as u32) << 10) | (dividend_reg << 5));
                } else {
                    self.mov_imm64(3, d - 1);
                    self.emit(0x8B03_0002 | (dividend_reg << 5));
                }
                self.emit(0xF100_001F | (dividend_reg << 5)); // cmp dividend, #0
                                                              // csel x2, x2, dividend_reg, lt (cond=11): 0x9A80_B042 | (dividend_reg << 16)
                self.emit(0x9A80_B042 | (dividend_reg << 16));
                // asr x2, x2, #k
                self.emit(0x9340_FC42 | (k << 16));
                if is_mod {
                    // x0 = dividend - (x2 << k) -> sub x0, dividend, x2, lsl #k
                    self.emit(0xCB02_0000 | (k << 10) | (dividend_reg << 5));
                } else {
                    self.mov_reg(0, 2);
                }
                return;
            }
            // General Hacker's Delight magic-number division (zero sdiv!)
            let (magic, shift, add_needed) = signed_div_magic(d);
            self.mov_imm64(3, magic);
            // smulh x2, dividend_reg, x3
            self.emit(0x9B43_7C02 | (dividend_reg << 5));
            if add_needed {
                // add x2, x2, dividend_reg
                self.emit(0x8B00_0042 | (dividend_reg << 16));
            }
            if shift > 0 {
                // asr x2, x2, #shift
                self.emit(0x9340_FC42 | (shift << 16));
            }
            // add x2, x2, dividend_reg, lsr #63
            self.emit(0x8B40_FC42 | (dividend_reg << 16));
            if is_mod {
                self.mov_imm64(3, d);
                // msub x0, x2, x3, dividend_reg (x0 = dividend_reg - x2 * x3)
                self.emit(0x9B03_8040 | (dividend_reg << 10));
            } else {
                self.mov_reg(0, 2);
            }
        }
        fn emit_print_i64_helper(&mut self) -> usize {
            let entry = self.pos();
            self.emit(0xA9BF_7BFD); // stp x29, x30, [sp, #-16]!
            self.emit(0x9100_03FD); // mov x29, sp
            self.emit(0xD100_C3FF); // sub sp, sp, #48
            self.emit(0x9100_C3E9); // add x9, sp, #48
            self.mov_reg(10, 9);
            self.mov_imm64(12, 10);
            self.emit(0x381F_FD4C); // strb w12, [x10, #-1]!
            self.mov_imm64(11, 0);
            self.emit(0xF100_001F); // cmp x0, #0
            let skip_neg = self.pos();
            self.emit(0);
            self.mov_imm64(11, 1);
            self.emit(0xCB00_03E0); // neg x0, x0
            let after_neg = self.pos();
            self.patch_bcond(skip_neg, 10, after_neg); // b.ge
            self.mov_imm64(13, 10);
            let loop_top = self.pos();
            self.emit(0x9ACD_080E); // udiv x14, x0, x13
            self.emit(0x9B0D_81CF); // msub x15, x14, x13, x0
            self.emit(0x9100_C1EF); // add x15, x15, #48
            self.emit(0x381F_FD4F); // strb w15, [x10, #-1]!
            self.mov_reg(0, 14);
            let j_loop = self.pos();
            self.emit(0);
            self.patch_cbnz(j_loop, 0, loop_top);
            let skip_minus = self.pos();
            self.emit(0);
            self.mov_imm64(12, 45);
            self.emit(0x381F_FD4C);
            let after_minus = self.pos();
            self.patch_cbz(skip_minus, 11, after_minus);
            self.mov_imm64(0, 1);
            self.mov_reg(1, 10);
            self.emit(0xCB0A_0122); // sub x2, x9, x10
            self.emit_syscall_write();
            self.emit(0x9100_03BF);
            self.emit(0xA8C1_7BFD);
            self.emit(0xD65F_03C0);
            entry
        }
        /// Gives the Float printer its scratch memory.
        fn emit_print_f64_helper(&mut self, printer: usize) -> usize {
            let entry = self.pos();
            self.emit(0xA9BF_7BFD); // stp x29, x30, [sp, #-16]!
            self.emit(0x9100_03FD); // mov x29, sp
            self.emit(0xD100_03FF | (NUMBER_BYTES << 10)); // sub sp, sp, #NUMBER_BYTES
            self.emit(0x9100_03E1); // mov x1, sp
            let at = self.pos();
            self.emit(0);
            self.call_patches.push((at, printer));
            self.emit(0x9100_03BF); // mov sp, x29
            self.emit(0xA8C1_7BFD); // ldp x29, x30, [sp], #16
            self.emit(0xD65F_03C0); // ret
            entry
        }
        fn patch_branch(&mut self, patch: &BranchPatch, target: usize) {
            match *patch {
                BranchPatch::BCond(at, cc) => self.patch_bcond(at, cc, target),
                BranchPatch::Cbz(at, reg) => self.patch_cbz(at, reg, target),
                BranchPatch::Cbnz(at, reg) => self.patch_cbnz(at, reg, target),
            }
        }
        fn emit_stops(&mut self) {
            let stops = std::mem::take(&mut self.stops);
            for stop in Stop::ALL {
                let entry = self.pos();
                let mut used = false;
                for (patch, _) in stops.iter().filter(|(_, why)| *why == stop) {
                    self.patch_branch(patch, entry);
                    used = true;
                }
                if !used {
                    continue;
                }
                let text = self.add_string(stop.message().as_bytes().to_vec());
                self.mov_imm64(0, 2);
                let at = self.pos();
                self.emit(0);
                self.str_patches.push((at, text, 1));
                self.mov_imm64(2, stop.message().len() as i64);
                self.emit_syscall_write();
                self.mov_imm64(0, 1);
                self.emit_syscall_exit();
            }
        }
        fn finalize(
            mut self,
            fn_addrs: &[usize],
            print_i64_addr: usize,
            print_f64_addr: Option<usize>,
        ) -> Vec<u8> {
            for (at, fi) in std::mem::take(&mut self.call_patches) {
                self.patch_bl(at, fn_addrs[fi]);
            }
            for at in std::mem::take(&mut self.print_i64_patches) {
                self.patch_bl(at, print_i64_addr);
            }
            for at in std::mem::take(&mut self.print_f64_patches) {
                self.patch_bl(at, print_f64_addr.unwrap_or_default());
            }
            let code_bytes_len = self.insns.len() * 4;
            let mut rodata = Vec::new();
            let mut str_offsets = Vec::with_capacity(self.strings.len());
            for s in &self.strings {
                str_offsets.push(code_bytes_len + rodata.len());
                rodata.extend_from_slice(s);
            }
            for (at, sid, reg) in std::mem::take(&mut self.str_patches) {
                let pc_off = at * 4;
                let target_off = str_offsets[sid];
                let delta = (target_off as isize - pc_off as isize) as i32;
                let imm21 = (delta as u32) & 0x1F_FFFF;
                let immlo = imm21 & 3;
                let immhi = (imm21 >> 2) & 0x7FFFF;
                self.insns[at] = 0x1000_0000 | (immlo << 29) | (immhi << 5) | reg;
            }
            let mut bytes = Vec::with_capacity(code_bytes_len + rodata.len());
            for w in &self.insns {
                bytes.extend_from_slice(&w.to_le_bytes());
            }
            bytes.extend_from_slice(&rodata);
            bytes
        }
    }

    const LEAF_REGS: [u32; 6] = [12, 13, 14, 15, 6, 7];

    enum BranchPatch {
        BCond(usize, u32),
        Cbz(usize, u32),
        Cbnz(usize, u32),
    }

    struct FnGen<'a> {
        asm: &'a mut Asm,
        fn_sigs: &'a HashMap<String, Sig>,
        ret: BTy,
        /// Compiling `number.smoke`, which may use the primitives.
        helper: bool,
        locals: HashMap<String, (Loc, BTy)>,
        next_slot: usize,
        is_zero_frame_leaf: bool,
        temp_cursor: usize,
        temp_limit: usize,
        ret_patches: Vec<usize>,
        loops: Vec<LoopCtx>,
        hoisted_mod: Option<(i64, u32, bool)>,
        true_str: usize,
        false_str: usize,
    }

    fn count_block_locals(b: &Block) -> usize {
        let mut n = 0;
        for s in &b.stmts {
            match s {
                Stmt::Let { value, .. } => n += 1 + count_expr_locals(value),
                Stmt::Assign { value, .. } | Stmt::Expr(value) => n += count_expr_locals(value),
                Stmt::Return { value: Some(v), .. } => n += count_expr_locals(v),
                Stmt::While { cond, body, .. } => {
                    n += count_expr_locals(cond) + count_block_locals(body)
                }
                Stmt::For { iter, body, .. } => {
                    n += 2 + count_expr_locals(iter) + count_block_locals(body)
                }
                _ => {}
            }
        }
        n
    }

    fn count_expr_locals(e: &Expr) -> usize {
        match &e.kind {
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                count_expr_locals(cond)
                    + count_block_locals(then_block)
                    + else_block.as_ref().map_or(0, count_block_locals)
            }
            ExprKind::Unary { expr, .. } => count_expr_locals(expr),
            ExprKind::Binary { left, right, .. } => {
                count_expr_locals(left) + count_expr_locals(right)
            }
            ExprKind::Call { args, .. } => args.iter().map(|a| count_expr_locals(&a.value)).sum(),
            _ => 0,
        }
    }

    fn count_expr_call_temps(e: &Expr) -> usize {
        match &e.kind {
            ExprKind::Binary { left, right, .. } => {
                let l = count_expr_call_temps(left);
                let r = count_expr_call_temps(right);
                let need_here = if expr_has_call(right) { 1 } else { 0 };
                l.max(r + need_here)
            }
            ExprKind::Unary { expr, .. } => count_expr_call_temps(expr),
            ExprKind::Call { args, .. } => args
                .iter()
                .map(|a| count_expr_call_temps(&a.value))
                .max()
                .unwrap_or(0),
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => count_expr_call_temps(cond)
                .max(count_block_call_temps(then_block))
                .max(else_block.as_ref().map_or(0, count_block_call_temps)),
            _ => 0,
        }
    }

    fn count_block_call_temps(b: &Block) -> usize {
        let mut m = 0;
        for s in &b.stmts {
            let v = match s {
                Stmt::Let { value, .. } | Stmt::Assign { value, .. } | Stmt::Expr(value) => {
                    count_expr_call_temps(value)
                }
                Stmt::Return { value: Some(v), .. } => count_expr_call_temps(v),
                Stmt::While { cond, body, .. } => {
                    count_expr_call_temps(cond).max(count_block_call_temps(body))
                }
                Stmt::For { iter, body, .. } => {
                    count_expr_call_temps(iter).max(count_block_call_temps(body))
                }
                _ => 0,
            };
            m = m.max(v);
        }
        m
    }

    fn expr_has_call(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Call { .. } => true,
            ExprKind::Unary { expr, .. } => expr_has_call(expr),
            ExprKind::Binary { left, right, .. } => expr_has_call(left) || expr_has_call(right),
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                expr_has_call(cond)
                    || block_has_call(then_block)
                    || else_block.as_ref().is_some_and(block_has_call)
            }
            _ => false,
        }
    }

    fn block_has_call(b: &Block) -> bool {
        b.stmts.iter().any(|s| match s {
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } | Stmt::Expr(value) => {
                expr_has_call(value)
            }
            Stmt::Return { value: Some(v), .. } => expr_has_call(v),
            Stmt::While { cond, body, .. } => expr_has_call(cond) || block_has_call(body),
            Stmt::For { iter, body, .. } => expr_has_call(iter) || block_has_call(body),
            _ => false,
        })
    }

    fn block_has_while(b: &Block) -> bool {
        fn in_expr(e: &Expr) -> bool {
            match &e.kind {
                ExprKind::If {
                    cond,
                    then_block,
                    else_block,
                } => {
                    in_expr(cond)
                        || block_has_while(then_block)
                        || else_block.as_ref().is_some_and(block_has_while)
                }
                ExprKind::Unary { expr, .. } => in_expr(expr),
                ExprKind::Binary { left, right, .. } => in_expr(left) || in_expr(right),
                _ => false,
            }
        }
        b.stmts.iter().any(|s| match s {
            Stmt::While { .. } => true,
            Stmt::For { body, .. } => block_has_while(body),
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } | Stmt::Expr(value) => {
                in_expr(value)
            }
            Stmt::Return { value: Some(v), .. } => in_expr(v),
            _ => false,
        })
    }

    fn find_const_mod_in_expr(e: &Expr) -> Option<i64> {
        match &e.kind {
            ExprKind::Binary {
                op: BinaryOp::Mod,
                left,
                right,
            } => {
                if let ExprKind::Int(d) = right.kind {
                    if d >= 2 && !(d as u64).is_power_of_two() {
                        return Some(d);
                    }
                }
                find_const_mod_in_expr(left)
            }
            ExprKind::Binary { left, right, .. } => {
                find_const_mod_in_expr(left).or_else(|| find_const_mod_in_expr(right))
            }
            ExprKind::Unary { expr, .. } => find_const_mod_in_expr(expr),
            _ => None,
        }
    }

    fn find_const_mod_in_block(b: &Block) -> Option<i64> {
        for s in &b.stmts {
            let found = match s {
                Stmt::Let { value, .. } | Stmt::Assign { value, .. } | Stmt::Expr(value) => {
                    find_const_mod_in_expr(value)
                }
                _ => None,
            };
            if found.is_some() {
                return found;
            }
        }
        None
    }

    impl<'a> FnGen<'a> {
        fn alloc_local(&mut self, name: &str, ty: BTy) -> Result<Loc, &'static str> {
            let slot = self.next_slot;
            self.next_slot += 1;
            let loc = if self.is_zero_frame_leaf {
                if slot < LEAF_REGS.len() {
                    Loc::Reg(LEAF_REGS[slot])
                } else {
                    return Err(BIN_LIMIT);
                }
            } else if slot < 10 {
                Loc::Reg(19 + slot as u32)
            } else {
                let off = ((slot - 10) as i32 + 1) * 8;
                if off > 240 {
                    return Err(BIN_LIMIT);
                }
                Loc::Stack(off)
            };
            self.locals.insert(name.to_string(), (loc, ty));
            Ok(loc)
        }

        fn expr_maybe_float(&self, e: &Expr) -> bool {
            match &e.kind {
                ExprKind::Float(_) => true,
                ExprKind::Ident(n) => matches!(self.locals.get(n.as_str()), Some((_, BTy::Float))),
                ExprKind::Unary { expr, .. } => self.expr_maybe_float(expr),
                ExprKind::Binary { left, op, right } => {
                    *op == BinaryOp::Div
                        || self.expr_maybe_float(left)
                        || self.expr_maybe_float(right)
                }
                ExprKind::Call { callee, .. } => {
                    if let ExprKind::Field { object, field } = &callee.kind {
                        if matches!(&object.kind, ExprKind::Ident(m) if m == "math") {
                            return field == "sqrt";
                        }
                    }
                    if let ExprKind::Ident(n) = &callee.kind {
                        if matches!(n.as_str(), "floor" | "ceil") {
                            return false;
                        }
                        if let Some(sig) = self.fn_sigs.get(n.as_str()) {
                            return sig.ret == BTy::Float;
                        }
                    }
                    true
                }
                ExprKind::If { .. } => true,
                _ => false,
            }
        }

        fn reg_local(&self, e: &Expr) -> Option<(u32, BTy)> {
            if let ExprKind::Ident(n) = &e.kind {
                if let Some((Loc::Reg(r), ty)) = self.locals.get(n.as_str()).copied() {
                    return Some((r, ty));
                }
            }
            None
        }

        /// Emits a fused branch-if-false for integer comparisons (`while i < N`, `if a == b`,
        /// `while d * d <= n`, `if n % d == 0`, `if n % 2 == 0`).
        fn emit_branch_if_false(&mut self, cond: &Expr) -> Result<BranchPatch, &'static str> {
            if let ExprKind::Binary { left, op, right } = &cond.kind {
                let inv_cond = match op {
                    BinaryOp::Eq => Some(1u32), // NE
                    BinaryOp::Neq => Some(0),   // EQ
                    BinaryOp::Lt => Some(10),   // GE
                    BinaryOp::LtEq => Some(12), // GT
                    BinaryOp::Gt => Some(13),   // LE
                    BinaryOp::GtEq => Some(11), // LT
                    _ => None,
                };
                if let Some(cc) = inv_cond {
                    // Fast path 1: `(x % 2^k) == 0` / `(x % 2^k) != 0` -> single `tst` + `b.ne/eq`!
                    // Valid for all signed two's-complement integers (positive & negative).
                    if matches!(op, BinaryOp::Eq | BinaryOp::Neq)
                        && matches!(right.kind, ExprKind::Int(0))
                    {
                        if let ExprKind::Binary {
                            left: ml,
                            op: BinaryOp::Mod,
                            right: mr,
                        } = &left.kind
                        {
                            if let ExprKind::Int(d) = mr.kind {
                                if d >= 2
                                    && (d as u64).is_power_of_two()
                                    && !self.expr_maybe_float(ml)
                                {
                                    let k = (d as u64).trailing_zeros();
                                    let test_reg = if let Some((lr, BTy::Int)) = self.reg_local(ml)
                                    {
                                        lr
                                    } else {
                                        self.emit_expr(ml)?;
                                        0
                                    };
                                    // tst x_reg, #((1<<k)-1) -> ANDS XZR, Xn, imm(N=1, immr=0, imms=k-1)
                                    self.asm
                                        .emit(0xF240_001F | ((k - 1) << 10) | (test_reg << 5));
                                    let at = self.asm.pos();
                                    self.asm.emit(0);
                                    return Ok(BranchPatch::BCond(at, cc));
                                }
                            }
                        }
                    }

                    // Fast path 2: `left == 0` or `left != 0` (e.g. `n % d == 0`) -> `cbnz`/`cbz`!
                    if matches!(op, BinaryOp::Eq | BinaryOp::Neq)
                        && matches!(right.kind, ExprKind::Int(0))
                        && !self.expr_maybe_float(left)
                    {
                        let reg = if let Some((lr, BTy::Int)) = self.reg_local(left) {
                            lr
                        } else {
                            self.emit_expr(left)?;
                            0
                        };
                        let at = self.asm.pos();
                        self.asm.emit(0);
                        return Ok(if *op == BinaryOp::Eq {
                            BranchPatch::Cbnz(at, reg)
                        } else {
                            BranchPatch::Cbz(at, reg)
                        });
                    }

                    // Fast path 3: `left op imm12` (left in reg or arbitrary int expr)
                    if let ExprKind::Int(imm) = right.kind {
                        if (0..=4095).contains(&imm) && !self.expr_maybe_float(left) {
                            let lreg = if let Some((lr, BTy::Int)) = self.reg_local(left) {
                                lr
                            } else {
                                self.emit_expr(left)?;
                                0
                            };
                            self.asm
                                .emit(0xF100_001F | ((imm as u32) << 10) | (lreg << 5));
                            let at = self.asm.pos();
                            self.asm.emit(0);
                            return Ok(BranchPatch::BCond(at, cc));
                        }
                    }

                    // Fast path 4: `expr op reg_local` (e.g. `while d * d <= n`) -> ZERO push/pop!
                    if let Some((rr, BTy::Int)) = self.reg_local(right) {
                        if !matches!(left.kind, ExprKind::If { .. }) && !self.expr_maybe_float(left)
                        {
                            let lreg = if let Some((lr, BTy::Int)) = self.reg_local(left) {
                                lr
                            } else {
                                self.emit_expr(left)?;
                                0
                            };
                            self.asm.emit(0xEB00_001F | (rr << 16) | (lreg << 5)); // cmp lreg, rr
                            let at = self.asm.pos();
                            self.asm.emit(0);
                            return Ok(BranchPatch::BCond(at, cc));
                        }
                    }

                    // Fast path 5: `reg_local op expr`
                    if let Some((lr, BTy::Int)) = self.reg_local(left) {
                        if !matches!(right.kind, ExprKind::If { .. }) {
                            let rty = self.emit_expr(right)?;
                            if rty == BTy::Int {
                                self.asm.emit(0xEB00_001F | (lr << 5)); // cmp lr, x0
                                let at = self.asm.pos();
                                self.asm.emit(0);
                                return Ok(BranchPatch::BCond(at, cc));
                            }
                            return Err(BIN_LIMIT);
                        }
                    }
                }
            }
            self.emit_expr(cond)?;
            let at = self.asm.pos();
            self.asm.emit(0);
            Ok(BranchPatch::Cbz(at, 0))
        }

        fn patch_branch_if_false(&mut self, patch: BranchPatch, target: usize) {
            self.asm.patch_branch(&patch, target);
        }

        fn emit_stmts(
            &mut self,
            stmts: &[Stmt],
            tail_val: bool,
            is_fn_body: bool,
        ) -> Result<BTy, &'static str> {
            let mut last_ty = BTy::Void;
            for (pos, stmt) in stmts.iter().enumerate() {
                let is_last = pos + 1 == stmts.len();
                let is_tail = tail_val && is_last;
                match stmt {
                    Stmt::Let {
                        name,
                        ty: ann,
                        value,
                        ..
                    } => {
                        let mut ty = self.emit_expr(value)?;
                        if let Some(t) = ann {
                            let ann_ty = map_bty(t)?;
                            self.widen(ty, ann_ty);
                            ty = ann_ty;
                        }
                        if ty == BTy::Str || ty == BTy::Void {
                            return Err(refuse(stmt));
                        }
                        let loc = self
                            .alloc_local(name, ty)
                            .map_err(|_| crowded(crate::constants::stmt_span(stmt)))?;
                        self.asm.store_loc(0, loc);
                    }
                    Stmt::Assign { target, value, .. } => {
                        let ExprKind::Ident(n) = &target.kind else {
                            return Err(refuse(stmt));
                        };
                        let (loc, l_ty) =
                            *self.locals.get(n.as_str()).ok_or_else(|| refuse(stmt))?;
                        // Peephole: `x = x + imm12` or `x = x - imm12` in a register!
                        if l_ty == BTy::Int {
                            if let (Loc::Reg(dst_r), ExprKind::Binary { left, op, right }) =
                                (loc, &value.kind)
                            {
                                if matches!(&left.kind, ExprKind::Ident(ln) if ln == n) {
                                    if let ExprKind::Int(imm) = right.kind {
                                        if (0..=4095).contains(&imm) {
                                            if *op == BinaryOp::Add {
                                                self.asm.emit(
                                                    0x9100_0000
                                                        | ((imm as u32) << 10)
                                                        | (dst_r << 5)
                                                        | dst_r,
                                                );
                                                continue;
                                            }
                                            if *op == BinaryOp::Sub {
                                                self.asm.emit(
                                                    0xD100_0000
                                                        | ((imm as u32) << 10)
                                                        | (dst_r << 5)
                                                        | dst_r,
                                                );
                                                continue;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        self.emit_as(value, l_ty)?;
                        self.asm.store_loc(0, loc);
                    }
                    Stmt::Return { value, .. } => {
                        if let Some(v) = value {
                            self.emit_as(v, self.ret)?;
                        }
                        if self.is_zero_frame_leaf {
                            self.asm.emit(0xD65F_03C0); // direct ret (zero branch, zero epilogue!)
                        } else if !(is_fn_body && is_last) {
                            let p = self.asm.pos();
                            self.asm.emit(0);
                            self.ret_patches.push(p);
                        }
                    }
                    Stmt::While { cond, body, .. } => {
                        let leaf_loop = self.hoisted_mod.is_none()
                            && !expr_has_call(cond)
                            && !block_has_call(body);
                        // Hoist constant loop bound into x9 and constant modulo into (x10, x11)
                        // An inner loop would write its own limit to x9.
                        let hoisted_bound = if leaf_loop && !block_has_while(body) {
                            if let ExprKind::Binary { left, op, right } = &cond.kind {
                                let inv_cc = match op {
                                    BinaryOp::Lt => Some(10u32),   // b.ge
                                    BinaryOp::LtEq => Some(12u32), // b.gt
                                    BinaryOp::Gt => Some(13u32),   // b.le
                                    BinaryOp::GtEq => Some(11u32), // b.lt
                                    _ => None,
                                };
                                if let (Some(cc), Some((lr, BTy::Int)), ExprKind::Int(lim)) =
                                    (inv_cc, self.reg_local(left), &right.kind)
                                {
                                    self.asm.mov_imm64(9, *lim);
                                    Some((lr, cc))
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                        let prev_mod = self.hoisted_mod;
                        if leaf_loop {
                            if let Some(d) = find_const_mod_in_block(body) {
                                let (magic, shift, add_needed) = signed_div_magic(d);
                                self.asm.mov_imm64(10, magic);
                                self.asm.mov_imm64(11, d);
                                self.hoisted_mod = Some((d, shift, add_needed));
                            }
                        }
                        let top = self.asm.pos();
                        let br_exit = if let Some((lr, cc)) = hoisted_bound {
                            self.asm.emit(0xEB09_001F | (lr << 5)); // cmp lr, x9
                            let at = self.asm.pos();
                            self.asm.emit(0);
                            BranchPatch::BCond(at, cc)
                        } else {
                            self.emit_branch_if_false(cond)?
                        };
                        self.loops.push(LoopCtx {
                            break_patches: Vec::new(),
                            cont_patches: Vec::new(),
                        });
                        self.emit_block(body, false)?;
                        self.hoisted_mod = prev_mod;
                        let lctx = self.loops.pop().unwrap();
                        let j_back = self.asm.pos();
                        self.asm.emit(0);
                        self.asm.patch_b(j_back, top);
                        let end = self.asm.pos();
                        self.patch_branch_if_false(br_exit, end);
                        for bp in lctx.break_patches {
                            self.asm.patch_b(bp, end);
                        }
                        for cp in lctx.cont_patches {
                            self.asm.patch_b(cp, top);
                        }
                    }
                    Stmt::For {
                        var, iter, body, ..
                    } => {
                        let ExprKind::Binary { left, op, right } = &iter.kind else {
                            return Err(refuse(stmt));
                        };
                        let inclusive = match op {
                            BinaryOp::Range => false,
                            BinaryOp::RangeInclusive => true,
                            _ => return Err(refuse(stmt)),
                        };
                        let saved_for = self.locals.clone();
                        self.emit_expr(left)?;
                        let vloc = self
                            .alloc_local(var, BTy::Int)
                            .map_err(|_| crowded(crate::constants::stmt_span(stmt)))?;
                        self.asm.store_loc(0, vloc);
                        self.emit_expr(right)?;
                        let eloc = self
                            .alloc_local("__ae_end", BTy::Int)
                            .map_err(|_| crowded(crate::constants::stmt_span(stmt)))?;
                        self.asm.store_loc(0, eloc);

                        let top = self.asm.pos();
                        // Fused cmp + b.ge / b.gt directly on registers when available!
                        let (vr, er) = match (vloc, eloc) {
                            (Loc::Reg(vr), Loc::Reg(er)) => (vr, er),
                            _ => {
                                self.asm.load_loc(1, vloc);
                                self.asm.load_loc(0, eloc);
                                (1, 0)
                            }
                        };
                        self.asm.emit(0xEB00_001F | (er << 16) | (vr << 5)); // cmp vr, er
                        let exit_cc = if inclusive { 12u32 } else { 10u32 }; // GT=12, GE=10
                        let j_exit = self.asm.pos();
                        self.asm.emit(0);

                        self.loops.push(LoopCtx {
                            break_patches: Vec::new(),
                            cont_patches: Vec::new(),
                        });
                        self.emit_block(body, false)?;
                        let lctx = self.loops.pop().unwrap();

                        let step = self.asm.pos();
                        if let Loc::Reg(vr) = vloc {
                            self.asm.emit(0x9100_0400 | (vr << 5) | vr); // add vr, vr, #1
                        } else {
                            self.asm.load_loc(0, vloc);
                            self.asm.emit(0x9100_0400);
                            self.asm.store_loc(0, vloc);
                        }
                        let j_back = self.asm.pos();
                        self.asm.emit(0);
                        self.asm.patch_b(j_back, top);
                        let end = self.asm.pos();
                        self.asm.patch_bcond(j_exit, exit_cc, end);
                        for bp in lctx.break_patches {
                            self.asm.patch_b(bp, end);
                        }
                        for cp in lctx.cont_patches {
                            self.asm.patch_b(cp, step);
                        }
                        self.locals = saved_for;
                    }
                    Stmt::Break(_) => {
                        let p = self.asm.pos();
                        self.asm.emit(0);
                        self.loops
                            .last_mut()
                            .ok_or_else(|| refuse(stmt))?
                            .break_patches
                            .push(p);
                    }
                    Stmt::Continue(_) => {
                        let p = self.asm.pos();
                        self.asm.emit(0);
                        self.loops
                            .last_mut()
                            .ok_or_else(|| refuse(stmt))?
                            .cont_patches
                            .push(p);
                    }
                    Stmt::Expr(e) => {
                        last_ty = self.emit_expr(e)?;
                        if is_tail {
                            break;
                        }
                    }
                    _ => return Err(refuse(stmt)),
                }
            }
            Ok(last_ty)
        }

        fn emit_block(&mut self, block: &Block, tail_val: bool) -> Result<BTy, &'static str> {
            let saved_locals = self.locals.clone();
            let last_ty = self.emit_stmts(&block.stmts, tail_val, false)?;
            self.locals = saved_locals;
            Ok(last_ty)
        }

        fn stop_if(&mut self, cond: u32, why: Stop) {
            let at = self.asm.pos();
            self.asm.emit(0);
            self.asm.stops.push((BranchPatch::BCond(at, cond), why));
        }

        /// Makes the Int in x0 a Float where the program asks for one.
        fn widen(&mut self, from: BTy, to: BTy) {
            if from == BTy::Int && to == BTy::Float {
                self.asm.emit(0x9E62_0000); // scvtf d0, x0
                self.asm.emit(0x9E66_0000); // fmov x0, d0
            }
        }

        fn emit_as(&mut self, expr: &Expr, to: BTy) -> Result<(), &'static str> {
            let from = self.emit_expr(expr)?;
            self.widen(from, to);
            Ok(())
        }

        /// The operations `number.smoke` is written with.
        fn emit_primitive(&mut self, name: &str, args: &[CallArg]) -> Result<BTy, &'static str> {
            self.emit_expr(&args[0].value)?;
            if name == "__peek" {
                self.asm.emit(0xF940_0000); // ldr x0, [x0]
                return Ok(BTy::Int);
            }
            self.asm.push_x0();
            self.emit_expr(&args[1].value)?;
            if name == "__write" {
                self.asm.mov_reg(2, 0);
                self.asm.pop_reg(1);
                self.asm.mov_imm64(0, 1);
                self.asm.emit_syscall_write();
                return Ok(BTy::Void);
            }
            self.asm.pop_reg(1);
            let (code, ty) = match name {
                "__poke" => (0xF900_0020, BTy::Void),  // str x0, [x1]
                "__poke8" => (0x3900_0020, BTy::Void), // strb w0, [x1]
                "__shl" => (0x9AC0_2020, BTy::Int),    // lsl x0, x1, x0
                "__shr" => (0x9AC0_2420, BTy::Int),    // lsr x0, x1, x0
                _ => return Err(BIN_LIMIT),
            };
            self.asm.emit(code);
            Ok(ty)
        }

        fn emit_expr(&mut self, expr: &Expr) -> Result<BTy, &'static str> {
            let result = self.lower_expr(expr);
            refused::watch(expr.span, result)
        }

        fn lower_expr(&mut self, expr: &Expr) -> Result<BTy, &'static str> {
            match &expr.kind {
                ExprKind::Int(n) => {
                    self.asm.mov_imm64(0, *n);
                    Ok(BTy::Int)
                }
                ExprKind::Float(f) => {
                    self.asm.mov_imm64(0, f.to_bits() as i64);
                    Ok(BTy::Float)
                }
                ExprKind::Bool(b) => {
                    self.asm.mov_imm64(0, if *b { 1 } else { 0 });
                    Ok(BTy::Bool)
                }
                ExprKind::Ident(n) => {
                    let (loc, ty) = *self.locals.get(n.as_str()).ok_or(BIN_LIMIT)?;
                    self.asm.load_loc(0, loc);
                    Ok(ty)
                }
                ExprKind::Unary { op, expr } => {
                    let ty = self.emit_expr(expr)?;
                    match op {
                        UnaryOp::Neg if ty == BTy::Int => {
                            self.asm.emit(0xCB00_03E0);
                            Ok(BTy::Int)
                        }
                        UnaryOp::Neg if ty == BTy::Float => {
                            self.asm.emit(0x9E67_0000); // fmov d0, x0
                            self.asm.emit(0x1E61_4000); // fneg d0, d0
                            self.asm.emit(0x9E66_0000); // fmov x0, d0
                            Ok(BTy::Float)
                        }
                        UnaryOp::Not if ty == BTy::Bool => {
                            self.asm.emit(0xF100_001F);
                            self.asm.emit(0x9A9F_17E0);
                            Ok(BTy::Bool)
                        }
                        _ => Err(BIN_LIMIT),
                    }
                }
                ExprKind::Binary { left, op, right } => {
                    if *op == BinaryOp::And {
                        self.emit_expr(left)?;
                        let j_false = self.asm.pos();
                        self.asm.emit(0);
                        self.emit_expr(right)?;
                        let end = self.asm.pos();
                        self.asm.patch_cbz(j_false, 0, end);
                        return Ok(BTy::Bool);
                    }
                    if *op == BinaryOp::Or {
                        self.emit_expr(left)?;
                        let j_true = self.asm.pos();
                        self.asm.emit(0);
                        self.emit_expr(right)?;
                        let end = self.asm.pos();
                        self.asm.patch_cbnz(j_true, 0, end);
                        return Ok(BTy::Bool);
                    }
                    // Fast path: constant divisor magic-number strength reduction (Int % C)
                    if *op == BinaryOp::Mod {
                        if let ExprKind::Int(d) = right.kind {
                            if d >= 2 {
                                let lty = self.emit_expr(left)?;
                                if lty == BTy::Int {
                                    if let Some((hd, shift, add_needed)) = self.hoisted_mod {
                                        if hd == d {
                                            // Use pre-hoisted x10 = magic, x11 = d (ZERO constant load in loop!)
                                            self.asm.mov_reg(1, 0);
                                            self.asm.emit(0x9B4A_7C22); // smulh x2, x1, x10
                                            if add_needed {
                                                self.asm.emit(0x8B01_0042); // add x2, x2, x1
                                            }
                                            if shift > 0 {
                                                self.asm.emit(0x9340_FC42 | (shift << 16));
                                                // asr x2, x2, #shift
                                            }
                                            self.asm.emit(0x8B41_FC42); // add x2, x2, x1, lsr #63
                                            self.asm.emit(0x9B0B_8440); // msub x0, x2, x11, x1
                                            return Ok(BTy::Int);
                                        }
                                    }
                                    self.asm.mov_reg(1, 0);
                                    self.asm.emit_const_sdiv_or_mod(1, d, true);
                                    return Ok(BTy::Int);
                                }
                                return Err(BIN_LIMIT);
                            }
                        }
                    }
                    // Fast path: int expr +/- small immediate (ZERO stack push/pop!)
                    if matches!(op, BinaryOp::Add | BinaryOp::Sub) && !self.expr_maybe_float(left) {
                        if let ExprKind::Int(imm) = right.kind {
                            if (0..=4095).contains(&imm) {
                                let base = if *op == BinaryOp::Add {
                                    0x9100_0000
                                } else {
                                    0xD100_0000
                                };
                                let lr = if let Some((r, BTy::Int)) = self.reg_local(left) {
                                    r
                                } else {
                                    self.emit_expr(left)?;
                                    0
                                };
                                self.asm.emit(base | ((imm as u32) << 10) | (lr << 5));
                                return Ok(BTy::Int);
                            }
                        }
                    }
                    // Fast path: register-register & callee-saved temp across calls (ZERO stack push/pop!)
                    let fast_left = if !matches!(right.kind, ExprKind::If { .. }) {
                        self.reg_local(left)
                    } else {
                        None
                    };
                    let fast_right =
                        if fast_left.is_none() && !matches!(left.kind, ExprKind::If { .. }) {
                            self.reg_local(right)
                        } else {
                            None
                        };
                    let mut used_temp_reg = false;
                    let (lreg, rreg, lty, rty) = if let Some((lr, lty)) = fast_left {
                        if let Some((rr, rty)) = self.reg_local(right) {
                            (lr, rr, lty, rty)
                        } else {
                            let rty = self.emit_expr(right)?;
                            (lr, 0, lty, rty)
                        }
                    } else if let Some((rr, rty)) = fast_right {
                        let lty = self.emit_expr(left)?;
                        (0, rr, lty, rty)
                    } else if expr_has_call(right) && self.temp_cursor < self.temp_limit {
                        let tr = 19 + self.temp_cursor as u32;
                        self.temp_cursor += 1;
                        used_temp_reg = true;
                        let lty = self.emit_expr(left)?;
                        self.asm.mov_reg(tr, 0);
                        let rty = self.emit_expr(right)?;
                        (tr, 0, lty, rty)
                    } else {
                        let lty = self.emit_expr(left)?;
                        self.asm.push_x0();
                        let rty = self.emit_expr(right)?;
                        self.asm.pop_reg(1);
                        (1, 0, lty, rty)
                    };
                    if used_temp_reg {
                        self.temp_cursor -= 1;
                    }
                    if lty == BTy::Float || rty == BTy::Float {
                        // Load left into d0, right into d1 (promoting Int -> Float if mixed)
                        if lty == BTy::Int {
                            self.asm.emit(0x9E62_0000 | (lreg << 5)); // scvtf d0, lreg
                        } else {
                            self.asm.emit(0x9E67_0000 | (lreg << 5)); // fmov d0, lreg
                        }
                        if rty == BTy::Int {
                            self.asm.emit(0x9E62_0001 | (rreg << 5)); // scvtf d1, rreg
                        } else {
                            self.asm.emit(0x9E67_0001 | (rreg << 5)); // fmov d1, rreg
                        }
                        return match op {
                            BinaryOp::Add => {
                                self.asm.emit(0x1E61_2800);
                                self.asm.emit(0x9E66_0000);
                                Ok(BTy::Float)
                            }
                            BinaryOp::Sub => {
                                self.asm.emit(0x1E61_3800);
                                self.asm.emit(0x9E66_0000);
                                Ok(BTy::Float)
                            }
                            BinaryOp::Mul => {
                                self.asm.emit(0x1E61_0800);
                                self.asm.emit(0x9E66_0000);
                                Ok(BTy::Float)
                            }
                            BinaryOp::Div => {
                                // A divisor of -0 counts as 0, see `js_expr`.
                                self.asm.emit(0x9E67_03E2); // fmov d2, xzr
                                self.asm.emit(0x1E62_2821); // fadd d1, d1, d2
                                self.asm.emit(0x1E61_1800);
                                self.asm.emit(0x9E66_0000);
                                Ok(BTy::Float)
                            }
                            BinaryOp::Eq
                            | BinaryOp::Neq
                            | BinaryOp::Lt
                            | BinaryOp::LtEq
                            | BinaryOp::Gt
                            | BinaryOp::GtEq => {
                                self.asm.emit(0x1E61_2000); // fcmp d0, d1
                                let cond = match op {
                                    BinaryOp::Eq => 0u32, // EQ
                                    BinaryOp::Neq => 1,   // NE
                                    BinaryOp::Lt => 4,    // MI
                                    BinaryOp::LtEq => 9,  // LS
                                    BinaryOp::Gt => 12,   // GT
                                    BinaryOp::GtEq => 10, // GE
                                    _ => unreachable!(),
                                };
                                self.asm.emit(0x9A9F_07E0 | ((cond ^ 1) << 12));
                                Ok(BTy::Bool)
                            }
                            _ => Err(BIN_LIMIT),
                        };
                    }
                    let sides = (rreg << 16) | (lreg << 5);
                    let checked = !self.helper && may_overflow(left, *op, right);
                    match op {
                        BinaryOp::Add | BinaryOp::Sub => {
                            let sub = if *op == BinaryOp::Sub { 0x4000_0000 } else { 0 };
                            let flags = if checked { 0x2000_0000 } else { 0 };
                            self.asm.emit((0x8B00_0000 | sub | flags) | sides); // add(s)/sub(s)
                            if checked {
                                self.stop_if(6, Stop::TooLarge); // vs
                            }
                            Ok(BTy::Int)
                        }
                        BinaryOp::Mul => {
                            if checked {
                                self.asm.emit(0x9B40_7C02 | sides); // smulh x2, l, r
                            }
                            self.asm.emit(0x9B00_7C00 | sides);
                            if checked {
                                self.asm.emit(0xEB80_FC5F); // cmp x2, x0, asr #63
                                self.stop_if(1, Stop::TooLarge); // ne
                            }
                            Ok(BTy::Int)
                        }
                        BinaryOp::Div => {
                            // Smoke semantics: Int / Int produces Float (matches typeck.rs & JS)
                            self.asm.emit(0x9E62_0000 | (lreg << 5)); // scvtf d0, lreg
                            self.asm.emit(0x9E62_0001 | (rreg << 5)); // scvtf d1, rreg
                            self.asm.emit(0x1E61_1800); // fdiv d0, d0, d1
                            self.asm.emit(0x9E66_0000); // fmov x0, d0
                            Ok(BTy::Float)
                        }
                        BinaryOp::Mod => {
                            if !matches!(right.kind, ExprKind::Int(d) if d != 0) {
                                let at = self.asm.pos();
                                self.asm.emit(0);
                                self.asm
                                    .stops
                                    .push((BranchPatch::Cbz(at, rreg), Stop::Remainder));
                            }
                            self.asm.emit(0x9AC0_0C02 | (rreg << 16) | (lreg << 5));
                            self.asm.emit(0x9B00_8040 | (rreg << 16) | (lreg << 10));
                            Ok(BTy::Int)
                        }
                        BinaryOp::Eq
                        | BinaryOp::Neq
                        | BinaryOp::Lt
                        | BinaryOp::LtEq
                        | BinaryOp::Gt
                        | BinaryOp::GtEq => {
                            self.asm.emit(0xEB00_001F | (rreg << 16) | (lreg << 5));
                            let cond = match op {
                                BinaryOp::Eq => 0u32,
                                BinaryOp::Neq => 1,
                                BinaryOp::GtEq => 10,
                                BinaryOp::Lt => 11,
                                BinaryOp::Gt => 12,
                                BinaryOp::LtEq => 13,
                                _ => unreachable!(),
                            };
                            self.asm.emit(0x9A9F_07E0 | ((cond ^ 1) << 12));
                            Ok(BTy::Bool)
                        }
                        _ => Err(BIN_LIMIT),
                    }
                }
                ExprKind::If {
                    cond,
                    then_block,
                    else_block,
                } => {
                    let br_else = self.emit_branch_if_false(cond)?;
                    let has_else = else_block.is_some();
                    let ty = self.emit_block(then_block, has_else)?;
                    if let Some(eb) = else_block {
                        let j_end = self.asm.pos();
                        self.asm.emit(0);
                        let else_pos = self.asm.pos();
                        self.patch_branch_if_false(br_else, else_pos);
                        let other = self.emit_block(eb, true)?;
                        if mixed(ty, other) {
                            return Err(BIN_LIMIT);
                        }
                        let end_pos = self.asm.pos();
                        self.asm.patch_b(j_end, end_pos);
                        Ok(ty)
                    } else {
                        let end_pos = self.asm.pos();
                        self.patch_branch_if_false(br_else, end_pos);
                        Ok(BTy::Void)
                    }
                }
                ExprKind::Call { callee, args } => {
                    if let ExprKind::Field { object, field } = &callee.kind {
                        if matches!(&object.kind, ExprKind::Ident(m) if m == "math")
                            && field == "sqrt"
                            && args.len() == 1
                        {
                            let ty = self.emit_expr(&args[0].value)?;
                            if ty == BTy::Int {
                                self.asm.emit(0x9E62_0000);
                            } else if ty == BTy::Float {
                                self.asm.emit(0x9E67_0000);
                            } else {
                                return Err(BIN_LIMIT);
                            }
                            self.asm.emit(0x1E61_C000); // fsqrt d0, d0
                            self.asm.emit(0x9E66_0000); // fmov x0, d0
                            return Ok(BTy::Float);
                        }
                        return Err(BIN_LIMIT);
                    }
                    let ExprKind::Ident(n) = &callee.kind else {
                        return Err(BIN_LIMIT);
                    };
                    if matches!(n.as_str(), "floor" | "ceil") && args.len() == 1 {
                        if self.emit_expr(&args[0].value)? == BTy::Float {
                            self.asm.emit(0x9E67_0000); // fmov d0, x0
                            self.asm.mov_imm64(1, INT_END);
                            self.asm.emit(0x9E67_0021); // fmov d1, x1
                            self.asm.emit(0x1E60_C002); // fabs d2, d0
                            self.asm.emit(0x1E61_2040); // fcmp d2, d1
                            self.stop_if(5, Stop::TooLarge); // pl: not smaller, or NaN
                            self.asm.emit(match n.as_str() {
                                "floor" => 0x9E70_0000, // fcvtms x0, d0
                                _ => 0x9E68_0000,       // fcvtps x0, d0
                            });
                        }
                        return Ok(BTy::Int);
                    }
                    if n == "abs" && args.len() == 1 {
                        let ty = self.emit_expr(&args[0].value)?;
                        if ty == BTy::Float {
                            self.asm.emit(0x9E67_0000); // fmov d0, x0
                            self.asm.emit(0x1E60_C000); // fabs d0, d0
                            self.asm.emit(0x9E66_0000); // fmov x0, d0
                        } else {
                            self.asm.emit(0xF100_001F); // cmp x0, #0
                            self.asm.emit(0xDA80_A400); // cneg x0, x0, lt
                        }
                        return Ok(ty);
                    }
                    if matches!(n.as_str(), "min" | "max") && args.len() == 2 {
                        let a = self.emit_expr(&args[0].value)?;
                        self.asm.push_x0();
                        let b = self.emit_expr(&args[1].value)?;
                        self.asm.pop_reg(1);
                        if (a, b) != (BTy::Int, BTy::Int) {
                            return Err(BIN_LIMIT);
                        }
                        self.asm.emit(0xEB00_003F); // cmp x1, x0
                        self.asm.emit(match n.as_str() {
                            "min" => 0x9A80_B020, // csel x0, x1, x0, lt
                            _ => 0x9A80_C020,     // csel x0, x1, x0, gt
                        });
                        return Ok(BTy::Int);
                    }
                    if n == "print" && args.len() == 1 {
                        if let ExprKind::Str(s) = &args[0].value.kind {
                            let mut bytes = s.as_bytes().to_vec();
                            bytes.push(b'\n');
                            let len = bytes.len() as i64;
                            let sid = self.asm.add_string(bytes);
                            self.asm.mov_imm64(0, 1);
                            let at = self.asm.pos();
                            self.asm.emit(0);
                            self.asm.str_patches.push((at, sid, 1));
                            self.asm.mov_imm64(2, len);
                            self.asm.emit_syscall_write();
                            return Ok(BTy::Void);
                        }
                        let ty = self.emit_expr(&args[0].value)?;
                        match ty {
                            BTy::Int => {
                                let at = self.asm.pos();
                                self.asm.emit(0);
                                self.asm.print_i64_patches.push(at);
                                return Ok(BTy::Void);
                            }
                            BTy::Float => {
                                let at = self.asm.pos();
                                self.asm.emit(0);
                                self.asm.print_f64_patches.push(at);
                                return Ok(BTy::Void);
                            }
                            BTy::Bool => {
                                let j_false = self.asm.pos();
                                self.asm.emit(0);
                                self.asm.mov_imm64(0, 1);
                                let at_t = self.asm.pos();
                                self.asm.emit(0);
                                self.asm.str_patches.push((at_t, self.true_str, 1));
                                self.asm.mov_imm64(2, 5);
                                self.asm.emit_syscall_write();
                                let j_end = self.asm.pos();
                                self.asm.emit(0);
                                let fpos = self.asm.pos();
                                self.asm.patch_cbz(j_false, 0, fpos);
                                self.asm.mov_imm64(0, 1);
                                let at_f = self.asm.pos();
                                self.asm.emit(0);
                                self.asm.str_patches.push((at_f, self.false_str, 1));
                                self.asm.mov_imm64(2, 6);
                                self.asm.emit_syscall_write();
                                let epos = self.asm.pos();
                                self.asm.patch_b(j_end, epos);
                                return Ok(BTy::Void);
                            }
                            _ => return Err(BIN_LIMIT),
                        }
                    }
                    if self.helper && n.starts_with("__") && !n.starts_with("__ae_") {
                        return self.emit_primitive(n, args);
                    }
                    let sigs = self.fn_sigs;
                    let sig = sigs.get(n.as_str()).ok_or(BIN_LIMIT)?;
                    if args.len() != sig.params.len() || args.iter().any(|a| a.name.is_some()) {
                        return Err(BIN_LIMIT);
                    }
                    match args.len() {
                        0 => {}
                        1 => {
                            // Fast path: 1-arg call leaves arg0 directly in x0 (ZERO push/pop!)
                            self.emit_as(&args[0].value, sig.params[0])?;
                        }
                        _ => {
                            for (a, to) in args.iter().zip(&sig.params) {
                                self.emit_as(&a.value, *to)?;
                                self.asm.push_x0();
                            }
                            for i in (0..args.len()).rev() {
                                self.asm.pop_reg(i as u32);
                            }
                        }
                    }
                    let at = self.asm.pos();
                    self.asm.emit(0);
                    self.asm.call_patches.push((at, sig.index));
                    Ok(sig.ret)
                }
                _ => Err(BIN_LIMIT),
            }
        }
    }

    pub fn compile_program(code: &Code, darwin: bool) -> Result<Vec<u8>, &'static str> {
        let mut asm = Asm::new(darwin);
        let true_str = asm.add_string(b"true\n".to_vec());
        let false_str = asm.add_string(b"false\n".to_vec());

        // Entry stub `_start`: call main(), then exit(0)
        let call_main_at = asm.pos();
        asm.emit(0);
        asm.call_patches.push((call_main_at, code.main));
        asm.mov_imm64(0, 0);
        asm.emit_syscall_exit();

        let mut fn_addrs = Vec::with_capacity(code.fns.len());
        for (index, f) in code.fns.iter().enumerate() {
            fn_addrs.push(asm.pos());
            let helper = index >= code.helpers;
            if helper && asm.print_f64_patches.is_empty() {
                continue;
            }
            let consts = if helper { &[] } else { code.consts };
            let total_locals = f.params.len() + consts.len() + count_block_locals(&f.body);
            let is_leaf =
                !block_has_call(&f.body) && consts.iter().all(|c| !expr_has_call(&c.value));
            let is_zero_frame_leaf = is_leaf && total_locals <= LEAF_REGS.len();

            // Shrink-wrapping: hoist base-case early return on param 0 BEFORE prologue
            // (eliminates 50%+ of stack frame traffic in recursive functions like fib!)
            let mut body_start_idx = 0usize;
            if !is_zero_frame_leaf
                && consts.is_empty()
                && !f.params.is_empty()
                && f.return_type.as_ref().is_some_and(|t| t.name != "Float")
                && map_bty(&f.params[0].ty).ok() == Some(BTy::Int)
            {
                if let Some(Stmt::Expr(Expr {
                    kind:
                        ExprKind::If {
                            cond,
                            then_block,
                            else_block: None,
                        },
                    ..
                })) = f.body.stmts.first()
                {
                    if let (
                        ExprKind::Binary { left, op, right },
                        [Stmt::Return {
                            value: Some(ret_v), ..
                        }],
                    ) = (&cond.kind, then_block.stmts.as_slice())
                    {
                        let inv_cc = match op {
                            BinaryOp::Eq => Some(1u32),
                            BinaryOp::Neq => Some(0),
                            BinaryOp::Lt => Some(10),
                            BinaryOp::LtEq => Some(12),
                            BinaryOp::Gt => Some(13),
                            BinaryOp::GtEq => Some(11),
                            _ => None,
                        };
                        let p0 = &f.params[0].name;
                        if let (Some(cc), ExprKind::Ident(ln), ExprKind::Int(imm)) =
                            (inv_cc, &left.kind, &right.kind)
                        {
                            if ln == p0 && (0..=4095).contains(imm) {
                                let ret_const = match &ret_v.kind {
                                    ExprKind::Ident(rn) if rn == p0 => Some(None),
                                    ExprKind::Int(v) => Some(Some(*v)),
                                    ExprKind::Bool(b) => Some(Some(if *b { 1 } else { 0 })),
                                    _ => None,
                                };
                                if let Some(opt_imm) = ret_const {
                                    asm.emit(0xF100_001F | ((*imm as u32) << 10)); // cmp x0, #imm
                                    let j_pro = asm.pos();
                                    asm.emit(0);
                                    if let Some(v) = opt_imm {
                                        asm.mov_imm64(0, v);
                                    }
                                    asm.emit(0xD65F_03C0); // ret!
                                    let pro_pos = asm.pos();
                                    asm.patch_bcond(j_pro, cc, pro_pos);
                                    body_start_idx = 1;
                                }
                            }
                        }
                    }
                }
            }

            let call_temps = if is_zero_frame_leaf {
                0
            } else {
                count_block_call_temps(&f.body)
            };
            let temp_base = total_locals.min(10);
            let temp_limit = (total_locals + call_temps).min(10);
            let callee_pairs = if is_zero_frame_leaf {
                0
            } else {
                temp_limit.div_ceil(2)
            };
            let stack_locals = if is_zero_frame_leaf {
                0
            } else {
                total_locals.saturating_sub(10)
            };
            let stack_bytes = if stack_locals == 0 {
                0u32
            } else {
                let raw = (stack_locals * 8).div_ceil(16) * 16;
                if raw > 240 {
                    return Err(crowded(f.name_span));
                }
                raw as u32
            };
            let save_bytes = ((1 + callee_pairs) * 16) as i32;

            if !is_zero_frame_leaf {
                // stp x29, x30, [sp, #-save_bytes]!
                let imm7_neg = ((-save_bytes / 8) as u32) & 0x7F;
                asm.emit(0xA980_0000 | (imm7_neg << 15) | (30 << 10) | (31 << 5) | 29);
                for p in 0..callee_pairs {
                    let r1 = 19 + (p as u32) * 2;
                    let r2 = r1 + 1;
                    let off_slots = ((1 + p) * 2) as u32;
                    // stp r1, r2, [sp, #(16 + 16*p)]
                    asm.emit(
                        0xA900_0000 | ((off_slots & 0x7F) << 15) | (r2 << 10) | (31 << 5) | r1,
                    );
                }
                if stack_bytes > 0 {
                    asm.emit(0x9100_03FD); // mov x29, sp
                    asm.emit(0xD100_03FF | (stack_bytes << 10)); // sub sp, sp, #stack_bytes
                }
            }

            let ret = match &f.return_type {
                Some(t) => map_bty(t)?,
                None => BTy::Void,
            };
            let mut fg = FnGen {
                asm: &mut asm,
                fn_sigs: code.sigs,
                ret,
                helper,
                locals: HashMap::new(),
                next_slot: 0,
                is_zero_frame_leaf,
                temp_cursor: temp_base,
                temp_limit,
                ret_patches: Vec::new(),
                loops: Vec::new(),
                hoisted_mod: None,
                true_str,
                false_str,
            };
            for (i, p) in f.params.iter().enumerate() {
                let pt = map_bty(&p.ty)?;
                let loc = fg.alloc_local(&p.name, pt)?;
                fg.asm.store_loc(i as u32, loc);
            }
            for c in consts {
                let cty = fg.emit_expr(&c.value)?;
                let loc = fg.alloc_local(&c.name, cty)?;
                fg.asm.store_loc(0, loc);
            }
            let has_ret = f.return_type.as_ref().is_some_and(|t| t.name != "Void");
            let tail = fg.emit_stmts(&f.body.stmts[body_start_idx..], has_ret, true)?;
            fg.widen(tail, ret);

            let epilogue = fg.asm.pos();
            for rp in fg.ret_patches {
                fg.asm.patch_b(rp, epilogue);
            }
            if is_zero_frame_leaf {
                asm.emit(0xD65F_03C0);
            } else {
                if stack_bytes > 0 {
                    asm.emit(0x9100_03BF); // mov sp, x29
                }
                for p in (0..callee_pairs).rev() {
                    let r1 = 19 + (p as u32) * 2;
                    let r2 = r1 + 1;
                    let off_slots = ((1 + p) * 2) as u32;
                    // ldp r1, r2, [sp, #(16 + 16*p)]
                    asm.emit(
                        0xA940_0000 | ((off_slots & 0x7F) << 15) | (r2 << 10) | (31 << 5) | r1,
                    );
                }
                let imm7_pos = ((save_bytes / 8) as u32) & 0x7F;
                // ldp x29, x30, [sp], #save_bytes
                asm.emit(0xA8C0_0000 | (imm7_pos << 15) | (30 << 10) | (31 << 5) | 29);
                asm.emit(0xD65F_03C0);
            }
        }

        let print_i64_addr = asm.emit_print_i64_helper();
        let print_f64_addr = if asm.print_f64_patches.is_empty() {
            None
        } else {
            Some(asm.emit_print_f64_helper(code.sigs[PRINT_FLOAT].index))
        };
        asm.emit_stops();
        Ok(asm.finalize(&fn_addrs, print_i64_addr, print_f64_addr))
    }
}

// ============================================================================
// Direct x86_64 Code Generator (Linux x86_64 ELF64 & Windows x86_64 PE32+)
// ============================================================================

mod x86_64 {
    use super::*;

    const CALLEE_REGS: [u8; 5] = [3, 12, 13, 14, 15]; // rbx, r12..r15 (callee-saved on SysV & Win64)
    const ARG_REGS: [u8; 6] = [7, 6, 2, 1, 8, 9]; // internal ABI: rdi, rsi, rdx, rcx, r8, r9

    pub struct Compiled {
        pub code: Vec<u8>,
        pub iat_get_std_handle: Vec<usize>,
        pub iat_write_file: Vec<usize>,
        pub iat_exit_process: Vec<usize>,
    }

    #[derive(Clone, Copy)]
    enum Loc {
        Reg(u8),
        Stack(i32),
    }

    struct LoopCtx {
        break_patches: Vec<usize>,
        cont_patches: Vec<usize>,
    }

    struct Asm {
        buf: Vec<u8>,
        strings: Vec<Vec<u8>>,
        str_patches: Vec<(usize, usize)>,
        call_patches: Vec<(usize, usize)>,
        print_i64_patches: Vec<usize>,
        print_f64_patches: Vec<usize>,
        /// Jumps out of the program when a value makes no sense.
        stops: Vec<(usize, Stop)>,
        win_write_patches: Vec<usize>,
        win_error_patches: Vec<usize>,
        iat_get_std_handle: Vec<usize>,
        iat_write_file: Vec<usize>,
        iat_exit_process: Vec<usize>,
        windows: bool,
    }

    impl Asm {
        fn new(windows: bool) -> Self {
            Self {
                buf: Vec::new(),
                strings: Vec::new(),
                str_patches: Vec::new(),
                call_patches: Vec::new(),
                print_i64_patches: Vec::new(),
                print_f64_patches: Vec::new(),
                stops: Vec::new(),
                win_write_patches: Vec::new(),
                win_error_patches: Vec::new(),
                iat_get_std_handle: Vec::new(),
                iat_write_file: Vec::new(),
                iat_exit_process: Vec::new(),
                windows,
            }
        }
        fn pos(&self) -> usize {
            self.buf.len()
        }
        fn emit(&mut self, bytes: &[u8]) {
            self.buf.extend_from_slice(bytes);
        }
        fn add_string(&mut self, bytes: Vec<u8>) -> usize {
            let id = self.strings.len();
            self.strings.push(bytes);
            id
        }
        fn mov_rr(&mut self, dst: u8, src: u8) {
            if dst == src {
                return;
            }
            let rex = 0x48 | ((src >> 3) << 2) | (dst >> 3);
            let modrm = 0xC0 | ((src & 7) << 3) | (dst & 7);
            self.emit(&[rex, 0x89, modrm]);
        }
        fn mov_imm64(&mut self, dst: u8, v: i64) {
            let rex = 0x48 | (dst >> 3);
            self.buf.push(rex);
            self.buf.push(0xB8 + (dst & 7));
            self.buf.extend_from_slice(&v.to_le_bytes());
        }
        fn load_loc(&mut self, dst: u8, loc: Loc) {
            match loc {
                Loc::Reg(r) => self.mov_rr(dst, r),
                Loc::Stack(off) => {
                    let rex = 0x48 | ((dst >> 3) << 2);
                    let modrm = 0x85 | ((dst & 7) << 3);
                    self.emit(&[rex, 0x8B, modrm]);
                    self.buf.extend_from_slice(&(-off).to_le_bytes());
                }
            }
        }
        fn store_loc(&mut self, src: u8, loc: Loc) {
            match loc {
                Loc::Reg(r) => self.mov_rr(r, src),
                Loc::Stack(off) => {
                    let rex = 0x48 | ((src >> 3) << 2);
                    let modrm = 0x85 | ((src & 7) << 3);
                    self.emit(&[rex, 0x89, modrm]);
                    self.buf.extend_from_slice(&(-off).to_le_bytes());
                }
            }
        }
        fn emit_jmp_placeholder(&mut self) -> usize {
            self.buf.push(0xE9);
            let at = self.pos();
            self.emit(&[0, 0, 0, 0]);
            at
        }
        fn emit_jcc_placeholder(&mut self, jcc_op2: u8) -> usize {
            self.emit(&[0x0F, jcc_op2]);
            let at = self.pos();
            self.emit(&[0, 0, 0, 0]);
            at
        }
        fn emit_jz_placeholder(&mut self) -> usize {
            self.emit(&[0x48, 0x85, 0xC0, 0x0F, 0x84]);
            let at = self.pos();
            self.emit(&[0, 0, 0, 0]);
            at
        }
        fn emit_jnz_placeholder(&mut self) -> usize {
            self.emit(&[0x48, 0x85, 0xC0, 0x0F, 0x85]);
            let at = self.pos();
            self.emit(&[0, 0, 0, 0]);
            at
        }
        fn patch_rel32(&mut self, at: usize, target: usize) {
            let rel = (target as isize - (at as isize + 4)) as i32;
            self.buf[at..at + 4].copy_from_slice(&rel.to_le_bytes());
        }
        /// Writes `rdx` bytes from `rsi` to stdout (Linux syscall or Win32 helper).
        fn emit_write_rsi_rdx(&mut self) {
            if self.windows {
                self.buf.push(0xE8);
                let at = self.pos();
                self.emit(&[0, 0, 0, 0]);
                self.win_write_patches.push(at);
            } else {
                self.emit(&[0xB8, 1, 0, 0, 0]); // mov eax, 1 (SYS_write)
                self.emit(&[0xBF, 1, 0, 0, 0]); // mov edi, 1 (stdout)
                self.emit(&[0x0F, 0x05]); // syscall
            }
        }
        /// Constant signed division/mod of `rax` by `d >= 2` via magic high-multiply (zero `idiv`).
        fn emit_const_sdiv_or_mod_rax(&mut self, d: i64, is_mod: bool) {
            let (magic, shift, add_needed) = signed_div_magic(d);
            // Save original n in rcx
            self.mov_rr(1, 0); // mov rcx, rax
            self.mov_imm64(10, magic); // mov r10, magic
            self.emit(&[0x49, 0xF7, 0xEA]); // imul r10 (rdx:rax = rax * r10)
            if add_needed {
                self.emit(&[0x48, 0x01, 0xCA]); // add rdx, rcx
            }
            if shift > 0 {
                self.emit(&[0x48, 0xC1, 0xFA, shift as u8]); // sar rdx, shift
            }
            // r8 = (rcx as u64) >> 63; rdx += r8
            self.mov_rr(8, 1);
            self.emit(&[0x49, 0xC1, 0xE8, 63]); // shr r8, 63
            self.emit(&[0x4C, 0x01, 0xC2]); // add rdx, r8
            if is_mod {
                self.mov_imm64(10, d);
                self.emit(&[0x49, 0x0F, 0xAF, 0xD2]); // imul rdx, r10
                self.mov_rr(0, 1); // mov rax, rcx
                self.emit(&[0x48, 0x29, 0xD0]); // sub rax, rdx
            } else {
                self.mov_rr(0, 2); // mov rax, rdx
            }
        }
        /// void ae_win_write(rsi=buf, rdx=len) using Win64 ABI. `handle` is -11 for the
        /// output and -12 for errors.
        fn emit_win_write_helper(&mut self, handle: i32) -> usize {
            let entry = self.pos();
            self.emit(&[0x55, 0x48, 0x89, 0xE5]); // push rbp; mov rbp, rsp
            self.emit(&[0x53, 0x41, 0x54]); // push rbx; push r12 (now rsp % 16 == 0)
            self.mov_rr(3, 6); // mov rbx, rsi
            self.mov_rr(12, 2); // mov r12, rdx
            self.emit(&[0x48, 0x83, 0xEC, 48]); // sub rsp, 48 (32 shadow + 8 arg5 + 8 written)
            self.buf.push(0xB9); // mov ecx, handle
            self.buf.extend_from_slice(&handle.to_le_bytes());
            // call [rip + iat_GetStdHandle]
            self.emit(&[0xFF, 0x15]);
            let p_gsh = self.pos();
            self.emit(&[0, 0, 0, 0]);
            self.iat_get_std_handle.push(p_gsh);
            // WriteFile(rcx=rax, rdx=rbx, r8=r12, r9=&[rsp+40], [rsp+32]=0)
            self.mov_rr(1, 0); // mov rcx, rax
            self.mov_rr(2, 3); // mov rdx, rbx
            self.mov_rr(8, 12); // mov r8, r12
            self.emit(&[0x4C, 0x8D, 0x4C, 0x24, 40]); // lea r9, [rsp+40]
            self.emit(&[0x48, 0xC7, 0x44, 0x24, 32, 0, 0, 0, 0]); // mov qword ptr [rsp+32], 0
            self.emit(&[0xFF, 0x15]);
            let p_wf = self.pos();
            self.emit(&[0, 0, 0, 0]);
            self.iat_write_file.push(p_wf);
            self.emit(&[0x48, 0x83, 0xC4, 48]); // add rsp, 48
            self.emit(&[0x41, 0x5C, 0x5B, 0x5D, 0xC3]); // pop r12; pop rbx; pop rbp; ret
            entry
        }
        fn emit_print_i64_helper(&mut self) -> usize {
            let entry = self.pos();
            self.emit(&[0x55, 0x48, 0x89, 0xE5]);
            self.emit(&[0x48, 0x83, 0xEC, 48]);
            self.mov_rr(8, 5);
            self.mov_rr(9, 5);
            self.emit(&[0x49, 0xFF, 0xC9, 0x41, 0xC6, 0x01, 10]);
            self.emit(&[0x4D, 0x31, 0xD2]);
            self.emit(&[0x48, 0x85, 0xC0, 0x79, 0x06]);
            self.emit(&[0x41, 0xB2, 0x01, 0x48, 0xF7, 0xD8]);
            self.mov_imm64(11, 10);
            let loop_top = self.pos();
            self.emit(&[0x48, 0x31, 0xD2, 0x49, 0xF7, 0xF3]);
            self.emit(&[0x80, 0xC2, 0x30, 0x49, 0xFF, 0xC9, 0x41, 0x88, 0x11]);
            let j_loop = self.emit_jnz_placeholder();
            self.patch_rel32(j_loop, loop_top);
            self.emit(&[0x4D, 0x85, 0xD2, 0x74, 0x07]);
            self.emit(&[0x49, 0xFF, 0xC9, 0x41, 0xC6, 0x01, b'-']);
            self.mov_rr(6, 9);
            self.mov_rr(2, 8);
            self.emit(&[0x4C, 0x29, 0xCA]);
            self.emit_write_rsi_rdx();
            self.emit(&[0x48, 0x89, 0xEC, 0x5D, 0xC3]);
            entry
        }
        /// Gives the Float printer its scratch memory.
        fn emit_print_f64_helper(&mut self, printer: usize) -> usize {
            let entry = self.pos();
            self.emit(&[0x55, 0x48, 0x89, 0xE5]); // push rbp; mov rbp, rsp
            self.emit(&[0x48, 0x81, 0xEC]); // sub rsp, NUMBER_BYTES
            self.buf.extend_from_slice(&NUMBER_BYTES.to_le_bytes());
            self.mov_rr(7, 0); // mov rdi, rax
            self.mov_rr(6, 4); // mov rsi, rsp
            self.buf.push(0xE8);
            let at = self.pos();
            self.emit(&[0, 0, 0, 0]);
            self.call_patches.push((at, printer));
            self.emit(&[0x48, 0x89, 0xEC, 0x5D, 0xC3]); // mov rsp, rbp; pop rbp; ret
            entry
        }
        fn emit_stops(&mut self) {
            let stops = std::mem::take(&mut self.stops);
            for stop in Stop::ALL {
                let entry = self.pos();
                let mut used = false;
                for (at, _) in stops.iter().filter(|(_, why)| *why == stop) {
                    self.patch_rel32(*at, entry);
                    used = true;
                }
                if !used {
                    continue;
                }
                let text = self.add_string(stop.message().as_bytes().to_vec());
                self.emit(&[0x48, 0x83, 0xE4, 0xF0]); // and rsp, -16
                self.emit(&[0x48, 0x8D, 0x35]); // lea rsi, [rip + disp32]
                let at = self.pos();
                self.emit(&[0, 0, 0, 0]);
                self.str_patches.push((at, text));
                self.mov_imm64(2, stop.message().len() as i64);
                if self.windows {
                    self.buf.push(0xE8);
                    let at = self.pos();
                    self.emit(&[0, 0, 0, 0]);
                    self.win_error_patches.push(at);
                    self.emit(&[0x48, 0x83, 0xEC, 32]); // sub rsp, 32
                    self.emit(&[0xB9, 1, 0, 0, 0]); // mov ecx, 1
                    self.emit(&[0xFF, 0x15]); // call [rip + iat_ExitProcess]
                    let at = self.pos();
                    self.emit(&[0, 0, 0, 0]);
                    self.iat_exit_process.push(at);
                } else {
                    self.emit(&[0xB8, 1, 0, 0, 0, 0xBF, 2, 0, 0, 0, 0x0F, 0x05]); // write(2, …)
                    self.emit(&[0xB8, 60, 0, 0, 0, 0xBF, 1, 0, 0, 0, 0x0F, 0x05]);
                    // exit(1)
                }
            }
        }
        fn finalize(
            mut self,
            fn_addrs: &[usize],
            print_i64_addr: usize,
            print_f64_addr: Option<usize>,
            win_write_addrs: Option<(usize, usize)>,
        ) -> Compiled {
            for (at, fi) in std::mem::take(&mut self.call_patches) {
                self.patch_rel32(at, fn_addrs[fi]);
            }
            for at in std::mem::take(&mut self.print_i64_patches) {
                self.patch_rel32(at, print_i64_addr);
            }
            for at in std::mem::take(&mut self.print_f64_patches) {
                self.patch_rel32(at, print_f64_addr.unwrap_or_default());
            }
            if let Some((out, error)) = win_write_addrs {
                for at in std::mem::take(&mut self.win_write_patches) {
                    self.patch_rel32(at, out);
                }
                for at in std::mem::take(&mut self.win_error_patches) {
                    self.patch_rel32(at, error);
                }
            }
            let code_len = self.buf.len();
            let mut rodata = Vec::new();
            let mut str_offsets = Vec::with_capacity(self.strings.len());
            for s in &self.strings {
                str_offsets.push(code_len + rodata.len());
                rodata.extend_from_slice(s);
            }
            for (at, sid) in std::mem::take(&mut self.str_patches) {
                self.patch_rel32(at, str_offsets[sid]);
            }
            self.buf.extend_from_slice(&rodata);
            Compiled {
                code: self.buf,
                iat_get_std_handle: self.iat_get_std_handle,
                iat_write_file: self.iat_write_file,
                iat_exit_process: self.iat_exit_process,
            }
        }
    }

    struct FnGen<'a> {
        asm: &'a mut Asm,
        fn_sigs: &'a HashMap<String, Sig>,
        ret: BTy,
        /// Compiling `number.smoke`, which may use the primitives.
        helper: bool,
        locals: HashMap<String, (Loc, BTy)>,
        next_slot: usize,
        ret_patches: Vec<usize>,
        loops: Vec<LoopCtx>,
        true_str: usize,
        false_str: usize,
    }

    impl<'a> FnGen<'a> {
        fn alloc_local(&mut self, name: &str, ty: BTy) -> Result<Loc, &'static str> {
            let slot = self.next_slot;
            self.next_slot += 1;
            let loc = if slot < CALLEE_REGS.len() {
                Loc::Reg(CALLEE_REGS[slot])
            } else {
                let off = 48 + ((slot - CALLEE_REGS.len()) as i32) * 8;
                if off > 256 {
                    return Err(BIN_LIMIT);
                }
                Loc::Stack(off)
            };
            self.locals.insert(name.to_string(), (loc, ty));
            Ok(loc)
        }

        fn emit_write_str(&mut self, sid: usize, len: i64) {
            self.asm.emit(&[0x48, 0x8D, 0x35]); // lea rsi, [rip + disp32]
            let at = self.asm.pos();
            self.asm.emit(&[0, 0, 0, 0]);
            self.asm.str_patches.push((at, sid));
            self.asm.mov_imm64(2, len); // mov rdx, len
            self.asm.emit_write_rsi_rdx();
        }

        fn emit_block(&mut self, block: &Block, tail_val: bool) -> Result<BTy, &'static str> {
            let saved = self.locals.clone();
            let mut last_ty = BTy::Void;
            for (pos, stmt) in block.stmts.iter().enumerate() {
                let is_tail = tail_val && pos + 1 == block.stmts.len();
                match stmt {
                    Stmt::Let {
                        name,
                        ty: ann,
                        value,
                        ..
                    } => {
                        let mut ty = self.emit_expr(value)?;
                        if let Some(t) = ann {
                            let ann_ty = map_bty(t)?;
                            self.widen(ty, ann_ty);
                            ty = ann_ty;
                        }
                        if ty == BTy::Str || ty == BTy::Void {
                            return Err(refuse(stmt));
                        }
                        let loc = self
                            .alloc_local(name, ty)
                            .map_err(|_| crowded(crate::constants::stmt_span(stmt)))?;
                        self.asm.store_loc(0, loc);
                    }
                    Stmt::Assign { target, value, .. } => {
                        let ExprKind::Ident(n) = &target.kind else {
                            return Err(refuse(stmt));
                        };
                        let (loc, l_ty) =
                            *self.locals.get(n.as_str()).ok_or_else(|| refuse(stmt))?;
                        self.emit_as(value, l_ty)?;
                        self.asm.store_loc(0, loc);
                    }
                    Stmt::Return { value, .. } => {
                        if let Some(v) = value {
                            self.emit_as(v, self.ret)?;
                        }
                        let p = self.asm.emit_jmp_placeholder();
                        self.ret_patches.push(p);
                    }
                    Stmt::While { cond, body, .. } => {
                        let top = self.asm.pos();
                        self.emit_expr(cond)?;
                        let j_exit = self.asm.emit_jz_placeholder();
                        self.loops.push(LoopCtx {
                            break_patches: Vec::new(),
                            cont_patches: Vec::new(),
                        });
                        self.emit_block(body, false)?;
                        let lctx = self.loops.pop().unwrap();
                        let j_back = self.asm.emit_jmp_placeholder();
                        self.asm.patch_rel32(j_back, top);
                        let end = self.asm.pos();
                        self.asm.patch_rel32(j_exit, end);
                        for bp in lctx.break_patches {
                            self.asm.patch_rel32(bp, end);
                        }
                        for cp in lctx.cont_patches {
                            self.asm.patch_rel32(cp, top);
                        }
                    }
                    Stmt::For {
                        var, iter, body, ..
                    } => {
                        let ExprKind::Binary { left, op, right } = &iter.kind else {
                            return Err(refuse(stmt));
                        };
                        let inclusive = match op {
                            BinaryOp::Range => false,
                            BinaryOp::RangeInclusive => true,
                            _ => return Err(refuse(stmt)),
                        };
                        let saved_for = self.locals.clone();
                        self.emit_expr(left)?;
                        let vloc = self
                            .alloc_local(var, BTy::Int)
                            .map_err(|_| crowded(crate::constants::stmt_span(stmt)))?;
                        self.asm.store_loc(0, vloc);
                        self.emit_expr(right)?;
                        let eloc = self
                            .alloc_local("__ae_end", BTy::Int)
                            .map_err(|_| crowded(crate::constants::stmt_span(stmt)))?;
                        self.asm.store_loc(0, eloc);

                        let top = self.asm.pos();
                        self.asm.load_loc(0, vloc);
                        self.asm.load_loc(1, eloc);
                        self.asm.emit(&[0x48, 0x39, 0xC8]); // cmp rax, rcx
                        let j_exit =
                            self.asm
                                .emit_jcc_placeholder(if inclusive { 0x8F } else { 0x8D }); // jg / jge
                        self.loops.push(LoopCtx {
                            break_patches: Vec::new(),
                            cont_patches: Vec::new(),
                        });
                        self.emit_block(body, false)?;
                        let lctx = self.loops.pop().unwrap();
                        let step = self.asm.pos();
                        self.asm.load_loc(0, vloc);
                        self.asm.emit(&[0x48, 0x83, 0xC0, 1]);
                        self.asm.store_loc(0, vloc);
                        let j_back = self.asm.emit_jmp_placeholder();
                        self.asm.patch_rel32(j_back, top);
                        let end = self.asm.pos();
                        self.asm.patch_rel32(j_exit, end);
                        for bp in lctx.break_patches {
                            self.asm.patch_rel32(bp, end);
                        }
                        for cp in lctx.cont_patches {
                            self.asm.patch_rel32(cp, step);
                        }
                        self.locals = saved_for;
                    }
                    Stmt::Break(_) => {
                        let p = self.asm.emit_jmp_placeholder();
                        self.loops
                            .last_mut()
                            .ok_or_else(|| refuse(stmt))?
                            .break_patches
                            .push(p);
                    }
                    Stmt::Continue(_) => {
                        let p = self.asm.emit_jmp_placeholder();
                        self.loops
                            .last_mut()
                            .ok_or_else(|| refuse(stmt))?
                            .cont_patches
                            .push(p);
                    }
                    Stmt::Expr(e) => {
                        last_ty = self.emit_expr(e)?;
                        if is_tail {
                            break;
                        }
                    }
                    _ => return Err(refuse(stmt)),
                }
            }
            self.locals = saved;
            Ok(last_ty)
        }

        /// Makes the Int in rax a Float where the program asks for one.
        fn widen(&mut self, from: BTy, to: BTy) {
            if from == BTy::Int && to == BTy::Float {
                self.asm.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]); // cvtsi2sd xmm0, rax
                self.asm.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]); // movq rax, xmm0
            }
        }

        fn emit_as(&mut self, expr: &Expr, to: BTy) -> Result<(), &'static str> {
            let from = self.emit_expr(expr)?;
            self.widen(from, to);
            Ok(())
        }

        /// The operations `number.smoke` is written with.
        fn emit_primitive(&mut self, name: &str, args: &[CallArg]) -> Result<BTy, &'static str> {
            self.emit_expr(&args[0].value)?;
            if name == "__peek" {
                self.asm.emit(&[0x48, 0x8B, 0x00]); // mov rax, [rax]
                return Ok(BTy::Int);
            }
            self.asm.buf.push(0x50); // push rax
            self.emit_expr(&args[1].value)?;
            if name == "__write" {
                self.asm.mov_rr(2, 0); // mov rdx, rax
                self.asm.buf.push(0x5E); // pop rsi
                self.asm.emit_write_rsi_rdx();
                return Ok(BTy::Void);
            }
            if matches!(name, "__shl" | "__shr") {
                self.asm.mov_rr(1, 0); // mov rcx, rax
                self.asm.buf.push(0x58); // pop rax
                let which = if name == "__shl" { 0xE0 } else { 0xE8 };
                self.asm.emit(&[0x48, 0xD3, which]); // shl/shr rax, cl
                return Ok(BTy::Int);
            }
            self.asm.buf.push(0x59); // pop rcx
            match name {
                "__poke" => self.asm.emit(&[0x48, 0x89, 0x01]), // mov [rcx], rax
                "__poke8" => self.asm.emit(&[0x88, 0x01]),      // mov [rcx], al
                _ => return Err(BIN_LIMIT),
            }
            Ok(BTy::Void)
        }

        fn emit_expr(&mut self, expr: &Expr) -> Result<BTy, &'static str> {
            let result = self.lower_expr(expr);
            refused::watch(expr.span, result)
        }

        fn lower_expr(&mut self, expr: &Expr) -> Result<BTy, &'static str> {
            match &expr.kind {
                ExprKind::Int(n) => {
                    self.asm.mov_imm64(0, *n);
                    Ok(BTy::Int)
                }
                ExprKind::Float(f) => {
                    self.asm.mov_imm64(0, f.to_bits() as i64);
                    Ok(BTy::Float)
                }
                ExprKind::Bool(b) => {
                    self.asm.mov_imm64(0, if *b { 1 } else { 0 });
                    Ok(BTy::Bool)
                }
                ExprKind::Ident(n) => {
                    let (loc, ty) = *self.locals.get(n.as_str()).ok_or(BIN_LIMIT)?;
                    self.asm.load_loc(0, loc);
                    Ok(ty)
                }
                ExprKind::Unary { op, expr } => {
                    let ty = self.emit_expr(expr)?;
                    match op {
                        UnaryOp::Neg if ty == BTy::Int => {
                            self.asm.emit(&[0x48, 0xF7, 0xD8]);
                            Ok(BTy::Int)
                        }
                        UnaryOp::Neg if ty == BTy::Float => {
                            self.asm.mov_imm64(1, i64::MIN);
                            self.asm.emit(&[0x48, 0x31, 0xC8]); // xor rax, rcx
                            Ok(BTy::Float)
                        }
                        UnaryOp::Not if ty == BTy::Bool => {
                            self.asm.emit(&[
                                0x48, 0x85, 0xC0, 0x0F, 0x94, 0xC0, 0x48, 0x0F, 0xB6, 0xC0,
                            ]);
                            Ok(BTy::Bool)
                        }
                        _ => Err(BIN_LIMIT),
                    }
                }
                ExprKind::Binary { left, op, right } => {
                    if *op == BinaryOp::And {
                        self.emit_expr(left)?;
                        let j_false = self.asm.emit_jz_placeholder();
                        self.emit_expr(right)?;
                        let end = self.asm.pos();
                        self.asm.patch_rel32(j_false, end);
                        return Ok(BTy::Bool);
                    }
                    if *op == BinaryOp::Or {
                        self.emit_expr(left)?;
                        let j_true = self.asm.emit_jnz_placeholder();
                        self.emit_expr(right)?;
                        let end = self.asm.pos();
                        self.asm.patch_rel32(j_true, end);
                        return Ok(BTy::Bool);
                    }
                    // Fast path: magic-number modulo by positive constant
                    if *op == BinaryOp::Mod {
                        if let ExprKind::Int(d) = right.kind {
                            if d >= 2 {
                                let lty = self.emit_expr(left)?;
                                if lty == BTy::Int {
                                    self.asm.emit_const_sdiv_or_mod_rax(d, true);
                                    return Ok(BTy::Int);
                                }
                                return Err(BIN_LIMIT);
                            }
                        }
                    }
                    let lty = self.emit_expr(left)?;
                    self.asm.buf.push(0x50); // push rax
                    let rty = self.emit_expr(right)?;
                    self.asm.emit(&[0x48, 0x89, 0xC1, 0x58]); // mov rcx, rax; pop rax (left=rax, right=rcx)
                    if lty == BTy::Float || rty == BTy::Float {
                        if lty == BTy::Int {
                            self.asm.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]); // cvtsi2sd xmm0, rax
                        } else {
                            self.asm.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC0]); // movq xmm0, rax
                        }
                        if rty == BTy::Int {
                            self.asm.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC9]); // cvtsi2sd xmm1, rcx
                        } else {
                            self.asm.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC9]); // movq xmm1, rcx
                        }
                        return match op {
                            BinaryOp::Add => {
                                self.asm.emit(&[0xF2, 0x0F, 0x58, 0xC1]);
                                self.asm.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                                Ok(BTy::Float)
                            }
                            BinaryOp::Sub => {
                                self.asm.emit(&[0xF2, 0x0F, 0x5C, 0xC1]);
                                self.asm.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                                Ok(BTy::Float)
                            }
                            BinaryOp::Mul => {
                                self.asm.emit(&[0xF2, 0x0F, 0x59, 0xC1]);
                                self.asm.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                                Ok(BTy::Float)
                            }
                            BinaryOp::Div => {
                                // A divisor of -0 counts as 0, see `js_expr`.
                                self.asm.emit(&[0x66, 0x0F, 0x57, 0xD2]); // xorpd xmm2, xmm2
                                self.asm.emit(&[0xF2, 0x0F, 0x58, 0xCA]); // addsd xmm1, xmm2
                                self.asm.emit(&[0xF2, 0x0F, 0x5E, 0xC1]);
                                self.asm.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                                Ok(BTy::Float)
                            }
                            BinaryOp::Gt => {
                                self.asm.emit(&[0x66, 0x0F, 0x2E, 0xC1]);
                                self.asm.emit(&[0x0F, 0x97, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]);
                                Ok(BTy::Bool)
                            }
                            BinaryOp::GtEq => {
                                self.asm.emit(&[0x66, 0x0F, 0x2E, 0xC1]);
                                self.asm.emit(&[0x0F, 0x93, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]);
                                Ok(BTy::Bool)
                            }
                            BinaryOp::Lt => {
                                self.asm.emit(&[0x66, 0x0F, 0x2E, 0xC8]); // ucomisd xmm1, xmm0
                                self.asm.emit(&[0x0F, 0x97, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]);
                                Ok(BTy::Bool)
                            }
                            BinaryOp::LtEq => {
                                self.asm.emit(&[0x66, 0x0F, 0x2E, 0xC8]);
                                self.asm.emit(&[0x0F, 0x93, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]);
                                Ok(BTy::Bool)
                            }
                            BinaryOp::Eq => {
                                self.asm.emit(&[0x66, 0x0F, 0x2E, 0xC1]);
                                self.asm.emit(&[
                                    0x0F, 0x94, 0xC0, 0x0F, 0x9B, 0xC1, 0x20, 0xC8, 0x48, 0x0F,
                                    0xB6, 0xC0,
                                ]);
                                Ok(BTy::Bool)
                            }
                            BinaryOp::Neq => {
                                self.asm.emit(&[0x66, 0x0F, 0x2E, 0xC1]);
                                self.asm.emit(&[
                                    0x0F, 0x95, 0xC0, 0x0F, 0x9A, 0xC1, 0x08, 0xC8, 0x48, 0x0F,
                                    0xB6, 0xC0,
                                ]);
                                Ok(BTy::Bool)
                            }
                            _ => Err(BIN_LIMIT),
                        };
                    }
                    match op {
                        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                            match op {
                                BinaryOp::Add => self.asm.emit(&[0x48, 0x01, 0xC8]),
                                BinaryOp::Sub => self.asm.emit(&[0x48, 0x29, 0xC8]),
                                _ => self.asm.emit(&[0x48, 0x0F, 0xAF, 0xC1]),
                            }
                            if !self.helper && may_overflow(left, *op, right) {
                                let at = self.asm.emit_jcc_placeholder(0x80); // jo
                                self.asm.stops.push((at, Stop::TooLarge));
                            }
                            Ok(BTy::Int)
                        }
                        BinaryOp::Div => {
                            // Smoke semantics: Int / Int produces Float (matches typeck.rs & JS)
                            self.asm.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]); // cvtsi2sd xmm0, rax
                            self.asm.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC9]); // cvtsi2sd xmm1, rcx
                            self.asm.emit(&[0xF2, 0x0F, 0x5E, 0xC1]); // divsd xmm0, xmm1
                            self.asm.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]); // movq rax, xmm0
                            Ok(BTy::Float)
                        }
                        BinaryOp::Mod => {
                            if !matches!(right.kind, ExprKind::Int(d) if d != 0) {
                                self.asm.emit(&[0x48, 0x85, 0xC9]); // test rcx, rcx
                                let at = self.asm.emit_jcc_placeholder(0x84);
                                self.asm.stops.push((at, Stop::Remainder));
                            }
                            self.asm
                                .emit(&[0x48, 0x99, 0x48, 0xF7, 0xF9, 0x48, 0x89, 0xD0]);
                            Ok(BTy::Int)
                        }
                        BinaryOp::Eq
                        | BinaryOp::Neq
                        | BinaryOp::Lt
                        | BinaryOp::LtEq
                        | BinaryOp::Gt
                        | BinaryOp::GtEq => {
                            self.asm.emit(&[0x48, 0x39, 0xC8]);
                            let cc = match op {
                                BinaryOp::Eq => 0x94u8,
                                BinaryOp::Neq => 0x95,
                                BinaryOp::Lt => 0x9C,
                                BinaryOp::LtEq => 0x9E,
                                BinaryOp::Gt => 0x9F,
                                BinaryOp::GtEq => 0x9D,
                                _ => unreachable!(),
                            };
                            self.asm.emit(&[0x0F, cc, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]);
                            Ok(BTy::Bool)
                        }
                        _ => Err(BIN_LIMIT),
                    }
                }
                ExprKind::If {
                    cond,
                    then_block,
                    else_block,
                } => {
                    self.emit_expr(cond)?;
                    let j_else = self.asm.emit_jz_placeholder();
                    let has_else = else_block.is_some();
                    let ty = self.emit_block(then_block, has_else)?;
                    if let Some(eb) = else_block {
                        let j_end = self.asm.emit_jmp_placeholder();
                        let epos = self.asm.pos();
                        self.asm.patch_rel32(j_else, epos);
                        let other = self.emit_block(eb, true)?;
                        if mixed(ty, other) {
                            return Err(BIN_LIMIT);
                        }
                        let end = self.asm.pos();
                        self.asm.patch_rel32(j_end, end);
                        Ok(ty)
                    } else {
                        let end = self.asm.pos();
                        self.asm.patch_rel32(j_else, end);
                        Ok(BTy::Void)
                    }
                }
                ExprKind::Call { callee, args } => {
                    if let ExprKind::Field { object, field } = &callee.kind {
                        if matches!(&object.kind, ExprKind::Ident(m) if m == "math")
                            && field == "sqrt"
                            && args.len() == 1
                        {
                            let ty = self.emit_expr(&args[0].value)?;
                            if ty == BTy::Int {
                                self.asm.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]);
                            } else if ty == BTy::Float {
                                self.asm.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC0]);
                            } else {
                                return Err(BIN_LIMIT);
                            }
                            self.asm.emit(&[0xF2, 0x0F, 0x51, 0xC0]); // sqrtsd xmm0, xmm0
                            self.asm.emit(&[0x66, 0x48, 0x0F, 0x7E, 0xC0]);
                            return Ok(BTy::Float);
                        }
                        return Err(BIN_LIMIT);
                    }
                    let ExprKind::Ident(n) = &callee.kind else {
                        return Err(BIN_LIMIT);
                    };
                    if matches!(n.as_str(), "floor" | "ceil") && args.len() == 1 {
                        if self.emit_expr(&args[0].value)? == BTy::Float {
                            self.asm.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC0]); // movq xmm0, rax
                            self.asm.mov_imm64(1, i64::MAX);
                            self.asm.emit(&[0x48, 0x21, 0xC1]); // and rcx, rax
                            self.asm.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xD1]); // movq xmm2, rcx
                            self.asm.mov_imm64(1, INT_END);
                            self.asm.emit(&[0x66, 0x48, 0x0F, 0x6E, 0xC9]); // movq xmm1, rcx
                            self.asm.emit(&[0x66, 0x0F, 0x2E, 0xCA]); // ucomisd xmm1, xmm2
                            let at = self.asm.emit_jcc_placeholder(0x86); // jbe
                            self.asm.stops.push((at, Stop::TooLarge));
                            self.asm.emit(&[0xF2, 0x48, 0x0F, 0x2C, 0xC0]); // cvttsd2si rax, xmm0
                            self.asm.emit(&[0xF2, 0x48, 0x0F, 0x2A, 0xC8]); // cvtsi2sd xmm1, rax
                            let floor = n == "floor";
                            // One less when the cut went up, one more when it went down.
                            self.asm
                                .emit(&[0x66, 0x0F, 0x2E, if floor { 0xC8 } else { 0xC1 }]);
                            self.asm.emit(&[0x0F, 0x97, 0xC1, 0x48, 0x0F, 0xB6, 0xC9]); // seta
                            self.asm
                                .emit(&[0x48, if floor { 0x29 } else { 0x01 }, 0xC8]);
                        }
                        return Ok(BTy::Int);
                    }
                    if n == "abs" && args.len() == 1 {
                        let ty = self.emit_expr(&args[0].value)?;
                        if ty == BTy::Float {
                            self.asm.mov_imm64(1, i64::MAX);
                            self.asm.emit(&[0x48, 0x21, 0xC8]); // and rax, rcx
                        } else {
                            // cqo; xor rax, rdx; sub rax, rdx
                            self.asm
                                .emit(&[0x48, 0x99, 0x48, 0x31, 0xD0, 0x48, 0x29, 0xD0]);
                        }
                        return Ok(ty);
                    }
                    if matches!(n.as_str(), "min" | "max") && args.len() == 2 {
                        let a = self.emit_expr(&args[0].value)?;
                        self.asm.buf.push(0x50); // push rax
                        let b = self.emit_expr(&args[1].value)?;
                        self.asm.buf.push(0x59); // pop rcx
                        if (a, b) != (BTy::Int, BTy::Int) {
                            return Err(BIN_LIMIT);
                        }
                        let which = if n == "min" { 0x4C } else { 0x4F };
                        self.asm.emit(&[0x48, 0x39, 0xC1]); // cmp rcx, rax
                        self.asm.emit(&[0x48, 0x0F, which, 0xC1]); // cmovl/cmovg rax, rcx
                        return Ok(BTy::Int);
                    }
                    if n == "print" && args.len() == 1 {
                        if let ExprKind::Str(s) = &args[0].value.kind {
                            let mut bytes = s.as_bytes().to_vec();
                            bytes.push(b'\n');
                            let len = bytes.len() as i64;
                            let sid = self.asm.add_string(bytes);
                            self.emit_write_str(sid, len);
                            return Ok(BTy::Void);
                        }
                        let ty = self.emit_expr(&args[0].value)?;
                        match ty {
                            BTy::Int => {
                                self.asm.buf.push(0xE8);
                                let at = self.asm.pos();
                                self.asm.emit(&[0, 0, 0, 0]);
                                self.asm.print_i64_patches.push(at);
                                return Ok(BTy::Void);
                            }
                            BTy::Float => {
                                self.asm.buf.push(0xE8);
                                let at = self.asm.pos();
                                self.asm.emit(&[0, 0, 0, 0]);
                                self.asm.print_f64_patches.push(at);
                                return Ok(BTy::Void);
                            }
                            BTy::Bool => {
                                let j_false = self.asm.emit_jz_placeholder();
                                self.emit_write_str(self.true_str, 5);
                                let j_end = self.asm.emit_jmp_placeholder();
                                let fpos = self.asm.pos();
                                self.asm.patch_rel32(j_false, fpos);
                                self.emit_write_str(self.false_str, 6);
                                let epos = self.asm.pos();
                                self.asm.patch_rel32(j_end, epos);
                                return Ok(BTy::Void);
                            }
                            _ => return Err(BIN_LIMIT),
                        }
                    }
                    if self.helper && n.starts_with("__") && !n.starts_with("__ae_") {
                        return self.emit_primitive(n, args);
                    }
                    let sigs = self.fn_sigs;
                    let sig = sigs.get(n.as_str()).ok_or(BIN_LIMIT)?;
                    if args.len() != sig.params.len() || args.iter().any(|a| a.name.is_some()) {
                        return Err(BIN_LIMIT);
                    }
                    match args.len() {
                        0 => {}
                        1 => {
                            // Fast path: 1-arg call moves rax directly to rdi (ZERO push/pop!)
                            self.emit_as(&args[0].value, sig.params[0])?;
                            self.asm.mov_rr(ARG_REGS[0], 0);
                        }
                        _ => {
                            for (a, to) in args.iter().zip(&sig.params) {
                                self.emit_as(&a.value, *to)?;
                                self.asm.buf.push(0x50);
                            }
                            for i in (0..args.len()).rev() {
                                let r = ARG_REGS[i];
                                if r >= 8 {
                                    self.asm.emit(&[0x41, 0x58 + (r & 7)]);
                                } else {
                                    self.asm.buf.push(0x58 + r);
                                }
                            }
                        }
                    }
                    self.asm.buf.push(0xE8);
                    let at = self.asm.pos();
                    self.asm.emit(&[0, 0, 0, 0]);
                    self.asm.call_patches.push((at, sig.index));
                    Ok(sig.ret)
                }
                _ => Err(BIN_LIMIT),
            }
        }
    }

    pub fn compile_program(code: &Code, windows: bool) -> Result<Compiled, &'static str> {
        let mut asm = Asm::new(windows);
        let true_str = asm.add_string(b"true\n".to_vec());
        let false_str = asm.add_string(b"false\n".to_vec());

        // Entry `_start`: call main(), then exit(0)
        if windows {
            asm.emit(&[0x48, 0x83, 0xEC, 40]); // sub rsp, 40 (32 shadow + 16B align)
            asm.buf.push(0xE8);
            let call_main_at = asm.pos();
            asm.emit(&[0, 0, 0, 0]);
            asm.call_patches.push((call_main_at, code.main));
            asm.emit(&[0x31, 0xC9]); // xor ecx, ecx
            asm.emit(&[0xFF, 0x15]); // call [rip + iat_ExitProcess]
            let p_exit = asm.pos();
            asm.emit(&[0, 0, 0, 0]);
            asm.iat_exit_process.push(p_exit);
        } else {
            asm.buf.push(0xE8);
            let call_main_at = asm.pos();
            asm.emit(&[0, 0, 0, 0]);
            asm.call_patches.push((call_main_at, code.main));
            asm.emit(&[0xB8, 60, 0, 0, 0, 0x31, 0xFF, 0x0F, 0x05]);
        }

        let mut fn_addrs = Vec::with_capacity(code.fns.len());
        for (index, f) in code.fns.iter().enumerate() {
            fn_addrs.push(asm.pos());
            let helper = index >= code.helpers;
            if helper && asm.print_f64_patches.is_empty() {
                continue;
            }
            let consts = if helper { &[] } else { code.consts };
            asm.emit(&[
                0x55, 0x48, 0x89, 0xE5, 0x53, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57,
            ]);
            asm.emit(&[0x48, 0x81, 0xEC]);
            asm.buf.extend_from_slice(&264u32.to_le_bytes());

            let ret = match &f.return_type {
                Some(t) => map_bty(t)?,
                None => BTy::Void,
            };
            let mut fg = FnGen {
                asm: &mut asm,
                fn_sigs: code.sigs,
                ret,
                helper,
                locals: HashMap::new(),
                next_slot: 0,
                ret_patches: Vec::new(),
                loops: Vec::new(),
                true_str,
                false_str,
            };
            for (i, p) in f.params.iter().enumerate() {
                let pt = map_bty(&p.ty)?;
                let loc = fg.alloc_local(&p.name, pt)?;
                fg.asm.store_loc(ARG_REGS[i], loc);
            }
            for c in consts {
                let cty = fg.emit_expr(&c.value)?;
                let loc = fg.alloc_local(&c.name, cty)?;
                fg.asm.store_loc(0, loc);
            }
            let has_ret = f.return_type.as_ref().is_some_and(|t| t.name != "Void");
            let tail = fg.emit_block(&f.body, has_ret)?;
            fg.widen(tail, ret);

            let epilogue = fg.asm.pos();
            for rp in fg.ret_patches {
                fg.asm.patch_rel32(rp, epilogue);
            }
            asm.emit(&[0x48, 0x8D, 0x65, (-40i8) as u8]);
            asm.emit(&[
                0x41, 0x5F, 0x41, 0x5E, 0x41, 0x5D, 0x41, 0x5C, 0x5B, 0x5D, 0xC3,
            ]);
        }

        let print_i64_addr = asm.emit_print_i64_helper();
        let print_f64_addr = if asm.print_f64_patches.is_empty() {
            None
        } else {
            Some(asm.emit_print_f64_helper(code.sigs[PRINT_FLOAT].index))
        };
        asm.emit_stops();
        let win_write_addr = if windows {
            Some((
                asm.emit_win_write_helper(-11),
                asm.emit_win_write_helper(-12),
            ))
        } else {
            None
        };
        Ok(asm.finalize(&fn_addrs, print_i64_addr, print_f64_addr, win_write_addr))
    }
}

#[cfg(test)]
mod tests {
    use super::signed_div_magic;

    #[test]
    fn signed_div_magic_exact_across_divisors() {
        let divisors = [
            2i64,
            3,
            5,
            7,
            10,
            16,
            100,
            997,
            1_000_000_007,
            1_000_000_009,
            i64::MAX,
        ];
        let mut samples = vec![i64::MIN, i64::MIN + 1, i64::MAX, i64::MAX - 1];
        samples.extend(-512i64..=512);
        samples.extend([
            1_000_000_006,
            1_000_000_007,
            1_000_000_008,
            -1_000_000_007,
            -1_000_000_008,
        ]);
        for d in divisors {
            let (magic, shift, add_needed) = signed_div_magic(d);
            for &n in &samples {
                let mut q = ((n as i128 * magic as i128) >> 64) as i64;
                if add_needed {
                    q = q.wrapping_add(n);
                }
                if shift > 0 {
                    q >>= shift;
                }
                q = q.wrapping_add(((n as u64) >> 63) as i64);
                assert_eq!(q, n / d, "n={n}, d={d}");
                let rem = n.wrapping_sub(q.wrapping_mul(d));
                assert_eq!(rem, n % d, "rem n={n}, d={d}");
            }
        }
    }
}
