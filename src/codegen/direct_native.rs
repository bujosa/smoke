//! Zero-toolchain direct native machine-code compiler (`--target bin`).
//!
//! Compiles Orkalio `.oki` AST directly into standalone native executable binaries
//! with **ZERO external toolchain** (no `clang`, no `gcc`, no `rustc`, no `ld`, no `codesign`):
//! - macOS Apple Silicon (`aarch64-apple-darwin`): ARM64 Mach-O with pure-Rust SHA-256 ad-hoc
//!   `LC_CODE_SIGNATURE` (`CS_ADHOC | CS_LINKER_SIGNED`).
//! - Linux x86_64 (`x86_64-unknown-linux-gnu`): Static x86_64 ELF64 executable using raw Linux syscalls.
//! - Linux ARM64 (`aarch64-unknown-linux-gnu`): Static ARM64 ELF64 executable using raw Linux syscalls.
//!
//! Supports pure console/compute programs with `Int`, `Bool`, `String`, top-level `let` constants,
//! recursion, multi-function calls (up to 6 args), `let`/`let mut` (register-allocated in callee-saved
//! hardware registers), arithmetic (`+ - * / %`), comparisons, short-circuit `&&`/`||`, `if`/`else`,
//! `while`, `for i in a..b` / `a..=b`, `break`/`continue`, `return`, and `print(...)`.

use super::console;
use crate::ast::{
    BinaryOp, Block, ConstDecl, Expr, ExprKind, FnDecl, Item, Program, Stmt, TypeExpr, UnaryOp,
};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const BIN_LIMIT: &str = "Direct native machine-code backend (--target bin) supports pure console/compute programs with Int, Bool, String literals, loops, conditionals, recursion, and print() on macOS ARM64 and Linux x86_64/ARM64. Use --target c, --target native, or --target server for HTTP/SQLite/Float/List features.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeArch {
    MacOsArm64,
    LinuxX86_64,
    LinuxArm64,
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
        #[cfg(not(any(
            all(target_os = "macos", target_arch = "aarch64"),
            all(target_os = "linux", target_arch = "x86_64"),
            all(target_os = "linux", target_arch = "aarch64"),
        )))]
        {
            Err(BIN_LIMIT)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BTy {
    Int,
    Bool,
    Str,
    Void,
}

fn map_bty(t: &TypeExpr) -> Result<BTy, &'static str> {
    match t.name.as_str() {
        "Int" => Ok(BTy::Int),
        "Bool" => Ok(BTy::Bool),
        "String" => Ok(BTy::Str),
        "Void" => Ok(BTy::Void),
        _ => Err(BIN_LIMIT),
    }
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
    let bin_path = dir.join("main");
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
                if f.params.len() > 6 {
                    return Err(BIN_LIMIT);
                }
                fns.push(f);
            }
            Item::Const(c) => consts.push(c),
            Item::Test(_) | Item::Import(_) => {}
            _ => return Err(BIN_LIMIT),
        }
    }
    let main_fn = console::entry(program).ok_or(BIN_LIMIT)?;
    if !main_fn.params.is_empty() || main_fn.return_type.is_some() {
        return Err(BIN_LIMIT);
    }

    let mut fn_sigs: HashMap<String, (usize, BTy)> = HashMap::new();
    for (idx, f) in fns.iter().enumerate() {
        let ret = match &f.return_type {
            Some(t) => map_bty(t)?,
            None => BTy::Void,
        };
        for p in &f.params {
            let pt = map_bty(&p.ty)?;
            if pt == BTy::Str || pt == BTy::Void {
                return Err(BIN_LIMIT);
            }
        }
        fn_sigs.insert(f.name.clone(), (idx, ret));
    }
    let main_idx = fn_sigs.get("main").ok_or(BIN_LIMIT)?.0;

    match arch {
        NativeArch::MacOsArm64 => {
            let code = arm64::compile_program(&fns, &consts, &fn_sigs, main_idx, true)?;
            Ok(emit_macho_arm64(&code))
        }
        NativeArch::LinuxArm64 => {
            let code = arm64::compile_program(&fns, &consts, &fn_sigs, main_idx, false)?;
            Ok(emit_elf64(&code, 183))
        }
        NativeArch::LinuxX86_64 => {
            let code = x86_64::compile_program(&fns, &consts, &fn_sigs, main_idx)?;
            Ok(emit_elf64(&code, 62))
        }
    }
}

// ============================================================================
// Pure-Rust SHA-256 + Mach-O ARM64 (ad-hoc signed) + Static ELF64 Containers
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

fn emit_macho_arm64(code: &[u8]) -> Vec<u8> {
    const PAGE: usize = 0x4000;
    const CODE_OFF: usize = 0x1000;
    const TEXT_VMADDR: u64 = 0x1_0000_0000;
    const CS_PAGE: usize = 4096;

    let text_seg_size = (CODE_OFF + code.len()).div_ceil(PAGE) * PAGE;
    let linkedit_vmaddr = TEXT_VMADDR + text_seg_size as u64;
    let ident = b"orkalio-bin\0";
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
    let dyld = b"/usr/lib/dyld\0\0\0"; // 16 bytes (8-aligned)
    push_u32_le(&mut lcs, 0x0E);
    push_u32_le(&mut lcs, 12 + dyld.len() as u32);
    push_u32_le(&mut lcs, 12);
    lcs.extend_from_slice(dyld);

    // 5. LC_LOAD_DYLIB /usr/lib/libSystem.B.dylib
    let libsys = b"/usr/lib/libSystem.B.dylib\0\0\0\0\0\0"; // 32 bytes (8-aligned)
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
    push_u32_le(&mut mh, 0x0100_000C); // CPU_TYPE_ARM64
    push_u32_le(&mut mh, 0);
    push_u32_le(&mut mh, 2); // MH_EXECUTE
    push_u32_le(&mut mh, 8);
    push_u32_le(&mut mh, lcs.len() as u32);
    push_u32_le(&mut mh, 0x0020_0085); // MH_NOUNDEFS | MH_DYLDLINK | MH_TWOLEVEL | MH_PIE
    push_u32_le(&mut mh, 0);

    let mut out = vec![0u8; text_seg_size];
    out[0..32].copy_from_slice(&mh);
    out[32..32 + lcs.len()].copy_from_slice(&lcs);
    out[CODE_OFF..CODE_OFF + code.len()].copy_from_slice(code);

    // Ad-hoc CodeSignature SuperBlob
    let mut sig = Vec::with_capacity(super_len as usize);
    push_u32_be(&mut sig, 0xFADE_0CC0); // CSMAGIC_EMBEDDED_SIGNATURE
    push_u32_be(&mut sig, super_len);
    push_u32_be(&mut sig, 1); // count
    push_u32_be(&mut sig, 0); // CSSLOT_CODEDIRECTORY
    push_u32_be(&mut sig, 20); // offset
                               // CodeDirectory (version 0x20400, 88-byte header)
    push_u32_be(&mut sig, 0xFADE_0C02);
    push_u32_be(&mut sig, cd_len);
    push_u32_be(&mut sig, 0x0002_0400);
    push_u32_be(&mut sig, 0x0002_0002); // CS_ADHOC | CS_LINKER_SIGNED
    push_u32_be(&mut sig, hash_off);
    push_u32_be(&mut sig, ident_off);
    push_u32_be(&mut sig, 0);
    push_u32_be(&mut sig, n_code_slots as u32);
    push_u32_be(&mut sig, text_seg_size as u32);
    sig.push(32); // hashSize
    sig.push(2); // SHA-256
    sig.push(0); // platform
    sig.push(12); // log2(4096)
    push_u32_be(&mut sig, 0);
    push_u32_be(&mut sig, 0);
    push_u32_be(&mut sig, 0);
    push_u32_be(&mut sig, 0);
    push_u64_be(&mut sig, 0);
    push_u64_be(&mut sig, 0);
    push_u64_be(&mut sig, text_seg_size as u64);
    push_u64_be(&mut sig, 1); // CS_EXECSEG_MAIN_BINARY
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
    const HDR_LEN: usize = 64 + 56; // Elf64_Ehdr + 1 Elf64_Phdr
    let total_len = HDR_LEN + code.len();
    let mut out = Vec::with_capacity(total_len);
    // e_ident (16 bytes)
    out.extend_from_slice(&[0x7F, b'E', b'L', b'F', 2, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    out.extend_from_slice(&e_machine.to_le_bytes());
    push_u32_le(&mut out, 1); // EV_CURRENT
    push_u64_le(&mut out, BASE + HDR_LEN as u64); // e_entry
    push_u64_le(&mut out, 64); // e_phoff
    push_u64_le(&mut out, 0); // e_shoff
    push_u32_le(&mut out, 0); // e_flags
    out.extend_from_slice(&64u16.to_le_bytes()); // e_ehsize
    out.extend_from_slice(&56u16.to_le_bytes()); // e_phentsize
    out.extend_from_slice(&1u16.to_le_bytes()); // e_phnum
    out.extend_from_slice(&0u16.to_le_bytes()); // e_shentsize
    out.extend_from_slice(&0u16.to_le_bytes()); // e_shnum
    out.extend_from_slice(&0u16.to_le_bytes()); // e_shstrndx
                                                // PT_LOAD program header (56 bytes)
    push_u32_le(&mut out, 1); // PT_LOAD
    push_u32_le(&mut out, 5); // PF_R | PF_X
    push_u64_le(&mut out, 0); // p_offset
    push_u64_le(&mut out, BASE); // p_vaddr
    push_u64_le(&mut out, BASE); // p_paddr
    push_u64_le(&mut out, total_len as u64); // p_filesz
    push_u64_le(&mut out, total_len as u64); // p_memsz
    push_u64_le(&mut out, 0x1000); // p_align
    out.extend_from_slice(code);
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
        str_patches: Vec<(usize, usize, u32)>, // (insn_idx, str_id, dst_reg)
        call_patches: Vec<(usize, usize)>,     // (insn_idx, fn_idx)
        print_i64_patches: Vec<usize>,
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
            self.emit(0xF81F_0FE0); // str x0, [sp, #-16]!
        }
        fn pop_reg(&mut self, r: u32) {
            self.emit(0xF841_07E0 | r); // ldr xr, [sp], #16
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
        fn patch_cbz(&mut self, at: usize, reg: u32, target: usize) {
            let delta = (target as isize - at as isize) as i32;
            self.insns[at] = 0xB400_0000 | (((delta as u32) & 0x7FFFF) << 5) | reg;
        }
        fn patch_cbnz(&mut self, at: usize, reg: u32, target: usize) {
            let delta = (target as isize - at as isize) as i32;
            self.insns[at] = 0xB500_0000 | (((delta as u32) & 0x7FFFF) << 5) | reg;
        }
        fn emit_syscall_write(&mut self) {
            // Expects x0 = fd, x1 = buf, x2 = len
            if self.darwin {
                self.mov_imm64(16, 4); // Darwin SYS_write
                self.emit(0xD400_1001); // svc #0x80
            } else {
                self.mov_imm64(8, 64); // Linux AArch64 SYS_write
                self.emit(0xD400_0001); // svc #0
            }
        }
        fn emit_syscall_exit(&mut self) {
            // Expects x0 = code
            if self.darwin {
                self.mov_imm64(16, 1); // Darwin SYS_exit
                self.emit(0xD400_1001);
            } else {
                self.mov_imm64(8, 93); // Linux AArch64 SYS_exit
                self.emit(0xD400_0001);
            }
        }
        fn emit_print_i64_helper(&mut self) -> usize {
            // void ae_print_i64(int64_t x0): formats signed x0 + '\n' on stack & writes to stdout
            let entry = self.pos();
            self.emit(0xA9BF_7BFD); // stp x29, x30, [sp, #-16]!
            self.emit(0x9100_03FD); // mov x29, sp
            self.emit(0xD100_C3FF); // sub sp, sp, #48
                                    // x9 = end pointer = sp + 48, x10 = cursor = x9, x11 = negative flag (0/1)
            self.emit(0x9100_C3E9); // add x9, sp, #48
            self.mov_reg(10, 9);
            // Store '\n' at [--x10]
            self.mov_imm64(12, 10);
            self.emit(0x381F_FD4C); // strb w12, [x10, #-1]!
                                    // x11 = 0; if x0 < 0 { x11 = 1; x0 = -x0; }
            self.mov_imm64(11, 0);
            self.emit(0xF100_001F); // cmp x0, #0
            let skip_neg = self.pos();
            self.emit(0); // b.ge skip_neg
            self.mov_imm64(11, 1);
            self.emit(0xCB00_03E0); // neg x0, x0
            let after_neg = self.pos();
            // b.ge (cond=10): 0x5400_000A | (delta << 5)
            let d_neg = (after_neg as isize - skip_neg as isize) as i32;
            self.insns[skip_neg] = 0x5400_000A | (((d_neg as u32) & 0x7FFFF) << 5);
            // x13 = 10
            self.mov_imm64(13, 10);
            let loop_top = self.pos();
            self.emit(0x9ACD_080E); // udiv x14, x0, x13
            self.emit(0x9B0D_81CF); // msub x15, x14, x13, x0 (rem)
            self.emit(0x9100_C1EF); // add x15, x15, #48 ('0')
            self.emit(0x381F_FD4F); // strb w15, [x10, #-1]!
            self.mov_reg(0, 14);
            let j_loop = self.pos();
            self.emit(0);
            self.patch_cbnz(j_loop, 0, loop_top);
            // if x11 != 0 store '-'
            let skip_minus = self.pos();
            self.emit(0);
            self.mov_imm64(12, 45);
            self.emit(0x381F_FD4C); // strb w12, [x10, #-1]!
            let after_minus = self.pos();
            self.patch_cbz(skip_minus, 11, after_minus);
            // write(1, x10, x9 - x10)
            self.mov_imm64(0, 1);
            self.mov_reg(1, 10);
            self.emit(0xCB0A_0122); // sub x2, x9, x10
            self.emit_syscall_write();
            self.emit(0x9100_03BF); // mov sp, x29
            self.emit(0xA8C1_7BFD); // ldp x29, x30, [sp], #16
            self.emit(0xD65F_03C0); // ret
            entry
        }
        fn finalize(mut self, fn_addrs: &[usize], print_i64_addr: usize) -> Vec<u8> {
            for (at, fi) in std::mem::take(&mut self.call_patches) {
                self.patch_bl(at, fn_addrs[fi]);
            }
            for at in std::mem::take(&mut self.print_i64_patches) {
                self.patch_bl(at, print_i64_addr);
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

    struct FnGen<'a> {
        asm: &'a mut Asm,
        fn_sigs: &'a HashMap<String, (usize, BTy)>,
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
            let loc = if slot < 6 {
                Loc::Reg(19 + slot as u32)
            } else {
                let off = ((slot - 6) as i32 + 1) * 8;
                if off > 240 {
                    return Err(BIN_LIMIT);
                }
                Loc::Stack(off)
            };
            self.locals.insert(name.to_string(), (loc, ty));
            Ok(loc)
        }

        fn emit_block(&mut self, block: &Block, tail_val: bool) -> Result<BTy, &'static str> {
            let saved_locals = self.locals.clone();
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
                            ty = map_bty(t)?;
                        }
                        if ty == BTy::Str || ty == BTy::Void {
                            return Err(BIN_LIMIT);
                        }
                        let loc = self.alloc_local(name, ty)?;
                        self.asm.store_loc(0, loc);
                    }
                    Stmt::Assign { target, value, .. } => {
                        let ExprKind::Ident(n) = &target.kind else {
                            return Err(BIN_LIMIT);
                        };
                        let (loc, _) = *self.locals.get(n.as_str()).ok_or(BIN_LIMIT)?;
                        self.emit_expr(value)?;
                        self.asm.store_loc(0, loc);
                    }
                    Stmt::Return { value, .. } => {
                        if let Some(v) = value {
                            self.emit_expr(v)?;
                        }
                        let p = self.asm.pos();
                        self.asm.emit(0);
                        self.ret_patches.push(p);
                    }
                    Stmt::While { cond, body, .. } => {
                        let top = self.asm.pos();
                        self.emit_expr(cond)?;
                        let j_exit = self.asm.pos();
                        self.asm.emit(0);
                        self.loops.push(LoopCtx {
                            break_patches: Vec::new(),
                            cont_patches: Vec::new(),
                        });
                        self.emit_block(body, false)?;
                        let lctx = self.loops.pop().unwrap();
                        let j_back = self.asm.pos();
                        self.asm.emit(0);
                        self.asm.patch_b(j_back, top);
                        let end = self.asm.pos();
                        self.asm.patch_cbz(j_exit, 0, end);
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
                            return Err(BIN_LIMIT);
                        };
                        let inclusive = match op {
                            BinaryOp::Range => false,
                            BinaryOp::RangeInclusive => true,
                            _ => return Err(BIN_LIMIT),
                        };
                        let saved_for = self.locals.clone();
                        self.emit_expr(left)?;
                        let vloc = self.alloc_local(var, BTy::Int)?;
                        self.asm.store_loc(0, vloc);
                        self.emit_expr(right)?;
                        let eloc = self.alloc_local("__ae_end", BTy::Int)?;
                        self.asm.store_loc(0, eloc);

                        let top = self.asm.pos();
                        self.asm.load_loc(1, vloc);
                        self.asm.load_loc(0, eloc);
                        self.asm.emit(0xEB00_003F); // cmp x1, x0
                                                    // Exit if v >= end (exclusive) or v > end (inclusive)
                        let cond_code = if inclusive { 13u32 } else { 11u32 }; // LE=13, LT=11
                        self.asm.emit(0x9A9F_07E0 | ((cond_code ^ 1) << 12)); // cset x0, cond
                        let j_exit = self.asm.pos();
                        self.asm.emit(0);

                        self.loops.push(LoopCtx {
                            break_patches: Vec::new(),
                            cont_patches: Vec::new(),
                        });
                        self.emit_block(body, false)?;
                        let lctx = self.loops.pop().unwrap();

                        let step = self.asm.pos();
                        self.asm.load_loc(0, vloc);
                        self.asm.emit(0x9100_0400); // add x0, x0, #1
                        self.asm.store_loc(0, vloc);
                        let j_back = self.asm.pos();
                        self.asm.emit(0);
                        self.asm.patch_b(j_back, top);
                        let end = self.asm.pos();
                        self.asm.patch_cbz(j_exit, 0, end);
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
                            .ok_or(BIN_LIMIT)?
                            .break_patches
                            .push(p);
                    }
                    Stmt::Continue(_) => {
                        let p = self.asm.pos();
                        self.asm.emit(0);
                        self.loops.last_mut().ok_or(BIN_LIMIT)?.cont_patches.push(p);
                    }
                    Stmt::Expr(e) => {
                        last_ty = self.emit_expr(e)?;
                        if is_tail {
                            break;
                        }
                    }
                    _ => return Err(BIN_LIMIT),
                }
            }
            self.locals = saved_locals;
            Ok(last_ty)
        }

        fn emit_expr(&mut self, expr: &Expr) -> Result<BTy, &'static str> {
            match &expr.kind {
                ExprKind::Int(n) => {
                    self.asm.mov_imm64(0, *n);
                    Ok(BTy::Int)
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
                            self.asm.emit(0xCB00_03E0); // neg x0, x0
                            Ok(BTy::Int)
                        }
                        UnaryOp::Not if ty == BTy::Bool => {
                            self.asm.emit(0xF100_001F); // cmp x0, #0
                            self.asm.emit(0x9A9F_17E0); // cset x0, eq (cond=0 -> invert=1)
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
                    // Fast path when left is a register local and right cannot mutate locals
                    let fast_left = if !matches!(right.kind, ExprKind::If { .. }) {
                        if let ExprKind::Ident(ln) = &left.kind {
                            if let Some((Loc::Reg(lr), BTy::Int | BTy::Bool)) =
                                self.locals.get(ln.as_str()).copied()
                            {
                                Some(lr)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let lreg = if let Some(lr) = fast_left {
                        self.emit_expr(right)?;
                        lr
                    } else {
                        self.emit_expr(left)?;
                        self.asm.push_x0();
                        self.emit_expr(right)?;
                        self.asm.pop_reg(1);
                        1
                    };
                    match op {
                        BinaryOp::Add => {
                            self.asm.emit(0x8B00_0000 | (lreg << 5)); // add x0, lreg, x0
                            Ok(BTy::Int)
                        }
                        BinaryOp::Sub => {
                            self.asm.emit(0xCB00_0000 | (lreg << 5)); // sub x0, lreg, x0
                            Ok(BTy::Int)
                        }
                        BinaryOp::Mul => {
                            self.asm.emit(0x9B00_7C00 | (lreg << 5)); // mul x0, lreg, x0
                            Ok(BTy::Int)
                        }
                        BinaryOp::Div => {
                            self.asm.emit(0x9AC0_0C00 | (lreg << 5)); // sdiv x0, lreg, x0
                            Ok(BTy::Int)
                        }
                        BinaryOp::Mod => {
                            // x2 = lreg / x0; x0 = lreg - x2 * x0
                            self.asm.emit(0x9AC0_0C02 | (lreg << 5)); // sdiv x2, lreg, x0
                            self.asm.emit(0x9B00_8040 | (lreg << 10)); // msub x0, x2, x0, lreg
                            Ok(BTy::Int)
                        }
                        BinaryOp::Eq
                        | BinaryOp::Neq
                        | BinaryOp::Lt
                        | BinaryOp::LtEq
                        | BinaryOp::Gt
                        | BinaryOp::GtEq => {
                            self.asm.emit(0xEB00_001F | (lreg << 5)); // cmp lreg, x0
                            let cond = match op {
                                BinaryOp::Eq => 0u32,
                                BinaryOp::Neq => 1,
                                BinaryOp::GtEq => 10,
                                BinaryOp::Lt => 11,
                                BinaryOp::Gt => 12,
                                BinaryOp::LtEq => 13,
                                _ => unreachable!(),
                            };
                            self.asm.emit(0x9A9F_07E0 | ((cond ^ 1) << 12)); // cset x0, cond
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
                    let j_else = self.asm.pos();
                    self.asm.emit(0);
                    let has_else = else_block.is_some();
                    let ty = self.emit_block(then_block, has_else)?;
                    if let Some(eb) = else_block {
                        let j_end = self.asm.pos();
                        self.asm.emit(0);
                        let else_pos = self.asm.pos();
                        self.asm.patch_cbz(j_else, 0, else_pos);
                        self.emit_block(eb, true)?;
                        let end_pos = self.asm.pos();
                        self.asm.patch_b(j_end, end_pos);
                        Ok(ty)
                    } else {
                        let end_pos = self.asm.pos();
                        self.asm.patch_cbz(j_else, 0, end_pos);
                        Ok(BTy::Void)
                    }
                }
                ExprKind::Call { callee, args } => {
                    let ExprKind::Ident(n) = &callee.kind else {
                        return Err(BIN_LIMIT);
                    };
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
                    let &(fidx, ret_ty) = self.fn_sigs.get(n.as_str()).ok_or(BIN_LIMIT)?;
                    if args.len() > 6 {
                        return Err(BIN_LIMIT);
                    }
                    for a in args {
                        self.emit_expr(&a.value)?;
                        self.asm.push_x0();
                    }
                    for i in (0..args.len()).rev() {
                        self.asm.pop_reg(i as u32);
                    }
                    let at = self.asm.pos();
                    self.asm.emit(0);
                    self.asm.call_patches.push((at, fidx));
                    Ok(ret_ty)
                }
                _ => Err(BIN_LIMIT),
            }
        }
    }

    pub fn compile_program(
        fns: &[&FnDecl],
        consts: &[&ConstDecl],
        fn_sigs: &HashMap<String, (usize, BTy)>,
        main_idx: usize,
        darwin: bool,
    ) -> Result<Vec<u8>, &'static str> {
        let mut asm = Asm::new(darwin);
        let true_str = asm.add_string(b"true\n".to_vec());
        let false_str = asm.add_string(b"false\n".to_vec());

        // Entry stub `_start`: call main(), then exit(0)
        let call_main_at = asm.pos();
        asm.emit(0);
        asm.call_patches.push((call_main_at, main_idx));
        asm.mov_imm64(0, 0);
        asm.emit_syscall_exit();

        let mut fn_addrs = Vec::with_capacity(fns.len());
        for f in fns {
            fn_addrs.push(asm.pos());
            // Prologue: save fp/lr + x19..x24, reserve 256B local spill frame
            asm.emit(0xA9BF_7BFD); // stp x29, x30, [sp, #-16]!
            asm.emit(0xA9BF_53F3); // stp x19, x20, [sp, #-16]!
            asm.emit(0xA9BF_5BF5); // stp x21, x22, [sp, #-16]!
            asm.emit(0xA9BF_63F7); // stp x23, x24, [sp, #-16]!
            asm.emit(0x9100_03FD); // mov x29, sp
            asm.emit(0xD104_03FF); // sub sp, sp, #256

            let mut fg = FnGen {
                asm: &mut asm,
                fn_sigs,
                locals: HashMap::new(),
                next_slot: 0,
                ret_patches: Vec::new(),
                loops: Vec::new(),
                true_str,
                false_str,
            };
            // Store incoming parameters x0..x5 BEFORE emitting consts (which overwrite x0!)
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
            fg.emit_block(&f.body, has_ret)?;

            let epilogue = fg.asm.pos();
            for rp in fg.ret_patches {
                fg.asm.patch_b(rp, epilogue);
            }
            asm.emit(0x9100_03BF); // mov sp, x29
            asm.emit(0xA8C1_63F7); // ldp x23, x24, [sp], #16
            asm.emit(0xA8C1_5BF5); // ldp x21, x22, [sp], #16
            asm.emit(0xA8C1_53F3); // ldp x19, x20, [sp], #16
            asm.emit(0xA8C1_7BFD); // ldp x29, x30, [sp], #16
            asm.emit(0xD65F_03C0); // ret
        }

        let print_i64_addr = asm.emit_print_i64_helper();
        Ok(asm.finalize(&fn_addrs, print_i64_addr))
    }
}

// ============================================================================
// Direct x86_64 Code Generator (Linux x86_64 SysV ABI)
// ============================================================================

mod x86_64 {
    use super::*;

    // Callee-saved regs: rbx=3, r12=12, r13=13, r14=14, r15=15
    const CALLEE_REGS: [u8; 5] = [3, 12, 13, 14, 15];
    // Arg regs: rdi=7, rsi=6, rdx=2, rcx=1, r8=8, r9=9
    const ARG_REGS: [u8; 6] = [7, 6, 2, 1, 8, 9];

    #[derive(Clone, Copy)]
    enum Loc {
        Reg(u8),
        Stack(i32), // [rbp - off] (off >= 48)
    }

    struct LoopCtx {
        break_patches: Vec<usize>,
        cont_patches: Vec<usize>,
    }

    struct Asm {
        buf: Vec<u8>,
        strings: Vec<Vec<u8>>,
        str_patches: Vec<(usize, usize)>, // (disp32_pos, str_id)
        call_patches: Vec<(usize, usize)>,
        print_i64_patches: Vec<usize>,
    }

    impl Asm {
        fn new() -> Self {
            Self {
                buf: Vec::new(),
                strings: Vec::new(),
                str_patches: Vec::new(),
                call_patches: Vec::new(),
                print_i64_patches: Vec::new(),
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
        fn emit_jz_placeholder(&mut self) -> usize {
            self.emit(&[0x48, 0x85, 0xC0, 0x0F, 0x84]); // test rax, rax; jz rel32
            let at = self.pos();
            self.emit(&[0, 0, 0, 0]);
            at
        }
        fn emit_jnz_placeholder(&mut self) -> usize {
            self.emit(&[0x48, 0x85, 0xC0, 0x0F, 0x85]); // test rax, rax; jnz rel32
            let at = self.pos();
            self.emit(&[0, 0, 0, 0]);
            at
        }
        fn patch_rel32(&mut self, at: usize, target: usize) {
            let rel = (target as isize - (at as isize + 4)) as i32;
            self.buf[at..at + 4].copy_from_slice(&rel.to_le_bytes());
        }
        fn emit_print_i64_helper(&mut self) -> usize {
            // void ae_print_i64(rax): formats signed rax + '\n' on stack & writes via Linux SYS_write
            let entry = self.pos();
            self.emit(&[0x55, 0x48, 0x89, 0xE5]); // push rbp; mov rbp, rsp
            self.emit(&[0x48, 0x83, 0xEC, 48]); // sub rsp, 48
                                                // r8 = rbp (end), r9 = rbp (cursor), r10 = neg flag
            self.mov_rr(8, 5); // mov r8, rbp
            self.mov_rr(9, 5); // mov r9, rbp
                               // dec r9; mov byte [r9], 10
            self.emit(&[0x49, 0xFF, 0xC9, 0x41, 0xC6, 0x01, 10]);
            // xor r10, r10
            self.emit(&[0x4D, 0x31, 0xD2]);
            // test rax, rax; jns skip_neg
            self.emit(&[0x48, 0x85, 0xC0, 0x79, 0x06]);
            // mov r10d, 1; neg rax (3+3=6? wait: 41 BA 01 00 00 00 is 6 bytes, use r10b: 41 B2 01 = 3 bytes, neg rax = 48 F7 D8 = 3 bytes -> total 6 bytes!)
            self.emit(&[0x41, 0xB2, 0x01, 0x48, 0xF7, 0xD8]);
            // mov r11, 10
            self.mov_imm64(11, 10);
            let loop_top = self.pos();
            // xor rdx, rdx; div r11 (48 31 D2; 49 F7 F3)
            self.emit(&[0x48, 0x31, 0xD2, 0x49, 0xF7, 0xF3]);
            // add dl, '0' (80 C2 30); dec r9 (49 FF C9); mov [r9], dl (41 88 11)
            self.emit(&[0x80, 0xC2, 0x30, 0x49, 0xFF, 0xC9, 0x41, 0x88, 0x11]);
            let j_loop = self.emit_jnz_placeholder();
            self.patch_rel32(j_loop, loop_top);
            // test r10, r10; jz skip_minus (4D 85 D2; 74 07)
            self.emit(&[0x4D, 0x85, 0xD2, 0x74, 0x07]);
            // dec r9 (49 FF C9); mov byte [r9], '-' (41 C6 01 2D) -> 3 + 4 = 7 bytes!
            self.emit(&[0x49, 0xFF, 0xC9, 0x41, 0xC6, 0x01, b'-']);
            // write(1, r9, r8 - r9)
            self.emit(&[0xB8, 1, 0, 0, 0]); // mov eax, 1 (SYS_write)
            self.emit(&[0xBF, 1, 0, 0, 0]); // mov edi, 1 (stdout)
            self.mov_rr(6, 9); // mov rsi, r9
            self.mov_rr(2, 8); // mov rdx, r8
            self.emit(&[0x4C, 0x29, 0xCA]); // sub rdx, r9
            self.emit(&[0x0F, 0x05]); // syscall
            self.emit(&[0x48, 0x89, 0xEC, 0x5D, 0xC3]); // mov rsp, rbp; pop rbp; ret
            entry
        }
        fn finalize(mut self, fn_addrs: &[usize], print_i64_addr: usize) -> Vec<u8> {
            for (at, fi) in std::mem::take(&mut self.call_patches) {
                self.patch_rel32(at, fn_addrs[fi]);
            }
            for at in std::mem::take(&mut self.print_i64_patches) {
                self.patch_rel32(at, print_i64_addr);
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
            self.buf
        }
    }

    struct FnGen<'a> {
        asm: &'a mut Asm,
        fn_sigs: &'a HashMap<String, (usize, BTy)>,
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
            self.asm.emit(&[0xB8, 1, 0, 0, 0]); // mov eax, 1 (SYS_write)
            self.asm.emit(&[0xBF, 1, 0, 0, 0]); // mov edi, 1
            self.asm.emit(&[0x48, 0x8D, 0x35]); // lea rsi, [rip + disp32]
            let at = self.asm.pos();
            self.asm.emit(&[0, 0, 0, 0]);
            self.asm.str_patches.push((at, sid));
            self.asm.mov_imm64(2, len); // mov rdx, len
            self.asm.emit(&[0x0F, 0x05]); // syscall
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
                            ty = map_bty(t)?;
                        }
                        if ty == BTy::Str || ty == BTy::Void {
                            return Err(BIN_LIMIT);
                        }
                        let loc = self.alloc_local(name, ty)?;
                        self.asm.store_loc(0, loc);
                    }
                    Stmt::Assign { target, value, .. } => {
                        let ExprKind::Ident(n) = &target.kind else {
                            return Err(BIN_LIMIT);
                        };
                        let (loc, _) = *self.locals.get(n.as_str()).ok_or(BIN_LIMIT)?;
                        self.emit_expr(value)?;
                        self.asm.store_loc(0, loc);
                    }
                    Stmt::Return { value, .. } => {
                        if let Some(v) = value {
                            self.emit_expr(v)?;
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
                            return Err(BIN_LIMIT);
                        };
                        let inclusive = match op {
                            BinaryOp::Range => false,
                            BinaryOp::RangeInclusive => true,
                            _ => return Err(BIN_LIMIT),
                        };
                        let saved_for = self.locals.clone();
                        self.emit_expr(left)?;
                        let vloc = self.alloc_local(var, BTy::Int)?;
                        self.asm.store_loc(0, vloc);
                        self.emit_expr(right)?;
                        let eloc = self.alloc_local("__ae_end", BTy::Int)?;
                        self.asm.store_loc(0, eloc);

                        let top = self.asm.pos();
                        self.asm.load_loc(0, vloc);
                        self.asm.load_loc(1, eloc); // rcx
                        self.asm.emit(&[0x48, 0x39, 0xC8]); // cmp rax, rcx
                        let setcc = if inclusive { 0x9Eu8 } else { 0x9Cu8 }; // setle / setl
                        self.asm.emit(&[0x0F, setcc, 0xC0, 0x48, 0x0F, 0xB6, 0xC0]);
                        let j_exit = self.asm.emit_jz_placeholder();
                        self.loops.push(LoopCtx {
                            break_patches: Vec::new(),
                            cont_patches: Vec::new(),
                        });
                        self.emit_block(body, false)?;
                        let lctx = self.loops.pop().unwrap();
                        let step = self.asm.pos();
                        self.asm.load_loc(0, vloc);
                        self.asm.emit(&[0x48, 0x83, 0xC0, 1]); // add rax, 1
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
                            .ok_or(BIN_LIMIT)?
                            .break_patches
                            .push(p);
                    }
                    Stmt::Continue(_) => {
                        let p = self.asm.emit_jmp_placeholder();
                        self.loops.last_mut().ok_or(BIN_LIMIT)?.cont_patches.push(p);
                    }
                    Stmt::Expr(e) => {
                        last_ty = self.emit_expr(e)?;
                        if is_tail {
                            break;
                        }
                    }
                    _ => return Err(BIN_LIMIT),
                }
            }
            self.locals = saved;
            Ok(last_ty)
        }

        fn emit_expr(&mut self, expr: &Expr) -> Result<BTy, &'static str> {
            match &expr.kind {
                ExprKind::Int(n) => {
                    self.asm.mov_imm64(0, *n);
                    Ok(BTy::Int)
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
                            self.asm.emit(&[0x48, 0xF7, 0xD8]); // neg rax
                            Ok(BTy::Int)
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
                    self.emit_expr(left)?;
                    self.asm.buf.push(0x50); // push rax
                    self.emit_expr(right)?;
                    self.asm.emit(&[0x48, 0x89, 0xC1, 0x58]); // mov rcx, rax; pop rax
                    match op {
                        BinaryOp::Add => {
                            self.asm.emit(&[0x48, 0x01, 0xC8]);
                            Ok(BTy::Int)
                        }
                        BinaryOp::Sub => {
                            self.asm.emit(&[0x48, 0x29, 0xC8]);
                            Ok(BTy::Int)
                        }
                        BinaryOp::Mul => {
                            self.asm.emit(&[0x48, 0x0F, 0xAF, 0xC1]);
                            Ok(BTy::Int)
                        }
                        BinaryOp::Div => {
                            self.asm.emit(&[0x48, 0x99, 0x48, 0xF7, 0xF9]);
                            Ok(BTy::Int)
                        }
                        BinaryOp::Mod => {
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
                            self.asm.emit(&[0x48, 0x39, 0xC8]); // cmp rax, rcx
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
                        self.emit_block(eb, true)?;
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
                    let ExprKind::Ident(n) = &callee.kind else {
                        return Err(BIN_LIMIT);
                    };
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
                    let &(fidx, ret_ty) = self.fn_sigs.get(n.as_str()).ok_or(BIN_LIMIT)?;
                    if args.len() > 6 {
                        return Err(BIN_LIMIT);
                    }
                    for a in args {
                        self.emit_expr(&a.value)?;
                        self.asm.buf.push(0x50); // push rax
                    }
                    for i in (0..args.len()).rev() {
                        let r = ARG_REGS[i];
                        if r >= 8 {
                            self.asm.emit(&[0x41, 0x58 + (r & 7)]);
                        } else {
                            self.asm.buf.push(0x58 + r);
                        }
                    }
                    self.asm.buf.push(0xE8); // call rel32
                    let at = self.asm.pos();
                    self.asm.emit(&[0, 0, 0, 0]);
                    self.asm.call_patches.push((at, fidx));
                    Ok(ret_ty)
                }
                _ => Err(BIN_LIMIT),
            }
        }
    }

    pub fn compile_program(
        fns: &[&FnDecl],
        consts: &[&ConstDecl],
        fn_sigs: &HashMap<String, (usize, BTy)>,
        main_idx: usize,
    ) -> Result<Vec<u8>, &'static str> {
        let mut asm = Asm::new();
        let true_str = asm.add_string(b"true\n".to_vec());
        let false_str = asm.add_string(b"false\n".to_vec());

        // Entry `_start`: call main(), then Linux SYS_exit(0)
        asm.buf.push(0xE8);
        let call_main_at = asm.pos();
        asm.emit(&[0, 0, 0, 0]);
        asm.call_patches.push((call_main_at, main_idx));
        asm.emit(&[0xB8, 60, 0, 0, 0, 0x31, 0xFF, 0x0F, 0x05]);

        let mut fn_addrs = Vec::with_capacity(fns.len());
        for f in fns {
            fn_addrs.push(asm.pos());
            // Prologue: push rbp; mov rbp, rsp; save rbx, r12..r15 (5*8=40B), sub rsp, 264 -> aligned!
            asm.emit(&[
                0x55, 0x48, 0x89, 0xE5, 0x53, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57,
            ]);
            asm.emit(&[0x48, 0x81, 0xEC]);
            asm.buf.extend_from_slice(&264u32.to_le_bytes());

            let mut fg = FnGen {
                asm: &mut asm,
                fn_sigs,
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
            fg.emit_block(&f.body, has_ret)?;

            let epilogue = fg.asm.pos();
            for rp in fg.ret_patches {
                fg.asm.patch_rel32(rp, epilogue);
            }
            // Restore rsp = rbp - 40, pop r15..r12, rbx, rbp, ret
            asm.emit(&[0x48, 0x8D, 0x65, (-40i8) as u8]); // lea rsp, [rbp - 40]
            asm.emit(&[
                0x41, 0x5F, 0x41, 0x5E, 0x41, 0x5D, 0x41, 0x5C, 0x5B, 0x5D, 0xC3,
            ]);
        }

        let print_i64_addr = asm.emit_print_i64_helper();
        Ok(asm.finalize(&fn_addrs, print_i64_addr))
    }
}
