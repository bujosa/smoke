# {{NAME}}

Reusable **Aether (`.ae`)** package with a declared capability list (`permissions: []`).

## Install in an Aether app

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
aether check
aether test
aether pkg pack
```
