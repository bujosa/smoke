# The website of Smoke

One page, written in Smoke. The build is one HTML file with its fonts, picture and code inside.

```sh
smoke dev site/app.smoke
smoke build site/app.smoke --target html --out site/dist
```

`.github/workflows/site.yml` publishes it to GitHub Pages when `site/` changes on `main`. It is skipped while the repository is private, because GitHub Pages needs a public one on the free plan.

| File | What it has |
| --- | --- |
| `app.smoke` | The page |
| `drawing.smoke` | The letters of the logo and the smoke that leaves them |
| `examples.smoke` | The programs on the page |
| `site.css` | The layout and the greys. Orange is only for what is wrong |
| `assets.css` | Fonts and the picture of a Smokestack app. See [FONTS.md](FONTS.md) |

The mistakes on the page are real. [`tests/site_web.cjs`](../tests/site_web.cjs) opens the page, picks each one, compiles the code it shows and compares the message, and does the same with the failed test.
