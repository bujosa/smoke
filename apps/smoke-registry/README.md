# Smoke Package Registry (`apps/smoke-registry`)

Self-hostable full-stack **Smoke Package Registry** (Web catalog + JSON API + SQLite WAL / PostgreSQL) written 100% in **Smoke (`.smoke`)**.

## Quick Start

```sh
# Development server with live reload
smoke dev apps/smoke-registry/app.smoke

# Run built-in tests
smoke test apps/smoke-registry/app.smoke

# Compile to a standalone native C11 binary (~120 KB, ~3 MB RSS)
smoke build apps/smoke-registry/app.smoke --target c --minify --out dist
./dist/c/main
```

## API Endpoints

- `GET /api/packages` — List all published packages with capability permissions and SHA-256 digests
- `GET /api/packages/:name` — Fetch package metadata by name
- `POST /api/packages/publish` — Register or update a package version entry
- `POST /api/packages/seed` — Populate the 6 official audited `smoke-*` packages
- `GET /_smoke/docs` & `GET /_smoke/openapi.json` — Interactive OpenAPI 3.1 reference
- `GET /_smoke/health?deep=1` — Health and database readiness check
