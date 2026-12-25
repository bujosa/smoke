//! Deterministic SQLite, PostgreSQL, MariaDB/MySQL, and MongoDB schema/migration generator (`orkalio migrate`).
//!
//! Topologically orders models so `@ref(Parent)` tables are created before child tables,
//! emits idempotent DDL / MongoDB `$jsonSchema` + indexes,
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
    Mysql,
    Mongo,
}

impl std::str::FromStr for SqlDialect {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "sqlite" | "sqlite3" | "libsql" | "turso" => Ok(SqlDialect::Sqlite),
            "postgres" | "postgresql" | "pg" => Ok(SqlDialect::Postgres),
            "mysql" | "mariadb" | "maria" => Ok(SqlDialect::Mysql),
            "mongo" | "mongodb" => Ok(SqlDialect::Mongo),
            other => Err(format!(
                "Unknown database dialect '{}'. Expected 'sqlite', 'postgres', 'mysql' (or 'mariadb'), or 'mongo'.",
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
            SqlDialect::Mysql => "mysql",
            SqlDialect::Mongo => "mongo",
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

fn sql_type_for_field(ty: &TypeExpr, dialect: SqlDialect, needs_key_len: bool) -> &'static str {
    if ty.name == "Option" {
        // The SQLite adapter stores nested options as tagged JSON.
        if ty.args.first().is_some_and(|t| t.name == "Option") {
            return if dialect == SqlDialect::Mysql && needs_key_len {
                "VARCHAR(255)"
            } else {
                "TEXT"
            };
        }
        return ty
            .args
            .first()
            .map(|t| sql_type_for_field(t, dialect, needs_key_len))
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
        SqlDialect::Mysql => match ty.name.as_str() {
            "Int" => "BIGINT",
            "Float" => "DOUBLE",
            "Bool" => "TINYINT(1)",
            "List" | "Map" => "JSON",
            _ if needs_key_len => "VARCHAR(255)",
            _ => "TEXT",
        },
        SqlDialect::Mongo => match ty.name.as_str() {
            "Int" => "long",
            "Float" => "double",
            "Bool" => "bool",
            "List" => "array",
            "Map" => "object",
            _ => "string",
        },
    }
}

fn ident_quote(name: &str, dialect: SqlDialect) -> String {
    match dialect {
        SqlDialect::Mysql => format!("`{}`", name.replace('`', "``")),
        _ => format!("\"{}\"", name.replace('"', "\"\"")),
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

fn references_for(fk: &ForeignKeyRef, dialect: SqlDialect) -> String {
    let action = match fk.on_delete {
        OnDeletePolicy::Restrict => "RESTRICT",
        OnDeletePolicy::Cascade => "CASCADE",
        OnDeletePolicy::SetNull => "SET NULL",
    };
    format!(
        "REFERENCES {}({}) ON DELETE {action}",
        ident_quote(&fk.target_model, dialect),
        ident_quote("id", dialect)
    )
}

fn references(fk: &ForeignKeyRef) -> String {
    references_for(fk, SqlDialect::Sqlite)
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
            SqlDialect::Sqlite | SqlDialect::Mysql => i32::from(*b).to_string(),
            SqlDialect::Postgres => b.to_string().to_uppercase(),
            SqlDialect::Mongo => b.to_string(),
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
    let needs_key_len = dialect == SqlDialect::Mysql
        && (f.name == "id"
            || f.indexed
            || f.unique
            || f.foreign_key.is_some()
            || literal_default(f, dialect).is_some());
    let mut def = format!(
        "{} {}",
        ident_quote(&f.name, dialect),
        sql_type_for_field(&f.ty, dialect, needs_key_len)
    );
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
    if dialect == SqlDialect::Mongo {
        let idx_name = if f.unique {
            format!("uidx_{table}_{}", f.name)
        } else {
            format!("idx_{table}_{}", f.name)
        };
        let opts = if f.unique && is_optional(&f.ty) {
            // Every absent value would count as the same one: index only the present ones.
            let present =
                f.ty.args
                    .first()
                    .map_or(Json::s("string"), mongo_bson_type)
                    .to_compact();
            format!(
                ", {{ name: \"{idx_name}\", unique: true, partialFilterExpression: {{ \"{}\": {{ $type: {present} }} }} }}",
                f.name
            )
        } else if f.unique {
            format!(", {{ name: \"{}\", unique: true }}", idx_name)
        } else {
            format!(", {{ name: \"{}\" }}", idx_name)
        };
        return format!(
            "db.getCollection(\"{table}\").createIndex({{ \"{}\": 1 }}{opts});\n",
            f.name
        );
    }
    let (kind, name) = match (f.unique, dialect) {
        (true, SqlDialect::Sqlite | SqlDialect::Mysql) => {
            ("UNIQUE ", format!("uidx_{table}_{}", f.name))
        }
        (true, SqlDialect::Postgres) => ("UNIQUE ", format!("idx_{table}_{}_uniq", f.name)),
        (false, SqlDialect::Sqlite) if f.name.eq_ignore_ascii_case("seq") => {
            ("", format!("aether_seq_field_{table}"))
        }
        _ => ("", format!("idx_{table}_{}", f.name)),
    };
    let idx_guard = if dialect == SqlDialect::Mysql {
        ""
    } else {
        guard
    };
    format!(
        "CREATE {kind}INDEX {idx_guard}{} ON {} ({});\n",
        ident_quote(&name, dialect),
        ident_quote(table, dialect),
        ident_quote(&f.name, dialect)
    )
}

fn mongo_bson_type(ty: &TypeExpr) -> Json {
    if ty.name == "Option" {
        let inner = ty.args.first().map(mongo_bson_type);
        return match inner {
            Some(Json::Str(s)) => Json::Arr(vec![Json::Str(s), Json::s("null")]),
            Some(Json::Arr(mut xs)) => {
                xs.push(Json::s("null"));
                Json::Arr(xs)
            }
            _ => Json::Arr(vec![Json::s("string"), Json::s("null")]),
        };
    }
    match ty.name.as_str() {
        // The driver sends an integer that needs more than 32 bits as a double.
        "Int" | "Float" => Json::Arr(vec![Json::s("double"), Json::s("int"), Json::s("long")]),
        "Bool" => Json::s("bool"),
        "List" => Json::s("array"),
        "Map" => Json::s("object"),
        _ => Json::s("string"),
    }
}

/// The rule for one field. A number with decimals is not a valid `Int`.
fn mongo_property(ty: &TypeExpr) -> Json {
    let mut rule = vec![("bsonType", mongo_bson_type(ty))];
    let inner = if ty.name == "Option" {
        ty.args.first()
    } else {
        Some(ty)
    };
    if inner.is_some_and(|ty| ty.name == "Int") {
        rule.push(("multipleOf", Json::Num(1)));
    }
    Json::obj(rule)
}

fn create_mongo_collection(model: &ModelDecl) -> String {
    let name = model.table_name();
    let mut props = Vec::new();
    let mut required = Vec::new();
    props.push((
        "_id".to_string(),
        Json::obj(vec![("bsonType", Json::s("string"))]),
    ));
    props.push((
        "_seq".to_string(),
        Json::obj(vec![(
            "bsonType",
            Json::Arr(vec![Json::s("int"), Json::s("long"), Json::s("double")]),
        )]),
    ));
    for f in &model.fields {
        props.push((f.name.clone(), mongo_property(&f.ty)));
        if !is_optional(&f.ty) {
            required.push(Json::s(&f.name));
        }
    }
    let schema = Json::obj(vec![(
        "$jsonSchema",
        Json::obj(vec![
            ("bsonType", Json::s("object")),
            ("required", Json::Arr(required)),
            ("properties", Json::Obj(props)),
        ]),
    )]);
    let mut out = format!(
        "if (!db.getCollectionNames().includes(\"{name}\")) {{\n  db.createCollection(\"{name}\", {{ validator: {} }});\n}}\n",
        schema.to_pretty()
    );
    out.push_str(&format!(
        "db.getCollection(\"{name}\").createIndex({{ \"_seq\": 1 }}, {{ name: \"idx_{name}_seq\" }});\n"
    ));
    for f in &model.fields {
        if f.unique || f.indexed {
            out.push_str(&index_sql(name, f, SqlDialect::Mongo, ""));
        }
    }
    out
}

fn create_table(model: &ModelDecl, dialect: SqlDialect, guard: &str) -> String {
    if dialect == SqlDialect::Mongo {
        return create_mongo_collection(model);
    }
    let name = model.table_name();
    let mut columns: Vec<_> = model.fields.iter().map(|f| column(f, dialect)).collect();
    if dialect == SqlDialect::Sqlite {
        columns.push(r#""_seq" INTEGER NOT NULL DEFAULT 0"#.to_string());
    } else if dialect == SqlDialect::Mysql {
        columns.push("`_seq` BIGINT NOT NULL AUTO_INCREMENT".to_string());
        columns.push(format!("KEY `idx_{name}_seq` (`_seq`)"));
    }
    for field in &model.fields {
        if let Some(fk) = &field.foreign_key {
            columns.push(format!(
                "FOREIGN KEY ({}) {}",
                ident_quote(&field.name, dialect),
                references_for(fk, dialect)
            ));
        }
    }
    let suffix = if dialect == SqlDialect::Mysql {
        " ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci"
    } else {
        ""
    };
    let mut sql = format!(
        "CREATE TABLE {guard}{} (\n  {}\n){suffix};\n",
        ident_quote(name, dialect),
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
    } else if dialect == SqlDialect::Mysql {
        body.push_str("SET NAMES utf8mb4;\nSET FOREIGN_KEY_CHECKS = 1;\n\n");
    }
    let mut tables = Vec::new();
    let mut indexes = 0;
    let mut foreign_keys = 0;
    for m in ordered_models(program) {
        tables.push(m.table_name().to_string());
        body.push_str(&create_table(m, dialect, "IF NOT EXISTS "));
        body.push('\n');
        indexes += m.fields.iter().filter(|f| f.indexed || f.unique).count();
        indexes += usize::from(matches!(
            dialect,
            SqlDialect::Sqlite | SqlDialect::Mysql | SqlDialect::Mongo
        ));
        foreign_keys += m.fields.iter().filter(|f| f.foreign_key.is_some()).count();
    }
    let fingerprint = format!("sha256:{}", sha256_hex(body.as_bytes()));
    let label = match dialect {
        SqlDialect::Sqlite => "SQLite",
        SqlDialect::Postgres => "PostgreSQL",
        SqlDialect::Mysql => "MariaDB / MySQL",
        SqlDialect::Mongo => "MongoDB",
    };
    let title = crate::brand::Brand::for_program(program).title();
    let comment_prefix = if dialect == SqlDialect::Mongo {
        "//"
    } else {
        "--"
    };
    let sql = format!(
        "{comment_prefix} {title} {label} Migration\n{comment_prefix} Schema Fingerprint: {fingerprint}\n{comment_prefix} Tables: {} · Indexes: {indexes} · Foreign Keys: {foreign_keys}\n\n{body}",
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
