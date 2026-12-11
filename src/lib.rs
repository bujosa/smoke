pub mod ast;
pub mod checker;
pub mod codegen;
pub mod diagnostic;
pub mod fixer;
pub mod json;
pub mod lexer;
pub mod loader;
pub mod outline;
pub mod parser;
pub mod span;
pub mod spec;
pub mod typeck;

use std::path::Path;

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
    let (program, mut diagnostics) = parser::parse(&file.source);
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
    let (program, files, mut diagnostics) = loader::load_project(path.as_ref())?;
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
