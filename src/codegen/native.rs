//! Experimental host executable for a deliberately small, pure console subset.
//! Only compiler-owned identifiers, operators and format strings enter Rust syntax.
use super::console;
use crate::ast::{ConstDecl, Expr, ExprKind, FnDecl, Item, Program, Stmt, TemplatePart, TypeExpr};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const LIMIT: &str = "Native supports pure console functions, immutable let, print and interpolated String, Bool and Int values. Use --target console for other programs.";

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
    let mut functions = HashMap::new();
    for (i, item) in program.items.iter().enumerate() {
        match item {
            Item::Fn(f)
                if f.extern_from.is_none()
                    && f.uses.is_empty()
                    && f.requires.is_empty()
                    && f.ensures.is_empty()
                    && f.type_params.is_empty() =>
            {
                functions.insert(f.name.as_str(), i);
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
    let mut code = String::from("#![forbid(unsafe_code)]\n#![allow(unused_variables)]\n");
    for (i, item) in program.items.iter().enumerate() {
        if let Item::Fn(f) = item {
            let mut scope = Scope {
                functions: &functions,
                locals: HashMap::new(),
            };
            code.push_str(&scope.function(f, i, &consts)?);
        }
    }
    code.push_str(&format!("fn main() {{ f{}(); }}", functions["main"]));
    Ok(code)
}

struct Scope<'a> {
    functions: &'a HashMap<&'a str, usize>,
    locals: HashMap<&'a str, usize>,
}

impl<'a> Scope<'a> {
    fn function(
        &mut self,
        f: &'a FnDecl,
        id: usize,
        consts: &[&'a ConstDecl],
    ) -> Result<String, &'static str> {
        // Top-level constants are fixed values, so each function gets its own copy.
        let mut shared = String::new();
        for c in consts {
            let n = self.locals.len();
            shared.push_str(&format!("let v{n} = {};\n", self.expr(&c.value)?));
            self.locals.insert(&c.name, n);
        }
        let mut code = format!("fn f{id}(");
        for p in &f.params {
            let n = self.locals.len();
            self.locals.insert(&p.name, n);
            code.push_str(&format!("v{n}: {},", scalar(&p.ty)?));
        }
        code.push(')');
        if let Some(ty) = &f.return_type {
            code.push_str(&format!(" -> {}", scalar(ty)?));
        }
        code.push_str("{\n");
        code.push_str(&shared);
        for (pos, stmt) in f.body.stmts.iter().enumerate() {
            let tail = pos + 1 == f.body.stmts.len() && f.return_type.is_some();
            match stmt {
                Stmt::Let {
                    mutable: false,
                    name,
                    value,
                    ..
                } => {
                    let n = self.locals.len();
                    code.push_str(&format!("let v{n} = {};\n", self.expr(value)?));
                    self.locals.insert(name, n);
                }
                Stmt::Expr(expr) => {
                    code.push_str(&self.expr(expr)?);
                    if !tail {
                        code.push(';');
                    }
                    code.push('\n');
                }
                Stmt::Return { value: Some(v), .. } => {
                    code.push_str(&format!("return {};\n", self.expr(v)?))
                }
                _ => return Err(LIMIT),
            }
        }
        code.push_str("}\n");
        Ok(code)
    }

    fn expr(&self, expr: &Expr) -> Result<String, &'static str> {
        match &expr.kind {
            ExprKind::Str(s) => Ok(format!("String::from({s:?})")),
            ExprKind::Bool(b) => Ok(b.to_string()),
            ExprKind::Int(n) if n.unsigned_abs() <= 9_007_199_254_740_991 => Ok(format!("{n}i64")),
            ExprKind::Ident(n) => Ok(format!(
                "v{}.clone()",
                self.locals.get(n.as_str()).ok_or(LIMIT)?
            )),
            ExprKind::Template(parts) => {
                let mut args = String::new();
                for part in parts {
                    let value = match part {
                        TemplatePart::Literal(s) => format!("{s:?}"),
                        TemplatePart::Expr(e) => self.expr(e)?,
                    };
                    args.push_str(&format!(",{value}"));
                }
                Ok(format!("format!({:?}{args})", "{}".repeat(parts.len())))
            }
            ExprKind::Call { callee, args } => {
                let ExprKind::Ident(n) = &callee.kind else {
                    return Err(LIMIT);
                };
                if self.locals.contains_key(n.as_str()) || args.iter().any(|a| a.name.is_some()) {
                    return Err(LIMIT);
                }
                let values = args
                    .iter()
                    .map(|a| self.expr(&a.value))
                    .collect::<Result<Vec<_>, _>>()?;
                if n == "print" && values.len() == 1 {
                    return Ok(format!("println!(\"{{}}\", {})", values[0]));
                }
                let id = self.functions.get(n.as_str()).ok_or(LIMIT)?;
                Ok(format!("f{id}({})", values.join(",")))
            }
            _ => Err(LIMIT),
        }
    }
}
