# Gemetric

Edit [glyph-paths.ts](glyph-paths.ts) using whole-number coordinates, with
half-unit offsets where needed for optical alignment. Stars use
fractional coordinates to keep all five tips evenly spaced. The initial
`M` is implicit; use `M` for additional subpaths and `Z` to close them. Empty
strings are placeholders and aren't included in the font.

The stars `★` and `☆` use identical paths. The generator fills the closed path for
`★`, keeping its outer edge identical to the outlined `☆`.
Both use a thinner outline with pointed joins instead of the usual bevels.

The hollow upward arrow `⇧` (`U+21E7`) labels the Shift key.

The game ships one variable WOFF2 with Light (300) through Regular (400).
Regular is the default. Toast icons use Light at 1.75rem. The font viewer
generates an in-memory preview with the same outlines plus Extra Light (200)
and Medium (500).

Letters, digits and other symbols have a 13-unit advance. Full stops and commas
use a 6-unit advance, with the same stroke weight, so numbers stay compact.
This spacing is built into the font and needs no CSS feature setting. Canvas
text uses native alignment to respect these widths.

Ligatures in `glyphPaths` are keyed by their text, using multiple characters.

The standard ligatures for `kg`, `m/s`, `m/s²`, and `°/s` each
advance 26 units, matching two regular characters. The original text remains
available for copying and accessibility; disabling ligatures shows the separate
characters instead.

The non-breaking space (`U+00A0`, `&nbsp;` in HTML) shares the regular space
glyph and its 13-unit advance. The thin space (`U+2009`, `&#8201;` in HTML)
advances 6.5 units and has no visible outline.

- Preview: `npm run tool:font-viewer`, then open the URL Vite prints
  (starting at port 3100). Saving glyphs updates the preview automatically.
- Game development, production builds, and the module viewer generate
  `gemetric.woff2` from `glyph-paths.ts`. To regenerate it manually, run
  `npm run font`.
- Test: `npm run test font-generation font-viewer text-rendering`.
