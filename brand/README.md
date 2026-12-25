# Smoke brand

The stem of the `k` turns into smoke. The same stem on its own, with the ember lit under it, is the icon.

Source files use `.smoke`, the manifest is `smoke.json` and the command is `smoke`.

| Usage | Light surface | Dark surface |
|---|---|---|
| Wordmark | [smoke.svg](smoke.svg) | [smoke-dark.svg](smoke-dark.svg) |
| Icon | [smoke-symbol.svg](smoke-symbol.svg) | [smoke-symbol-dark.svg](smoke-symbol-dark.svg) |
| App, favicon and avatar | [smoke-app.svg](smoke-app.svg) | [smoke-app.svg](smoke-app.svg) |

## Smokestack

The framework is a chimney: three blocks, one for the server, one for the page and one for the phone, with the top one lit and the smoke of the language coming out of it.

| Usage | Light surface | Dark surface |
|---|---|---|
| Wordmark | [smokestack.svg](smokestack.svg) | [smokestack-dark.svg](smokestack-dark.svg) |
| Icon | [smokestack-symbol.svg](smokestack-symbol.svg) | [smokestack-symbol-dark.svg](smokestack-symbol-dark.svg) |
| App and avatar | [smokestack-app.svg](smokestack-app.svg) | [smokestack-app.svg](smokestack-app.svg) |

## Rules

- Every shape is flat: no gradients, no shadows.
- The wordmarks have one color. The ember is only in the icons.
- On the brand grey the icons are all white, because the ember does not stand out there (1.45:1).
- Leave clear space around the logo equal to the width of the `k` stem. Alt text is the name, `Smoke` or `Smokestack`.

## Palette

| Name | Value | Use |
|---|---|---|
| Smoke | `#72777D` | Brand surfaces, with white on top (4.5:1) |
| Soot | `#0B0C0D` | Text, and dark surfaces |
| White | `#FFFFFF` | Text on dark, and light surfaces |
| Ember | `#FF5A1F` | Failures, the cursor and the main action. Not for small text on white (3.1:1) |
| Dark ember | `#BF3A08` | Links and code on light surfaces |

## Type

- Headings: Unbounded, semibold.
- Text: IBM Plex Sans. Code: IBM Plex Mono.

The letters of the wordmark start from Unbounded, which has the [SIL Open Font License](https://openfontlicense.org).

## Words

- The language is **Smoke**, the framework is **Smokestack**, the registry is **Smokehouse**, libraries are called `smoke-*`.
- "See it before it burns." is the line under the name.
- Tests end in white smoke or in black smoke.
- The joke stays there. Commands are plain words (`check`, `test`, `build`) and errors are always serious.

## In the terminal and the editor

Grey for everything, orange for what is wrong. A warning is not orange. The [editor themes](../editors/vscode/themes) follow the same rule, so a mistake is the only color on the screen.
