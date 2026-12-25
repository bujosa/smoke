# Official Smoke Packages (`packages/`)

Every official Smoke package is statically capability-sandboxed at compile time (`E0309`), contains **zero postinstall scripts**, and includes full unit tests verified by `smoke test`.

| Package | Version | Permissions | Purpose |
| --- | --- | --- | --- |
| [`smoke-validate`](./smoke-validate/src/lib.smoke) | `1.0.0` | `[]` (pure) | Email/URL validation, slugify, password strength, filename sanitization, structured `ValidationReport` |
| [`smoke-money`](./smoke-money/src/lib.smoke) | `1.0.0` | `[]` (pure) | Integer-cents currency arithmetic, tax/discount bps, `DisplayMoney` trait, zero float drift |
| [`smoke-datetime`](./smoke-datetime/src/lib.smoke) | `1.0.0` | `[]` (pure) | `Duration` model, human formatting, relative `time_ago`, leap-year & calendar utilities |
| [`smoke-http`](./smoke-http/src/lib.smoke) | `1.0.0` | `[]` (pure) | RFC 7807 `ProblemDetails`, `PageMeta`, pagination offset & limit clamping |
| [`smoke-auth`](./smoke-auth/src/lib.smoke) | `1.0.0` | `[]` (pure) | RBAC `Role` hierarchy (`Viewer` → `Owner`), `Principal`, multi-tenant guard helpers |
| [`smoke-ui`](./smoke-ui/src/lib.smoke) | `1.0.0` | `["ui"]` | Reusable Web/Mobile SaaS components (`KpiTile`, `EmptyNotice`, `PermissionBadge`, `PricingTier`) |
| [`aether-kit`](./aether-kit/src/lib.ae) | `0.1.0` | `["ui"]` | Legacy compatibility utilities & UI components |

## Discover & Install

```sh
# Search the catalog
smoke pkg search --registry packages
smoke pkg info smoke-money --registry packages

# Add to any Smoke project
smoke add smoke-money --path ../packages/smoke-money

# Or publish to a local/HTTP registry and install with SHA-256 verification
smoke pkg publish packages/smoke-money --registry ./registry
smoke add smoke-money --registry ./registry --version 1.0.0
smoke pkg audit --locked
```
