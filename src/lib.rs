pub mod ast;
pub mod bench;
pub mod checker;
pub mod codegen;
pub mod context;
pub mod deploy;
pub mod dev;
pub mod diagnostic;
pub mod fixer;
pub mod fmt;
pub mod json;
pub mod json_parse;
pub mod lexer;
pub mod loader;
pub mod lsp;
pub mod mcp;
pub mod migrate;
pub mod openapi;
pub mod outline;
pub mod package;
pub mod parser;
pub mod resolve;
pub mod scaffold;
pub mod sdk;
pub mod span;
pub mod spec;
pub mod symbols;
pub mod typeck;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::ast::Program;
use crate::diagnostic::{Diagnostic, Severity};
use crate::span::{FileMap, SourceFile};

pub struct CompileOutput {
    pub file: SourceFile,
    pub files: FileMap,
    pub program: Program,
    pub diagnostics: Vec<Diagnostic>,
}

impl CompileOutput {
    pub fn has_errors(&self) -> bool {
        self.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
    }
}

pub fn analyze(name: impl Into<String>, source: impl Into<String>) -> CompileOutput {
    let file = SourceFile::new(name, source);
    let files = FileMap::single(file.clone());
    let (mut program, mut diagnostics) = parser::parse(&file.source);
    diagnostics.extend(resolve::resolve(&mut program));
    let check_res = checker::check(&program, &file);
    diagnostics.extend(check_res.diagnostics);
    let type_diags = typeck::check(&program);
    diagnostics.extend(type_diags);
    CompileOutput {
        file,
        files,
        program,
        diagnostics,
    }
}

pub fn analyze_file(path: impl AsRef<Path>) -> Result<CompileOutput, String> {
    analyze_file_with_overlay(path, &HashMap::new())
}

pub fn analyze_file_with_overlay(
    path: impl AsRef<Path>,
    overlay: &HashMap<PathBuf, String>,
) -> Result<CompileOutput, String> {
    let (mut program, files, mut diagnostics) =
        loader::load_project_with_overlay(path.as_ref(), overlay)?;
    diagnostics.extend(resolve::resolve(&mut program));
    let primary = files.primary().clone();
    let check_res = checker::check(&program, &primary);
    diagnostics.extend(check_res.diagnostics);
    let type_diags = typeck::check(&program);
    diagnostics.extend(type_diags);
    Ok(CompileOutput {
        file: primary,
        files,
        program,
        diagnostics,
    })
}
