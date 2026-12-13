//! Deterministic SQLite & PostgreSQL DDL migration generator (`aether migrate`).
//!
//! Topologically orders models so `@ref(Parent)` tables are created before child tables,
//! emits idempotent `CREATE TABLE IF NOT EXISTS` + `CREATE [UNIQUE] INDEX IF NOT EXISTS`,
//! and stamps a deterministic SHA-256 schema fingerprint for CI/CD drift detection.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::*;
use crate::json::Json;
use crate::package::sha256_hex;

mod delta;
pub use delta::{build_delta, plan_delta, MigrationDelta};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SqlDialect {
    Sqlite,
    Postgres,
}

impl std::str::FromStr for SqlDialect {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "sqlite" | "sqlite3" | "libsql" | "turso" => Ok(SqlDialect::Sqlite),
            "postgres" | "postgresql" | "pg" => Ok(SqlDialect::Postgres),
            other => Err(format!(
                "Unknown SQL dialect '{}'. Expected 'sqlite' or 'postgres'.",
                other
            )),
        }
    }
}

impl SqlDialect {
    pub fn as_str(self) -> &'static str {
        match self {
            SqlDialect::Sqlite => "sqlite",
            SqlDialect::Postgres => "postgres",
        }
    }
}

pub struct MigrationPlan {
    pub dialect: SqlDialect,
    pub sql: String,
    pub fingerprint: String,
    pub tables: Vec<String>,
    pub indexes: usize,
    pub foreign_keys: usize,
}

fn sql_type(ty: &TypeExpr, dialect: SqlDialect) -> &'static str {
    if ty.name == "Option" {
        // The SQLite adapter stores nested options as tagged JSON.
        if ty.args.first().is_some_and(|t| t.name == "Option") {
            return "TEXT";
        }
        return ty
            .args
            .first()
            .map(|t| sql_type(t, dialect))
            .unwrap_or("TEXT");
    }
    match dialect {
        SqlDialect::Sqlite => match ty.name.as_str() {
            "Int" | "Bool" => "INTEGER",
            "Float" => "REAL",
            _ => "TEXT",
        },
        SqlDialect::Postgres => match ty.name.as_str() {
            "Int" => "BIGINT",
            "Float" => "DOUBLE PRECISION",
            "Bool" => "BOOLEAN",
            "List" | "Map" => "JSONB",
            _ => "TEXT",
        },
    }
}

fn is_optional(ty: &TypeExpr) -> bool {
    ty.name == "Option"
}

pub fn build_migration(program: &Program) -> MigrationPlan {
    build_migration_with_dialect(program, SqlDialect::Sqlite)
}

fn ordered_models(program: &Program) -> Vec<&ModelDecl> {
    let mut by_name: BTreeMap<String, &ModelDecl> = BTreeMap::new();
    for item in &program.items {
        if let Item::Model(m) = item {
            if m.has_db_id() {
                by_name.insert(m.name.clone(), m);
            }
        }
    }

    // Topological sort so `@ref(Parent)` tables come before referencing children
    let mut ordered: Vec<&ModelDecl> = Vec::new();
    let mut visited = BTreeSet::new();
    let mut visiting = BTreeSet::new();
    fn visit<'a>(
        name: &str,
        by_name: &BTreeMap<String, &'a ModelDecl>,
        visited: &mut BTreeSet<String>,
        visiting: &mut BTreeSet<String>,
        ordered: &mut Vec<&'a ModelDecl>,
    ) {
        if visited.contains(name) || visiting.contains(name) {
            return;
        }
        if let Some(&m) = by_name.get(name) {
            visiting.insert(name.to_string());
            for f in &m.fields {
                if let Some(fk) = &f.foreign_key {
                    if fk.target_model != name {
                        visit(&fk.target_model, by_name, visited, visiting, ordered);
                    }
                }
            }
            visiting.remove(name);
            visited.insert(name.to_string());
            ordered.push(m);
        }
    }
    for name in by_name.keys() {
        visit(name, &by_name, &mut visited, &mut visiting, &mut ordered);
    }

    ordered
}

pub fn migration_plan_json(plan: &MigrationPlan) -> String {
    Json::obj(vec![
        ("dialect", Json::s(plan.dialect.as_str())),
        ("fingerprint", Json::s(&plan.fingerprint)),
        (
            "tables",
            Json::Arr(plan.tables.iter().map(Json::s).collect()),
        ),
        ("indexes", Json::n(plan.indexes)),
        ("foreign_keys", Json::n(plan.foreign_keys)),
        ("sql", Json::s(&plan.sql)),
    ])
    .to_pretty()
}

fn references(fk: &ForeignKeyRef) -> String {
    let action = match fk.on_delete {
        OnDeletePolicy::Restrict => "RESTRICT",
        OnDeletePolicy::Cascade => "CASCADE",
        OnDeletePolicy::SetNull => "SET NULL",
    };
    format!(
        r#"REFERENCES "{}"("id") ON DELETE {action}"#,
        fk.target_model
    )
}

// Never evaluate Aether expressions or splice raw source into a migration.
fn literal_default(field: &ModelField, dialect: SqlDialect) -> Option<String> {
    let value = &field.default.as_ref()?.kind;
    match (field.ty.name.as_str(), value) {
        ("String" | "Id", ExprKind::Str(s)) if !s.contains('\0') => {
            let quoted = s.replace('\'', "''");
            if dialect == SqlDialect::Postgres && quoted.contains('\\') {
                Some(format!("E'{}'", quoted.replace('\\', "\\\\")))
            } else {
                Some(format!("'{quoted}'"))
            }
        }
        ("Bool", ExprKind::Bool(b)) => Some(match dialect {
            SqlDialect::Sqlite => i32::from(*b).to_string(),
            SqlDialect::Postgres => b.to_string().to_uppercase(),
        }),
        ("Int" | "Float", ExprKind::Int(n)) => Some(n.to_string()),
        ("Float", ExprKind::Float(n)) if n.is_finite() => Some(n.to_string()),
        (
            "Int" | "Float",
            ExprKind::Unary {
                op: UnaryOp::Neg,
                expr,
            },
        ) => match expr.kind {
            ExprKind::Int(n) => n.checked_neg().map(|n| n.to_string()),
            ExprKind::Float(n) if n.is_finite() => Some((-n).to_string()),
            _ => None,
        },
        _ => None,
    }
}

fn column(f: &ModelField, dialect: SqlDialect) -> String {
    let mut def = format!(r#""{}" {}"#, f.name, sql_type(&f.ty, dialect));
    if f.name == "id" {
        def.push_str(" PRIMARY KEY NOT NULL");
    } else if !is_optional(&f.ty) {
        def.push_str(" NOT NULL");
        if let Some(default) = literal_default(f, dialect) {
            def.push_str(&format!(" DEFAULT {default}"));
        }
    }
    def
}

fn index_sql(table: &str, f: &ModelField, dialect: SqlDialect, guard: &str) -> String {
    let (kind, name) = match (f.unique, dialect) {
        (true, SqlDialect::Sqlite) => ("UNIQUE ", format!("uidx_{table}_{}", f.name)),
        (true, SqlDialect::Postgres) => ("UNIQUE ", format!("idx_{table}_{}_uniq", f.name)),
        (false, SqlDialect::Sqlite) if f.name.eq_ignore_ascii_case("seq") => {
            ("", format!("aether_seq_field_{table}"))
        }
        _ => ("", format!("idx_{table}_{}", f.name)),
    };
    format!(
        "CREATE {kind}INDEX {guard}\"{name}\" ON \"{table}\" (\"{}\");\n",
        f.name
    )
}

fn create_table(model: &ModelDecl, dialect: SqlDialect, guard: &str) -> String {
    let name = &model.name;
    let mut columns: Vec<_> = model.fields.iter().map(|f| column(f, dialect)).collect();
    if dialect == SqlDialect::Sqlite {
        columns.push(r#""_seq" INTEGER NOT NULL DEFAULT 0"#.to_string());
    }
    for field in &model.fields {
        if let Some(fk) = &field.foreign_key {
            columns.push(format!(
                r#"FOREIGN KEY ("{}") {}"#,
                field.name,
                references(fk)
            ));
        }
    }
    let mut sql = format!(
        "CREATE TABLE {guard}\"{name}\" (\n  {}\n);\n",
        columns.join(",\n  ")
    );
    if dialect == SqlDialect::Sqlite {
        sql.push_str(&format!(
            "CREATE INDEX {guard}\"idx_{name}_seq\" ON \"{name}\" (\"_seq\");\n"
        ));
    }
    for f in &model.fields {
        if f.unique || f.indexed {
            sql.push_str(&index_sql(name, f, dialect, guard));
        }
    }
    sql
}

pub fn build_migration_with_dialect(program: &Program, dialect: SqlDialect) -> MigrationPlan {
    let mut body = String::new();
    if dialect == SqlDialect::Sqlite {
        body.push_str("PRAGMA foreign_keys = ON;\n\n");
    }
    let mut tables = Vec::new();
    let mut indexes = 0;
    let mut foreign_keys = 0;
    for m in ordered_models(program) {
        tables.push(m.name.clone());
        body.push_str(&create_table(m, dialect, "IF NOT EXISTS "));
        body.push('\n');
        indexes += m.fields.iter().filter(|f| f.indexed || f.unique).count();
        indexes += usize::from(dialect == SqlDialect::Sqlite);
        foreign_keys += m.fields.iter().filter(|f| f.foreign_key.is_some()).count();
    }
    let fingerprint = format!("sha256:{}", sha256_hex(body.as_bytes()));
    let label = match dialect {
        SqlDialect::Sqlite => "SQLite",
        SqlDialect::Postgres => "PostgreSQL",
    };
    let title = crate::brand::Brand::for_program(program).title();
    let sql = format!(
        "-- {title} {label} Migration\n-- Schema Fingerprint: {fingerprint}\n-- Tables: {} · Indexes: {indexes} · Foreign Keys: {foreign_keys}\n\n{body}",
        tables.len()
    );
    MigrationPlan {
        dialect,
        sql,
        fingerprint,
        tables,
        indexes,
        foreign_keys,
    }
}
