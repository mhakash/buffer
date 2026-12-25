# Excalidraw fonts

The fonts Excalidraw draws text with, bundled so Labs → Excalidraw matches it
(`src/excalidraw/mod.rs`, `BUNDLED_FONTS`). Taken from
[excalidraw/excalidraw](https://github.com/excalidraw/excalidraw) `packages/excalidraw/fonts/`
(verified 2026-12-25): its `.woff2` files (some split by character range) converted to TTF and
merged with fontTools, family names cleaned (`Comic Shanns`, `Cascadia Code`, `Lilita One`, …),
weight set to regular.

| File | Excalidraw font id | Licence |
|---|---|---|
| `Virgil.ttf` | 1 | SIL Open Font License 1.1 |
| `Cascadia.ttf` | 3 (Cascadia Code, © Microsoft) | SIL Open Font License 1.1 |
| `Excalifont.ttf` | 5 | SIL Open Font License 1.1 |
| `Nunito.ttf` | 6 (© The Nunito Project Authors) | SIL Open Font License 1.1 |
| `Lilita.ttf` | 7 (Lilita One, © Juan Montoreano) | SIL Open Font License 1.1 |
| `ComicShanns.ttf` | 8 (© Shannon Miwa) | MIT |

`ComicShanns.ttf` has one glyph added here: `·` (U+00B7, its period raised to half the
x-height). Without it the fallback font for that character spilled onto neighbouring words.

Re-create (needs `pip install fonttools brotli`): download each folder's `.woff2` files, then per
font `TTFont(f).flavor = None` → save, merge the parts with `fontTools.merge.Merger`, and set name
IDs 1/2/4/6 and `OS/2.usWeightClass = 400`.
