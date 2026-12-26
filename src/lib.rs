pub mod ast;
pub mod bench;
pub mod brand;
pub mod checker;
pub mod codegen;
pub mod constants;
pub mod context;
pub mod defaults;
pub mod deploy;
pub mod dev;
pub mod diagnostic;
pub mod fixer;
pub mod fmt;
pub mod generate;
pub mod json;
pub mod json_parse;
pub mod lexer;
pub mod loader;
pub mod lsp;
pub mod mcp;
pub mod migrate;
pub mod numeric;
pub mod openapi;
pub mod outline;
pub mod package;
pub mod parser;
pub mod project;
pub mod resolve;
pub mod scaffold;
pub mod schema;
pub mod sdk;
mod shadow;
pub mod smokestack;
pub mod span;
pub mod spec;
pub mod style;
pub mod svg_path;
pub mod symbols;
mod tasks;
pub mod theme;
pub mod traits;
pub mod type_alias;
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
    let mut files = FileMap::single(file.clone());
    let (mut program, mut diagnostics) = parser::parse(&file.source);
    diagnostics.extend(resolve::resolve(&mut program));
    diagnostics.extend(type_alias::expand(&mut program));
    diagnostics.extend(smokestack::expand(&mut program, &mut files));
    diagnostics.extend(constants::settle(&mut program.items, &program.modules));
    check_program(&mut program, &file, &mut diagnostics);
    CompileOutput {
        file,
        files,
        program,
        diagnostics,
    }
}

pub fn analyze_file(path: impl AsRef<Path>) -> Result<CompileOutput, String> {
    analyze_file_with_mode(path, false)
}

/// Check the entire module graph, including imported sources. Every check is always on:
/// `_strict` remains so that callers written for the former two modes keep compiling.
pub fn analyze_file_with_mode(
    path: impl AsRef<Path>,
    _strict: bool,
) -> Result<CompileOutput, String> {
    analyze_project(path.as_ref(), &HashMap::new())
}

pub fn analyze_file_with_overlay(
    path: impl AsRef<Path>,
    overlay: &HashMap<PathBuf, String>,
) -> Result<CompileOutput, String> {
    analyze_project(path.as_ref(), overlay)
}

fn check_program(program: &mut Program, file: &SourceFile, diagnostics: &mut Vec<Diagnostic>) {
    // A file that does not parse yields a partial program. Report what is wrong
    // with the text first, without follow-up errors about names the parser skipped.
    let unparsed = program.unparsed;
    let mut types = typeck::check_and_annotate(program);
    traits::expand(program);
    if declare_entry_effects(program, file) {
        types = typeck::check_and_annotate(program);
        traits::expand(program);
    }
    let checked = checker::check(program, file).diagnostics;
    if !unparsed {
        diagnostics.extend(checked);
        diagnostics.extend(types);
    }
    defaults::fill_call_sites(program);
    shadow::settle(program);
    // One mistake, one message: a finding that two passes make is reported once.
    let mut seen = std::collections::HashSet::new();
    diagnostics.retain(|d| seen.insert((d.code.clone(), d.span, d.message.clone())));
}

/// `fn main()` and top-level statements need no `uses [...]` clause. Whatever the
/// entry point does becomes part of its signature before the program is checked,
/// so every later stage sees the same declaration a person would have written.
fn declare_entry_effects(program: &mut Program, file: &SourceFile) -> bool {
    let missing = checker::undeclared_entry_effects(program, file);
    let Some(entry) = codegen::console::entry(program).map(|f| f.name_span) else {
        return false;
    };
    if missing.is_empty() {
        return false;
    }
    for item in &mut program.items {
        if let ast::Item::Fn(f) = item {
            if f.name == "main" && f.name_span == entry {
                f.uses
                    .extend(missing.iter().map(|(name, span)| ast::EffectRef {
                        name: name.clone(),
                        span: *span,
                    }));
            }
        }
    }
    true
}

fn analyze_project(
    path: &Path,
    overlay: &HashMap<PathBuf, String>,
) -> Result<CompileOutput, String> {
    let (mut program, mut files, mut diagnostics) =
        loader::load_project_with_overlay(path, overlay)?;
    diagnostics.extend(resolve::resolve(&mut program));
    diagnostics.extend(type_alias::expand(&mut program));
    // Names and types are final here, so an 'app' block sees the models as they are.
    diagnostics.extend(smokestack::expand(&mut program, &mut files));
    // After name resolution, so that 'config.LIMIT' already reads the constant 'LIMIT'.
    diagnostics.extend(constants::settle(&mut program.items, &program.modules));
    let primary = files.primary().clone();
    check_program(&mut program, &primary, &mut diagnostics);
    Ok(CompileOutput {
        file: primary,
        files,
        program,
        diagnostics,
    })
}
