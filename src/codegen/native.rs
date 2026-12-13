//! Experimental host executable for a deliberately small, pure console subset.
//! Only compiler-owned identifiers, operators and format strings enter Rust syntax.
use super::console;
use crate::ast::{
    BinaryOp, Block, ConstDecl, Expr, ExprKind, FnDecl, Item, Program, Stmt, TemplatePart,
    TypeExpr, UnaryOp,
};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const LIMIT: &str = "Native supports pure console functions, let/mut, if/while/for-range, arithmetic, print and String/Bool/Int values. Use --target console for other programs.";

pub fn compile(program: &Program, out: &Path) -> Result<PathBuf, String> {
    let source = emit(program)?;
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = out.join("native");
    let file = format!("main{}", std::env::consts::EXE_SUFFIX);
    let destination = dir.join(&file);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(
        ".build-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&tmp).map_err(|e| e.to_string())?;
    let result = (|| {
        fs::write(tmp.join("main.rs"), source).map_err(|e| e.to_string())?;
        let output = Command::new("rustc")
            .current_dir(&tmp)
            .args([
                "--edition=2021",
                "-O",
                "-C",
                "strip=symbols",
                "main.rs",
                "-o",
                &file,
            ])
            .output()
            .map_err(|e| format!("Native builds require rustc and a host linker: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "{LIMIT}\n{}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        fs::rename(tmp.join(file), &destination).map_err(|e| e.to_string())?;
        Ok(destination)
    })();
    let _ = fs::remove_dir_all(tmp);
    result
}

fn scalar(t: &TypeExpr) -> Result<&'static str, &'static str> {
    match t.name.as_str() {
        "String" => Ok("String"),
        "Int" => Ok("i64"),
        "Bool" => Ok("bool"),
        _ => Err(LIMIT),
    }
}

fn emit(program: &Program) -> Result<String, &'static str> {
    let main = console::entry(program).ok_or(LIMIT)?;
    if !main.params.is_empty() || main.return_type.is_some() {
        return Err(LIMIT);
    }
    let mut functions: HashMap<&str, (usize, Option<&'static str>)> = HashMap::new();
    for (i, item) in program.items.iter().enumerate() {
        match item {
            Item::Fn(f)
                if f.extern_from.is_none()
                    && f.uses.is_empty()
                    && f.requires.is_empty()
                    && f.ensures.is_empty()
                    && f.type_params.is_empty() =>
            {
                let ret = match &f.return_type {
                    Some(t) => Some(scalar(t)?),
                    None => None,
                };
                functions.insert(f.name.as_str(), (i, ret));
            }
            Item::Test(_) | Item::Import(_) | Item::Const(_) => {}
            _ => return Err(LIMIT),
        }
    }
    let consts: Vec<&ConstDecl> = program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Const(c) => Some(c),
            _ => None,
        })
        .collect();
    let mut code = String::from(
        "#![forbid(unsafe_code)]\n#![allow(unused_variables, unused_mut, unused_parens)]\n",
    );
    for (i, item) in program.items.iter().enumerate() {
        if let Item::Fn(f) = item {
            let mut scope = Scope {
                functions: &functions,
                locals: HashMap::new(),
                next_id: 0,
            };
            code.push_str(&scope.function(f, i, &consts)?);
        }
    }
    code.push_str(&format!("fn main() {{ f{}(); }}", functions["main"].0));
    Ok(code)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ty {
    Int,
    Bool,
    Str,
    Unit,
}

fn scalar_ty(s: &str) -> Ty {
    match s {
        "i64" => Ty::Int,
        "bool" => Ty::Bool,
        "String" => Ty::Str,
        _ => Ty::Unit,
    }
}

struct Scope<'a> {
    functions: &'a HashMap<&'a str, (usize, Option<&'static str>)>,
    locals: HashMap<String, (usize, Ty)>,
    next_id: usize,
}

impl<'a> Scope<'a> {
    fn alloc_local(&mut self, name: &str, ty: Ty) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.locals.insert(name.to_string(), (id, ty));
        id
    }

    fn function(
        &mut self,
        f: &'a FnDecl,
        id: usize,
        consts: &[&'a ConstDecl],
    ) -> Result<String, &'static str> {
        let mut shared = String::new();
        for c in consts {
            let (val, ty) = self.expr(&c.value)?;
            let n = self.alloc_local(&c.name, ty);
            shared.push_str(&format!("let v{n} = {val};\n"));
        }
        let mut code = format!("fn f{id}(");
        for p in &f.params {
            let rs_ty = scalar(&p.ty)?;
            let n = self.alloc_local(&p.name, scalar_ty(rs_ty));
            code.push_str(&format!("v{n}: {rs_ty},"));
        }
        code.push(')');
        if let Some(ty) = &f.return_type {
            code.push_str(&format!(" -> {}", scalar(ty)?));
        }
        code.push_str("{\n");
        code.push_str(&shared);
        let body = self.block(&f.body, f.return_type.is_some())?;
        code.push_str(&body);
        code.push_str("}\n");
        Ok(code)
    }

    fn block(&mut self, block: &Block, tail_expr: bool) -> Result<String, &'static str> {
        let saved = self.locals.clone();
        let mut out = String::new();
        for (pos, stmt) in block.stmts.iter().enumerate() {
            let is_tail = tail_expr && pos + 1 == block.stmts.len();
            match stmt {
                Stmt::Let {
                    mutable,
                    name,
                    value,
                    ..
                } => {
                    let (val, ty) = self.expr(value)?;
                    let n = self.alloc_local(name, ty);
                    let kw = if *mutable { "let mut" } else { "let" };
                    out.push_str(&format!("{kw} v{n} = {val};\n"));
                }
                Stmt::Assign { target, value, .. } => {
                    let ExprKind::Ident(name) = &target.kind else {
                        return Err(LIMIT);
                    };
                    let (id, _) = *self.locals.get(name.as_str()).ok_or(LIMIT)?;
                    let (val, _) = self.expr(value)?;
                    out.push_str(&format!("v{id} = {val};\n"));
                }
                Stmt::While { cond, body, .. } => {
                    let (c, _) = self.expr(cond)?;
                    let b = self.block(body, false)?;
                    out.push_str(&format!("while ({c}) {{\n{b}}}\n"));
                }
                Stmt::For {
                    var, iter, body, ..
                } => {
                    let ExprKind::Binary { left, op, right } = &iter.kind else {
                        return Err(LIMIT);
                    };
                    let sep = match op {
                        BinaryOp::Range => "..",
                        BinaryOp::RangeInclusive => "..=",
                        _ => return Err(LIMIT),
                    };
                    let (l, _) = self.expr(left)?;
                    let (r, _) = self.expr(right)?;
                    let saved_for = self.locals.clone();
                    let v = self.alloc_local(var, Ty::Int);
                    let b = self.block(body, false)?;
                    self.locals = saved_for;
                    out.push_str(&format!("for v{v} in ({l}){sep}({r}) {{\n{b}}}\n"));
                }
                Stmt::Break(_) => out.push_str("break;\n"),
                Stmt::Continue(_) => out.push_str("continue;\n"),
                Stmt::Expr(expr) => {
                    let (val, _) = self.expr(expr)?;
                    out.push_str(&val);
                    if !is_tail {
                        out.push(';');
                    }
                    out.push('\n');
                }
                Stmt::Return { value: Some(v), .. } => {
                    let (val, _) = self.expr(v)?;
                    out.push_str(&format!("return {val};\n"));
                }
                Stmt::Return { value: None, .. } => out.push_str("return;\n"),
                _ => return Err(LIMIT),
            }
        }
        self.locals = saved;
        Ok(out)
    }

    fn expr(&mut self, expr: &Expr) -> Result<(String, Ty), &'static str> {
        match &expr.kind {
            ExprKind::Str(s) => Ok((format!("String::from({s:?})"), Ty::Str)),
            ExprKind::Bool(b) => Ok((b.to_string(), Ty::Bool)),
            ExprKind::Int(n) if n.unsigned_abs() <= 9_007_199_254_740_991 => {
                Ok((format!("{n}i64"), Ty::Int))
            }
            ExprKind::Ident(n) => {
                let (id, ty) = *self.locals.get(n.as_str()).ok_or(LIMIT)?;
                if ty == Ty::Str {
                    Ok((format!("v{id}.clone()"), ty))
                } else {
                    Ok((format!("v{id}"), ty))
                }
            }
            ExprKind::Unary { op, expr } => {
                let (v, ty) = self.expr(expr)?;
                match op {
                    UnaryOp::Neg if ty == Ty::Int => Ok((format!("(-({v}))"), Ty::Int)),
                    UnaryOp::Not if ty == Ty::Bool => Ok((format!("(!({v}))"), Ty::Bool)),
                    _ => Err(LIMIT),
                }
            }
            ExprKind::Binary { left, op, right } => {
                let (l, lt) = self.expr(left)?;
                let (r, rt) = self.expr(right)?;
                match op {
                    BinaryOp::Add if lt == Ty::Str || rt == Ty::Str => {
                        Ok((format!("format!(\"{{}}{{}}\", {l}, {r})"), Ty::Str))
                    }
                    BinaryOp::Add => Ok((format!("(({l}) + ({r}))"), Ty::Int)),
                    BinaryOp::Sub => Ok((format!("(({l}) - ({r}))"), Ty::Int)),
                    BinaryOp::Mul => Ok((format!("(({l}) * ({r}))"), Ty::Int)),
                    BinaryOp::Div => Ok((format!("(({l}) / ({r}))"), Ty::Int)),
                    BinaryOp::Mod => Ok((format!("(({l}) % ({r}))"), Ty::Int)),
                    BinaryOp::Eq => Ok((format!("(({l}) == ({r}))"), Ty::Bool)),
                    BinaryOp::Neq => Ok((format!("(({l}) != ({r}))"), Ty::Bool)),
                    BinaryOp::Lt => Ok((format!("(({l}) < ({r}))"), Ty::Bool)),
                    BinaryOp::LtEq => Ok((format!("(({l}) <= ({r}))"), Ty::Bool)),
                    BinaryOp::Gt => Ok((format!("(({l}) > ({r}))"), Ty::Bool)),
                    BinaryOp::GtEq => Ok((format!("(({l}) >= ({r}))"), Ty::Bool)),
                    BinaryOp::And => Ok((format!("(({l}) && ({r}))"), Ty::Bool)),
                    BinaryOp::Or => Ok((format!("(({l}) || ({r}))"), Ty::Bool)),
                    BinaryOp::Range | BinaryOp::RangeInclusive => Err(LIMIT),
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let (c, _) = self.expr(cond)?;
                let has_else = else_block.is_some();
                let t = self.block(then_block, has_else)?;
                if let Some(eb) = else_block {
                    let e = self.block(eb, true)?;
                    // Infer result type from last expr of then_block if any
                    let ty = then_block
                        .stmts
                        .last()
                        .and_then(|s| match s {
                            Stmt::Expr(ex) => self.expr(ex).ok().map(|(_, ty)| ty),
                            _ => None,
                        })
                        .unwrap_or(Ty::Unit);
                    Ok((format!("if ({c}) {{\n{t}}} else {{\n{e}}}"), ty))
                } else {
                    Ok((format!("if ({c}) {{\n{t}}}"), Ty::Unit))
                }
            }
            ExprKind::Template(parts) => {
                let mut args = String::new();
                for part in parts {
                    let value = match part {
                        TemplatePart::Literal(s) => format!("{s:?}"),
                        TemplatePart::Expr(e) => self.expr(e)?.0,
                    };
                    args.push_str(&format!(",{value}"));
                }
                Ok((
                    format!("format!({:?}{args})", "{}".repeat(parts.len())),
                    Ty::Str,
                ))
            }
            ExprKind::Call { callee, args } => {
                let ExprKind::Ident(n) = &callee.kind else {
                    return Err(LIMIT);
                };
                if self.locals.contains_key(n.as_str()) || args.iter().any(|a| a.name.is_some()) {
                    return Err(LIMIT);
                }
                let mut values = Vec::with_capacity(args.len());
                for a in args {
                    values.push(self.expr(&a.value)?.0);
                }
                if n == "print" && values.len() == 1 {
                    return Ok((format!("println!(\"{{}}\", {})", values[0]), Ty::Unit));
                }
                let &(id, ret) = self.functions.get(n.as_str()).ok_or(LIMIT)?;
                let ty = ret.map(scalar_ty).unwrap_or(Ty::Unit);
                Ok((format!("f{id}({})", values.join(",")), ty))
            }
            _ => Err(LIMIT),
        }
    }
}
