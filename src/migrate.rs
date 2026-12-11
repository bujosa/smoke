//! Deterministic SQLite DDL migration generator (`aether migrate <file.ae> [--out migrations/]`).
//!
//! Topologically orders models so `@ref(Parent)` tables are created before child tables,
//! emits idempotent `CREATE TABLE IF NOT EXISTS` + `CREATE [UNIQUE] INDEX IF NOT EXISTS`,
//! and stamps a deterministic SHA-256 schema fingerprint for CI/CD drift detection.

use std::collections::{BTreeMap, BTreeSet};

use crate::ast::*;
use crate::json::Json;
use crate::package::sha256_hex;

pub struct MigrationPlan {
    pub sql: String,
    pub fingerprint: String,
    pub tables: Vec<String>,
    pub indexes: usize,
    pub foreign_keys: usize,
}

fn sql_type(ty: &TypeExpr) -> &'static str {
    if ty.name == "Option" {
        return ty.args.first().map(sql_type).unwrap_or("TEXT");
    }
    match ty.name.as_str() {
        "Int" | "Bool" => "INTEGER",
        "Float" => "REAL",
        _ => "TEXT",
    }
}

fn is_optional(ty: &TypeExpr) -> bool {
    ty.name == "Option"
}

pub fn build_migration(program: &Program) -> MigrationPlan {
    let mut by_name: BTreeMap<String, &ModelDecl> = BTreeMap::new();
    for item in &program.items {
        if let Item::Model(m) = item {
            if m.fields.iter().any(|f| f.name == "id") {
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

    let mut body = String::new();
    body.push_str("PRAGMA foreign_keys = ON;\n\n");

    let mut tables = Vec::new();
    let mut index_count = 0usize;
    let mut fk_count = 0usize;

    for m in &ordered {
        tables.push(m.name.clone());
        body.push_str(&format!("CREATE TABLE IF NOT EXISTS \"{}\" (\n", m.name));
        let mut col_lines = Vec::new();
        let mut fk_lines = Vec::new();

        for f in &m.fields {
            let mut def = format!("  \"{}\" {}", f.name, sql_type(&f.ty));
            if f.name == "id" {
                def.push_str(" PRIMARY KEY NOT NULL");
            } else if !is_optional(&f.ty) {
                def.push_str(" NOT NULL");
            }
            if f.unique {
                def.push_str(" UNIQUE");
            }
            col_lines.push(def);

            if let Some(fk) = &f.foreign_key {
                fk_count += 1;
                let action = match fk.on_delete {
                    OnDeletePolicy::Restrict => "RESTRICT",
                    OnDeletePolicy::Cascade => "CASCADE",
                    OnDeletePolicy::SetNull => "SET NULL",
                };
                fk_lines.push(format!(
                    "  FOREIGN KEY (\"{}\") REFERENCES \"{}\"(\"id\") ON DELETE {}",
                    f.name, fk.target_model, action
                ));
            }
        }
        col_lines.extend(fk_lines);
        body.push_str(&col_lines.join(",\n"));
        body.push_str("\n);\n");

        for f in &m.fields {
            if f.unique {
                index_count += 1;
                body.push_str(&format!(
                    "CREATE UNIQUE INDEX IF NOT EXISTS \"idx_{}_{}_uniq\" ON \"{}\" (\"{}\");\n",
                    m.name, f.name, m.name, f.name
                ));
            } else if f.indexed {
                index_count += 1;
                body.push_str(&format!(
                    "CREATE INDEX IF NOT EXISTS \"idx_{}_{}\" ON \"{}\" (\"{}\");\n",
                    m.name, f.name, m.name, f.name
                ));
            }
        }
        body.push('\n');
    }

    let fingerprint = format!("sha256:{}", sha256_hex(body.as_bytes()));
    let sql = format!(
        "-- Aether SQLite Migration (v0.10)\n-- Schema Fingerprint: {}\n-- Tables: {} · Indexes: {} · Foreign Keys: {}\n\n{}",
        fingerprint,
        tables.len(),
        index_count,
        fk_count,
        body
    );

    MigrationPlan {
        sql,
        fingerprint,
        tables,
        indexes: index_count,
        foreign_keys: fk_count,
    }
}

pub fn migration_plan_json(plan: &MigrationPlan) -> String {
    Json::obj(vec![
        ("fingerprint", Json::s(&plan.fingerprint)),
        (
            "tables",
            Json::Arr(plan.tables.iter().map(|t| Json::s(t)).collect()),
        ),
        ("indexes", Json::n(plan.indexes)),
        ("foreign_keys", Json::n(plan.foreign_keys)),
        ("sql", Json::s(&plan.sql)),
    ])
    .to_pretty()
}
