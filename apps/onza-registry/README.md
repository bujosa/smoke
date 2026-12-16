# Onza Package Registry (`apps/onza-registry`)

Self-hostable full-stack **Onza Package Registry** (Web catalog + JSON API + SQLite WAL / PostgreSQL) written 100% in **Onza (`.oz`)**.

## Quick Start

```sh
# Development server with live reload
onza dev apps/onza-registry/app.oz

# Run built-in tests
onza test apps/onza-registry/app.oz

# Compile to a standalone native C11 binary (~120 KB, ~3 MB RSS)
onza build apps/onza-registry/app.oz --target c --minify --out dist
./dist/c/main
```

## API Endpoints

- `GET /api/packages` — List all published packages with capability permissions and SHA-256 digests
- `GET /api/packages/:name` — Fetch package metadata by name
- `POST /api/packages/publish` — Register or update a package version entry
- `POST /api/packages/seed` — Populate the 6 official audited `onza-*` packages
- `GET /_onza/docs` & `GET /_onza/openapi.json` — Interactive OpenAPI 3.1 reference
- `GET /_onza/health?deep=1` — Health and database readiness check
