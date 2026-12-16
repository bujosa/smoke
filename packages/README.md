# Official Onza Packages (`packages/`)

Every official Onza package is statically capability-sandboxed at compile time (`E0309`), contains **zero postinstall scripts**, and includes full unit tests verified by `onza test`.

| Package | Version | Permissions | Purpose |
| --- | --- | --- | --- |
| [`onza-validate`](./onza-validate/src/lib.oz) | `1.0.0` | `[]` (pure) | Email/URL validation, slugify, password strength, filename sanitization, structured `ValidationReport` |
| [`onza-money`](./onza-money/src/lib.oz) | `1.0.0` | `[]` (pure) | Integer-cents currency arithmetic, tax/discount bps, `DisplayMoney` trait, zero float drift |
| [`onza-datetime`](./onza-datetime/src/lib.oz) | `1.0.0` | `[]` (pure) | `Duration` model, human formatting, relative `time_ago`, leap-year & calendar utilities |
| [`onza-http`](./onza-http/src/lib.oz) | `1.0.0` | `[]` (pure) | RFC 7807 `ProblemDetails`, `PageMeta`, pagination offset & limit clamping |
| [`onza-auth`](./onza-auth/src/lib.oz) | `1.0.0` | `[]` (pure) | RBAC `Role` hierarchy (`Viewer` → `Owner`), `Principal`, multi-tenant guard helpers |
| [`onza-ui`](./onza-ui/src/lib.oz) | `1.0.0` | `["ui"]` | Reusable Web/Mobile SaaS components (`KpiTile`, `EmptyNotice`, `PermissionBadge`, `PricingTier`) |
| [`aether-kit`](./aether-kit/src/lib.ae) | `0.1.0` | `["ui"]` | Legacy compatibility utilities & UI components |

## Discover & Install

```sh
# Search the catalog
onza pkg search --registry packages
onza pkg info onza-money --registry packages

# Add to any Onza project
onza add onza-money --path ../packages/onza-money

# Or publish to a local/HTTP registry and install with SHA-256 verification
onza pkg publish packages/onza-money --registry ./registry
onza add onza-money --registry ./registry --version 1.0.0
onza pkg audit --locked
```
