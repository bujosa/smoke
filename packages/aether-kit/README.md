# `aether-kit`

Official example reusable **Aether (`.ae`) package** demonstrating capability-sandboxed sharing (`"permissions": ["ui"]` — mathematically guaranteed never to touch `db`, `net`, `env`, `secrets`, or `fs`).

## Install in Any Aether App

```bash
aether add aether-kit --path ./packages/aether-kit
aether pkg audit
```

## Import

```aether
import { slugify, format_usd, MetricPill } from "aether-kit"
```
