//! Production deployment bundle generator (`aether deploy <file.ae> [--out deploy/]`).
//!
//! Generates ready-to-ship container & cloud configs tailored to the Aether project:
//! - `Dockerfile`         (slim Bun runtime, non-root, `/_aether/health` HEALTHCHECK, persistent `/data`)
//! - `docker-compose.yml` (persistent volumes for SQLite + `/_aether/upload` files + `.env`)
//! - `fly.toml`           (Fly.io auto-scaling + health check + persistent volume)
//! - `render.yaml`        (Render web service blueprint + persistent disk)
//! - `wrangler.toml`      (Cloudflare Workers Edge deployment)
//! - `migrations/`        (both SQLite & PostgreSQL deterministic DDL scripts)

use std::fs;
use std::path::{Path, PathBuf};

use crate::ast::{Item, Program};
use crate::codegen::{build_program_with_options, BuildOptions, BuildTarget};
use crate::json::Json;
use crate::migrate::{build_migration_with_dialect, SqlDialect};
use crate::span::FileMap;

pub struct DeployPlan {
    pub app_name: String,
    pub out_dir: PathBuf,
    pub files_written: Vec<PathBuf>,
    pub uses_ai: bool,
    pub has_db: bool,
    pub has_ws: bool,
    pub native_c: bool,
    pub sqlite_fingerprint: String,
    pub postgres_fingerprint: String,
    pub mysql_fingerprint: String,
    pub mongo_fingerprint: String,
}

fn sanitize_app_name(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch == '-' || ch == '_') && !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "aether-app".to_string()
    } else {
        trimmed
    }
}

pub fn generate_deploy_bundle(
    program: &Program,
    files: &FileMap,
    out_dir: &Path,
    explicit_name: Option<&str>,
) -> Result<DeployPlan, String> {
    generate_deploy_bundle_with_options(program, files, out_dir, explicit_name, false)
}

pub fn generate_deploy_bundle_with_options(
    program: &Program,
    files: &FileMap,
    out_dir: &Path,
    explicit_name: Option<&str>,
    native_c: bool,
) -> Result<DeployPlan, String> {
    let inferred = explicit_name.map(|s| s.to_string()).unwrap_or_else(|| {
        let primary = &files.primary().name;
        Path::new(primary)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("aether-app")
            .to_string()
    });
    let app_name = sanitize_app_name(&inferred);
    let compiler = crate::brand::Brand::for_program(program).compiler_label();

    let mut uses_ai = false;
    let mut has_db = false;
    let mut has_ws = false;
    for item in &program.items {
        match item {
            Item::Model(m) if m.has_db_id() => has_db = true,
            Item::Service(s) => {
                for m in &s.methods {
                    for u in &m.uses {
                        if u.name == "ai" {
                            uses_ai = true;
                        }
                        if u.name == "db" || u.name.starts_with("db.") {
                            has_db = true;
                        }
                    }
                }
            }
            Item::View(v) if !v.on_channel.is_empty() => {
                has_ws = true;
            }
            _ => {}
        }
    }

    if crate::codegen::console::is_console(program) {
        return Err("For a console program use build --target console and distribute the console directory.".into());
    }
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("Failed creating '{}': {}", out_dir.display(), e))?;
    let mut written = Vec::new();

    // 1. Build production artifacts inside out_dir/dist
    let dist_dir = out_dir.join("dist");
    let opts = BuildOptions { minify: true };
    if native_c {
        let c_src = crate::codegen::c_backend::emit_c(program).map_err(|e| {
            format!(
                "Cannot generate native C11 deploy bundle: {e} Omit --native to use the JS/Bun runtime."
            )
        })?;
        let c_dir = dist_dir.join("c");
        fs::create_dir_all(&c_dir).map_err(|e| e.to_string())?;
        let c_path = c_dir.join("main.c");
        fs::write(&c_path, c_src).map_err(|e| e.to_string())?;
        written.push(c_path);
    } else {
        let arts_all =
            build_program_with_options(program, Some(files), BuildTarget::All, &dist_dir, opts)?;
        let arts_edge =
            build_program_with_options(program, Some(files), BuildTarget::Edge, &dist_dir, opts)?;
        for a in arts_all.into_iter().chain(arts_edge) {
            written.push(a.path);
        }
    }

    // 2. Deterministic SQLite, PostgreSQL, MariaDB/MySQL & MongoDB migrations
    let mig_dir = out_dir.join("migrations");
    fs::create_dir_all(&mig_dir).map_err(|e| e.to_string())?;
    let sq = build_migration_with_dialect(program, SqlDialect::Sqlite);
    let pg = build_migration_with_dialect(program, SqlDialect::Postgres);
    let my = build_migration_with_dialect(program, SqlDialect::Mysql);
    let mg = build_migration_with_dialect(program, SqlDialect::Mongo);
    let sq_path = mig_dir.join("0001_sqlite.sql");
    let pg_path = mig_dir.join("0001_postgres.sql");
    let my_path = mig_dir.join("0001_mysql.sql");
    let mg_path = mig_dir.join("0001_mongo.mongosh.js");
    fs::write(&sq_path, &sq.sql).map_err(|e| e.to_string())?;
    fs::write(&pg_path, &pg.sql).map_err(|e| e.to_string())?;
    fs::write(&my_path, &my.sql).map_err(|e| e.to_string())?;
    fs::write(&mg_path, &mg.sql).map_err(|e| e.to_string())?;
    written.push(sq_path);
    written.push(pg_path);
    written.push(my_path);
    written.push(mg_path);

    // 3. Production Dockerfile
    let ai_env_comment = if uses_ai {
        "# Optional AI provider keys: OPENAI_API_KEY / ANTHROPIC_API_KEY / GEMINI_API_KEY / AI_BASE_URL\n"
    } else {
        ""
    };
    let dockerfile = if native_c {
        let sqlite_pkg = if has_db { " sqlite-libs libpq" } else { "" };
        format!(
            r#"# Generated by {compiler} — Single-Binary Full-Stack Native C11 Container (~10 MB)
FROM alpine:3.21 AS builder
RUN apk add --no-cache gcc musl-dev
WORKDIR /src
COPY dist/c/main.c ./main.c
RUN gcc -std=c11 -O3 -ffunction-sections -fdata-sections -Wl,--gc-sections -s main.c -o /app-server -pthread -lm -ldl

FROM alpine:3.21
RUN apk add --no-cache{sqlite_pkg} && adduser -D -H orkalio && mkdir -p /data && chown orkalio:orkalio /data
WORKDIR /app
COPY --from=builder /app-server ./server
USER orkalio
ENV ORKALIO_HOST=0.0.0.0 \
    PORT=3000 \
    ORKALIO_DB_PATH=/data/{name}.db
EXPOSE 3000
HEALTHCHECK --interval=15s --timeout=3s --start-period=2s --retries=3 \
  CMD wget -qO- http://127.0.0.1:3000/_aether/health || exit 1

CMD ["./server"]
"#,
            name = app_name,
            sqlite_pkg = sqlite_pkg
        )
    } else {
        format!(
            r#"# Generated by {compiler} — Zero-Dependency Full-Stack Container
FROM oven/bun:1-alpine
WORKDIR /app

COPY dist/server ./server
COPY dist/web ./web
RUN mkdir -p /data/uploads && chown -R bun:bun /app /data

USER bun
ENV PORT=3000 \
    AETHER_DB_PATH=/data/{name}.db \
    AETHER_UPLOADS_DIR=/data/uploads \
    AETHER_LOG=json
{ai_comment}
EXPOSE 3000
HEALTHCHECK --interval=15s --timeout=3s --start-period=5s --retries=3 \
  CMD wget -qO- http://127.0.0.1:3000/_aether/health || exit 1

CMD ["bun", "server/server.mjs"]
"#,
            name = app_name,
            ai_comment = ai_env_comment
        )
    };
    let df_path = out_dir.join("Dockerfile");
    fs::write(&df_path, dockerfile).map_err(|e| e.to_string())?;
    written.push(df_path);

    // 4. docker-compose.yml
    let compose = format!(
        r#"# Generated by {compiler}
services:
  {name}:
    build: .
    ports:
      - "3000:3000"
    environment:
      PORT: "3000"
      AETHER_DB_PATH: "/data/{name}.db"
      AETHER_UPLOADS_DIR: "/data/uploads"
      AETHER_LOG: "json"
      # Optional Turso / LibSQL cloud sync:
      # AETHER_DB_URL: "libsql://your-db.turso.io"
      # AETHER_DB_TOKEN: "${{AETHER_DB_TOKEN}}"
      # Optional AI provider:
      # OPENAI_API_KEY: "${{OPENAI_API_KEY}}"
    volumes:
      - aether_data:/data
    restart: unless-stopped

volumes:
  aether_data:
"#,
        name = app_name
    );
    let compose_path = out_dir.join("docker-compose.yml");
    fs::write(&compose_path, compose).map_err(|e| e.to_string())?;
    written.push(compose_path);

    // 5. fly.toml (Fly.io)
    let fly_toml = format!(
        r#"# Generated by {compiler} — Fly.io Deployment
app = "{name}"
primary_region = "iad"

[env]
  PORT = "3000"
  AETHER_DB_PATH = "/data/{name}.db"
  AETHER_UPLOADS_DIR = "/data/uploads"
  AETHER_LOG = "json"

[http_service]
  internal_port = 3000
  force_https = true
  auto_stop_machines = "stop"
  auto_start_machines = true
  min_machines_running = 1

  [[http_service.checks]]
    interval = "15s"
    timeout = "3s"
    method = "GET"
    path = "/_aether/health"

[[mounts]]
  source = "aether_data"
  destination = "/data"
"#,
        name = app_name
    );
    let fly_path = out_dir.join("fly.toml");
    fs::write(&fly_path, fly_toml).map_err(|e| e.to_string())?;
    written.push(fly_path);

    // 6. render.yaml (Render Blueprint)
    let render_yaml = format!(
        r#"# Generated by {compiler} — Render Blueprint
services:
  - type: web
    name: {name}
    runtime: docker
    dockerfilePath: ./Dockerfile
    healthCheckPath: /_aether/health
    disk:
      name: aether-data
      mountPath: /data
      sizeGB: 1
    envVars:
      - key: PORT
        value: "3000"
      - key: AETHER_DB_PATH
        value: /data/{name}.db
      - key: AETHER_UPLOADS_DIR
        value: /data/uploads
      - key: AETHER_LOG
        value: json
"#,
        name = app_name
    );
    let render_path = out_dir.join("render.yaml");
    fs::write(&render_path, render_yaml).map_err(|e| e.to_string())?;
    written.push(render_path);

    // 7. Root wrangler.toml pointing to dist/edge/worker.mjs
    let wrangler = format!(
        "# Generated by {compiler} — Cloudflare Workers Edge\nname = \"{}\"\nmain = \"dist/edge/worker.mjs\"\ncompatibility_date = \"2025-01-01\"\n",
        app_name
    );
    let wrangler_path = out_dir.join("wrangler.toml");
    fs::write(&wrangler_path, wrangler).map_err(|e| e.to_string())?;
    written.push(wrangler_path);

    Ok(DeployPlan {
        app_name,
        out_dir: out_dir.to_path_buf(),
        files_written: written,
        uses_ai,
        has_db,
        has_ws,
        native_c,
        sqlite_fingerprint: sq.fingerprint,
        postgres_fingerprint: pg.fingerprint,
        mysql_fingerprint: my.fingerprint,
        mongo_fingerprint: mg.fingerprint,
    })
}

pub fn format_deploy_json(plan: &DeployPlan) -> String {
    Json::obj(vec![
        ("ok", Json::Bool(true)),
        ("app_name", Json::s(&plan.app_name)),
        ("out_dir", Json::s(plan.out_dir.display().to_string())),
        ("native_c", Json::Bool(plan.native_c)),
        ("uses_ai", Json::Bool(plan.uses_ai)),
        ("has_db", Json::Bool(plan.has_db)),
        ("has_ws", Json::Bool(plan.has_ws)),
        ("sqlite_fingerprint", Json::s(&plan.sqlite_fingerprint)),
        ("postgres_fingerprint", Json::s(&plan.postgres_fingerprint)),
        ("mysql_fingerprint", Json::s(&plan.mysql_fingerprint)),
        ("mongo_fingerprint", Json::s(&plan.mongo_fingerprint)),
        (
            "files",
            Json::Arr(
                plan.files_written
                    .iter()
                    .map(|p| Json::s(p.display().to_string()))
                    .collect(),
            ),
        ),
    ])
    .to_pretty()
}
