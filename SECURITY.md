# Security Policy

## Security Guarantees in Smoke

Smoke is designed from the ground up for supply-chain and runtime safety:

1. **Zero postinstall scripts**: `smoke add` and `smoke install` never execute arbitrary code from dependencies.
2. **Static capability sandboxing (`E0309`)**: Packages must declare `permissions` in `smoke.json` (e.g., `[]` for 100% pure libraries). Consumers can narrow permissions further with `--permissions`.
3. **SHA-256 content integrity**: Both local and HTTP/HTTPS registries verify pure-Rust FIPS 180-4 SHA-256 digests (`smoke.lock` and `smoke pkg audit --locked`) before trusting downloaded packages.
4. **Parameterized SQL & Secret Field Redaction**: Database queries bind parameters separately (`$1..$N`), and `@secret` model fields are automatically stripped from JSON responses.

## Supported Versions

| Version | Supported |
| --- | --- |
| `1.8.x` | Yes |
| `1.7.x` | Security fixes only |
| `< 1.7` | No |

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report vulnerabilities privately via GitHub Security Advisories on `bujosa/onza`. Include:
- Affected version and target (`server`, `c`, `web`, `mobile`, `pkg`, `lsp`, or `mcp`)
- Minimal `.smoke` reproduction snippet or registry steps
- Potential impact and suggested fix (if known)

We aim to acknowledge reports within 48 hours and publish coordinated fixes promptly.
