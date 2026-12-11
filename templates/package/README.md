# {{NAME}}

Reusable **Aether (`.ae`)** package with static capability sandboxing (`permissions: []` = 100% pure).

## Install in an Aether App

```bash
aether add {{NAME}} --path ../{{NAME}}
# or via git:
# aether add {{NAME}} --git https://github.com/<user>/{{NAME}}.git
```

## Usage

```aether
import { slugify, clamp } from "{{NAME}}"
```

## Verify & Pack

```bash
aether check src/lib.ae
aether test src/lib.ae
aether pkg pack
```
