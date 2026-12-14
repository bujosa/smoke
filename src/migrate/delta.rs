//! Offline, additive migration plans. A blocked plan never exposes partial SQL.
use super::*;

pub struct MigrationDelta {
    pub dialect: SqlDialect,
    pub from_fingerprint: String,
    pub fingerprint: String,
    pub changes: Vec<String>,
    pub blockers: Vec<String>,
    pub sql: String,
}

impl MigrationDelta {
    pub fn status(&self) -> &'static str {
        if !self.blockers.is_empty() {
            "blocked"
        } else if self.changes.is_empty() {
            "unchanged"
        } else {
            "ready"
        }
    }

    pub fn to_json(&self) -> String {
        Json::obj(vec![
            ("dialect", Json::s(self.dialect.as_str())),
            ("status", Json::s(self.status())),
            ("from_fingerprint", Json::s(&self.from_fingerprint)),
            ("fingerprint", Json::s(&self.fingerprint)),
            (
                "changes",
                Json::Arr(self.changes.iter().map(Json::s).collect()),
            ),
            (
                "blockers",
                Json::Arr(self.blockers.iter().map(Json::s).collect()),
            ),
            ("sql", Json::s(&self.sql)),
        ])
        .to_pretty()
    }
}

pub fn plan_delta(from: &str, file: &str, dialect: SqlDialect) -> Result<MigrationDelta, String> {
    let load = |path: &str| {
        let res = crate::analyze_file(path)?;
        if res.has_errors() {
            let bin = crate::brand::Brand::for_program(&res.program).binary();
            return Err(format!(
                "Cannot plan migration. Run '{bin} check {path}' to resolve compile errors."
            ));
        }
        Ok(res.program)
    };
    Ok(build_delta(&load(from)?, &load(file)?, dialect))
}

fn can_add(field: &ModelField, dialect: SqlDialect) -> Result<(), &'static str> {
    if field.constraint.is_some() {
        return Err("validate the backfill against the where constraint manually");
    }
    if is_optional(&field.ty) {
        return match field.default.as_ref().map(|d| &d.kind) {
            None => Ok(()),
            Some(ExprKind::Ident(s)) if s == "None" || s == "none" => Ok(()),
            _ => Err("optional field needs a manual backfill for its non-null default"),
        };
    }
    if field.foreign_key.is_some() {
        return Err("add a nullable reference first and backfill valid parent IDs");
    }
    if field.unique {
        return Err("a shared backfill value cannot guarantee uniqueness");
    }
    if literal_default(field, dialect).is_none() {
        return Err("use Option<T> or a scalar literal default to populate existing rows");
    }
    Ok(())
}

// An enum can keep its name and SQL type while its encoding switches from plain
// strings to JSON. Existing rows then need an explicit conversion.
fn enum_changes<'a>(before: &'a Program, after: &'a Program) -> BTreeSet<&'a str> {
    fn enums(program: &Program) -> BTreeMap<&str, &EnumDecl> {
        program
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Enum(e) => Some((e.name.as_str(), e)),
                _ => None,
            })
            .collect()
    }
    let old = enums(before);
    let new = enums(after);
    let mut changes = BTreeSet::new();
    for (&name, prev) in &old {
        let Some(next) = new.get(name) else {
            changes.insert(name);
            continue;
        };
        let tagged = |e: &EnumDecl| e.variants.iter().any(|v| v.payload.is_some());
        if tagged(prev) != tagged(next)
            || prev.variants.iter().any(|v| {
                !next.variants.iter().any(|n| {
                    n.name == v.name
                        && n.payload.as_ref().map(TypeExpr::display)
                            == v.payload.as_ref().map(TypeExpr::display)
                })
            })
        {
            changes.insert(name);
        }
    }
    changes.extend(new.keys().filter(|name| !old.contains_key(*name)).copied());
    changes
}

fn uses_changed_enum(ty: &TypeExpr, changes: &BTreeSet<&str>) -> bool {
    changes.contains(ty.name.as_str()) || ty.args.iter().any(|arg| uses_changed_enum(arg, changes))
}

fn compare_table(
    old: &ModelDecl,
    new: &ModelDecl,
    changed_enums: &BTreeSet<&str>,
    plan: &mut MigrationDelta,
    body: &mut String,
) {
    let table = new.table_name();
    let dialect = plan.dialect;
    let mut fields: BTreeMap<_, _> = old.fields.iter().map(|f| (&f.name, f)).collect();
    for f in &new.fields {
        let path = format!("{table}.{}", f.name);
        if let Some(prev) = fields.remove(&f.name) {
            if prev.ty.display() != f.ty.display() {
                plan.blockers.push(format!(
                    "{path}: type changed from {} to {}",
                    prev.ty.display(),
                    f.ty.display()
                ));
            }
            if uses_changed_enum(&prev.ty, changed_enums) {
                plan.blockers.push(format!(
                    "{path}: enum representation or existing variants changed"
                ));
            }
            if prev.foreign_key.as_ref().map(references) != f.foreign_key.as_ref().map(references) {
                plan.blockers
                    .push(format!("{path}: foreign key or delete policy changed"));
            }
            if prev.unique != f.unique {
                plan.blockers.push(format!(
                    "{path}: uniqueness changed; check existing values and migrate manually"
                ));
            }
            if literal_default(prev, dialect) != literal_default(f, dialect) {
                plan.blockers.push(format!("{path}: SQL default changed"));
            }
            if prev.indexed && !f.indexed && !prev.unique {
                plan.blockers.push(format!("{path}: index removed"));
            }
            if !f.indexed || prev.indexed || f.unique {
                continue;
            }
        } else {
            if let Err(reason) = can_add(f, dialect) {
                plan.blockers.push(format!("{path}: {reason}"));
                continue;
            }
            let mut def = column(f, dialect);
            if let Some(fk) = &f.foreign_key {
                def.push(' ');
                def.push_str(&references_for(fk, dialect));
            }
            plan.changes.push(format!("add_column {path}"));
            if dialect == SqlDialect::Mongo {
                if let Some(default) = literal_default(f, dialect) {
                    body.push_str(&format!(
                        "db.getCollection(\"{table}\").updateMany({{ \"{}\": {{ $exists: false }} }}, {{ $set: {{ \"{}\": {default} }} }});\n",
                        f.name, f.name
                    ));
                }
            } else {
                body.push_str(&format!(
                    "ALTER TABLE {} ADD COLUMN {def};\n",
                    ident_quote(table, dialect)
                ));
            }
        }
        if f.indexed || f.unique {
            plan.changes.push(format!("create_index {path}"));
            body.push_str(&index_sql(table, f, dialect, ""));
        }
    }
    for name in fields.keys() {
        plan.blockers
            .push(format!("{table}.{name}: column removed or renamed"));
    }
}

pub fn build_delta(before: &Program, after: &Program, dialect: SqlDialect) -> MigrationDelta {
    let mut plan = MigrationDelta {
        dialect,
        from_fingerprint: build_migration_with_dialect(before, dialect).fingerprint,
        fingerprint: build_migration_with_dialect(after, dialect).fingerprint,
        changes: Vec::new(),
        blockers: Vec::new(),
        sql: String::new(),
    };
    let mut old: BTreeMap<_, _> = ordered_models(before)
        .into_iter()
        .map(|m| (&m.name, m))
        .collect();
    let mut available: BTreeSet<_> = old.keys().map(|k| k.as_str()).collect();
    let mut creates = String::new();
    let mut alters = String::new();
    let ordered = ordered_models(after);
    let changed_enums = enum_changes(before, after);
    // Create all new tables before adding references from existing tables.
    for m in &ordered {
        if old.contains_key(&m.name) {
            continue;
        }
        available.insert(&m.name);
        if matches!(dialect, SqlDialect::Postgres | SqlDialect::Mysql) {
            for fk in m.fields.iter().filter_map(|f| f.foreign_key.as_ref()) {
                if !available.contains(fk.target_model.as_str()) {
                    plan.blockers.push(format!(
                        "{}: cyclic reference to {} requires a separate foreign key migration",
                        m.name, fk.target_model
                    ));
                }
            }
        }
        plan.changes.push(format!("create_table {}", m.name));
        creates.push_str(&create_table(m, dialect, ""));
    }
    for m in ordered {
        if let Some(prev) = old.remove(&m.name) {
            compare_table(prev, m, &changed_enums, &mut plan, &mut alters);
        }
    }
    for name in old.keys() {
        plan.blockers
            .push(format!("{name}: table removed or renamed"));
    }
    if plan.status() == "ready" {
        let title = crate::brand::Brand::for_program(after).title();
        if dialect == SqlDialect::Mongo {
            plan.sql = format!(
                "// {title} mongo incremental migration (apply once)\n// From: {}\n// To: {}\n{creates}{alters}",
                plan.from_fingerprint, plan.fingerprint
            );
        } else {
            let begin = match dialect {
                SqlDialect::Sqlite => "PRAGMA foreign_keys = ON;\nBEGIN IMMEDIATE;",
                SqlDialect::Postgres => "BEGIN;",
                SqlDialect::Mysql => "SET FOREIGN_KEY_CHECKS = 1;\nSTART TRANSACTION;",
                SqlDialect::Mongo => unreachable!(),
            };
            plan.sql = format!(
                "-- {title} {} incremental migration (apply once)\n-- From: {}\n-- To: {}\n{begin}\n{creates}{alters}COMMIT;\n",
                dialect.as_str(), plan.from_fingerprint, plan.fingerprint
            );
        }
    }
    plan
}
