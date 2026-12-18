# Themes

`ThemeRegistry` loads theme files from [`themes/`](../themes). Use the tools in
[`script/themes`](../script/themes) to check contrast, adjust colors that fail, generate themes
from small palette specs, and preview every theme. They require only Python 3.11 or later.

```sh
python3 -I script/themes check                     # every file in themes/
python3 -I script/themes check themes/macos.json   # one file
python3 -I script/themes fix themes/ayu.json       # move the colors that fail until they pass
python3 -I script/themes generate                  # rebuild themes from script/themes/palettes/
python3 -I script/themes preview -o preview.html   # an HTML page showing every theme
```

## Control depth

Set `control.style` in `colors` to `relief` for raised actions and inset fields, or to
`connected` for flat groups with joined edges. In both styles an action sinks on press.
Omit `control.style` for standard controls.

Connected uses `input.border` for the one-pixel edge around secondary buttons and the
seams between grouped buttons. Give it at least 3:1 contrast with the surface underneath.

In both styles switches use `button.primary.background` when on. You can keep
`primary.background` neutral for selection and use a brighter color for actions.

`control.shadow` defaults to black. The kit adjusts the opacity for light and dark themes.
Use the button background tokens to shade the faces. For example:

```json
{
  "control.style": "relief",
  "control.shadow": "#000000",
  "button.background": "linear-gradient(180deg, #FAFAFA, #EAEAEA)",
  "button.hover.background": "linear-gradient(180deg, #FFFFFF, #F1F1F1)",
  "button.active.background": "#D9D9D9"
}
```

Use `Theme::control_style()` to read the active style. `Theme::control_depth()` returns
`Some(ControlDepth)` for Relief and Connected. For custom controls use `raised` on an
action, `pressed` while the user holds it down, `well` on a track, and `field` on a text box.

## Checking a theme

`check` validates each file against [`.theme-schema.json`](../.theme-schema.json). It then
computes the colors the kit draws using the same rules as the kit:

- Apply fallback values for missing keys.
- Derive hover and pressed colors and the text colors for tinted status buttons.
- Limit `list.active.background` and `table.active.background` to 20% opacity and
  `selection.background` to 30%.
- Composite each translucent color over the surface beneath it.

The checker measures the contrast of each pair of colors used together:

- Text on every surface, including list and table rows at rest, on hover, and when selected
- Menus, tabs, title and status bars, inputs, and every button variant and state
- Semantic colors as text and as fills, focus rings, borders, and the scrollbar thumb
- Editor text, line numbers, the current line number, gutter separator, caret, selection,
  search matches, and diagnostics
- Every syntax color on the editor background, on the active line, and under a selection
- Plain text and every syntax color on the Markdown code block background

For each failure the report lists both colors, where they appear, their contrast ratio, and the
required minimum. By default any failure gives an exit status of 1.

| Option | Effect |
| --- | --- |
| `--summary` | One line per theme with pass counts per level |
| `--all` | List passing checks too |
| `--notes` | List keys the kit ignores, such as Zed's `panel.background` |
| `--json` | Machine-readable results |
| `--report` | Exit 0 even when checks fail |

The schema lists aliases used by Zed themes and older theme files. For example, the kit accepts
`link.foreground` for `link`, `drag_border` for `drag.border`, and `comment.doc` for `comment_doc`.
If a theme sets both names, the kit's key takes precedence.

| Editor color | Key | Default |
| --- | --- | --- |
| Text | `editor.foreground` | `foreground` |
| Line numbers | `editor.line_number` | `muted.foreground` |
| Line number at the caret | `editor.active_line_number` | Editor text color |

Markdown code blocks use `editor.background` from `highlight`. If it's unset, they use the
input background. In light themes that's `background`. In dark themes it's `input.border` at
30% opacity over `background`.

Plain code inherits `foreground`, not `editor.foreground`. Syntax highlighting uses the editor's
colors and contrast levels. The editor background keeps those colors readable without changes
to individual palettes. Inline code still uses `accent.background`.

## Contrast rules

Ratios are WCAG 2 contrast ratios. Each pair belongs to one level:

| Level | Minimum | Used for |
| --- | --- | --- |
| text | 4.5 | Body text, labels, button text, links, status text, syntax colors, text on selected or hovered rows |
| ui | 3.0 | Focus ring, caret, the accent as a fill or as text (checked controls, sliders, progress, outline buttons), the active-row border, diagnostics, chart series, base colors |
| subtle | 3.0 | Line numbers, punctuation, inline hints, code under a selection |
| control | 1.4 | Input borders, the scrollbar thumb, the switch track when off |
| highlight | 1.2 | Text selection, the current search match, selected list and table rows, the active sidebar item |
| divider | 1.12 | Borders, separators, the gutter separator, whitespace markers |
| hover | 1.05 | Hover fills, other search matches, button hover against rest |

The text and ui levels follow WCAG 2.2 success criteria 1.4.3 (4.5:1 for text) and 1.4.11
(3:1 for the parts of a control that show its state). Line numbers, punctuation, and inline
hints use the large-text threshold of 3:1 so they're less prominent.

The kit uses one `primary` color for both accent text and accent fills. In a dark theme, white
text on the accent fill and accent text on the background can't both reach 4.5:1. The checker
therefore uses the ui level for accent text. Links use a separate `link` color and must reach
4.5:1.

The four lowest levels keep subtle elements visible. Their minimums are based on macOS
measurements and fall slightly below them. On white, a 10% black separator measures 1.25 and a hovered row in `#F0F0F0`
measures 1.14. The system blue selection measures 1.49.

For comparison, the report includes APCA lightness contrast (Lc) for text, subtle, and ui pairs.
Only WCAG ratios determine whether a theme passes. As a guide, body text reads well at Lc 60
or above and less prominent text at Lc 45 or above.

## Fixing a theme

`fix` adjusts a theme file to pass the contrast checks. For each failing pair it finds the
smallest change in OKLCH lightness that would pass while preserving hue and chroma. It tries
both colors and chooses the lowest-cost adjustment.

`fix` prefers changing the foreground to changing the fill behind it. It adjusts the
background, panels, and editor only as a last resort. A change costs more if it breaks a
passing pair. If changing lightness can't make a translucent fill visible or would remove most
of its color, `fix` increases opacity instead.

When `fix` adjusts a fallback color, it writes the new value into the file. It stops when every
check passes or it can make no further progress, with a limit of 60 rounds. It reports any
remaining failures. Use `-n` to preview changes without writing and `-v` to list every adjusted
color.

## Generating themes

`generate` builds theme files from palette specs in
[`script/themes/palettes`](../script/themes/palettes). For generated files in `themes/`, edit
the spec and regenerate the JSON. Use `generate --check` to compare files on disk with the
generated output. It exits with status 1 if they differ. Use `-v` to list every color adjusted
during tuning.

Specify a few colors and the generator derives the rest:

```toml
family = "Ember"
file = "ember.json"

[options]
shadow = true                      # any top-level theme key: shadow, radius, font.size…
active_line = "accent"             # tint the active line with the accent (default: neutral)

[options.styles]
comment = { font_style = "italic" }
keyword = { font_weight = 700 }

[[themes]]
name = "Ember Dark"
mode = "dark"
background = "oklch(0.205 0.012 55)"
foreground = "oklch(0.91 0.025 80)"
accent = "oklch(0.72 0.16 52)"
sidebar = "oklch(0.235 0.014 55)"  # optional, derived from the background when left out

[themes.semantic]                  # red, orange, yellow, green, cyan, blue, magenta
red = "oklch(0.70 0.17 28)"

[themes.syntax]                    # keyword, function, type, string, number, comment, …
keyword = "oklch(0.74 0.15 45)"
```

Use hex colors or `oklch(L C H)`. You can also specify the following roles:

- Surfaces: `editor`, `sidebar`, `title_bar`, `status_bar`, `tab_bar`, `popover`, and `control`
- Other UI colors: `muted`, `border`, `input_border`, `gutter_border`, `selection`, `link`, and `ring`
- Syntax: `property`, `attribute`, `tag`, `operator`, `punctuation`, `escape`, `regex`, `special`,
  `preproc`, and `title`

Each `[[accents]]` entry takes `name`, `light`, and `dark` and adds a light and dark theme for
that accent. Each theme's `accent_name` pattern determines its name. Use `[levels]` to raise
contrast requirements for the entire family.

The generator derives colors as follows:

- Hover fills, muted fills, borders, striped rows, and the sidebar keep the background hue.
  The generator mixes a small amount of foreground into the background in OKLab.
- Hover and pressed button fills move farther from the text color so a state change never
  lowers text contrast.
- Selections use the accent at 30% opacity. Selected list rows use it at 16% opacity in light
  themes and 20% in dark themes. The kit caps these opacities at 30% and 20% respectively.
- Semantic colors work as text and as fills. Text on these fills is white in light themes and
  matches the background in dark themes.
- The generator writes every color key the kit uses so built-in defaults don't affect the
  result.

After building a theme, `generate` checks contrast. For each failing pair it adjusts the role
that supplies one of the colors. For example, it prefers changing the color behind text on a
selection or search match. It moves the OKLCH lightness in small steps away from the other
color while keeping hue and chroma. The generator leaves the specified surfaces fixed, adjusts
the foreground only as a last resort, and changes only colors involved in failures. It repeats
until every check passes, no more adjustments are possible, or it reaches 500 rounds.

## Previewing

`preview` writes a self-contained HTML page with a small sample app for each theme. The app
uses the colors resolved by the kit and the theme's corner radii and shadow setting. It shows
a title bar, a sidebar with active and hovered rows, tabs, buttons, inputs, a menu, and a status
bar. The editor shows line numbers, syntax colors, a selection, and search matches.

Expand the issue count below each card to see contrast problems grouped by part of the
interface. Each entry lists both colors, the ratio, and the minimum. It also indicates whether
the theme sets the color or the kit supplies a fallback for a missing key. Use the filters at
the top to switch between generated and other themes and between light and dark themes.

## Generated themes

| File | Themes | Character |
| --- | --- | --- |
| `macos.json` | macOS Light, macOS Dark | Neutral greys, the system blue, Xcode-style code colors |
| `ember.json` | Ember Light, Ember Dark | Ivory or charcoal lit by a glowing orange |
| `glacier.json` | Glacier Light, Glacier Dark | Frost and blue slate with an ice-cyan accent |
| `beacon.json` | Beacon Light, Beacon Dark | High contrast, with text at 7:1 |
| `sorbet.json` | Sorbet Light, Sorbet Dark | Soft pastels on lavender cream or plum grey |
| `mesa.json` | Mesa Light, Mesa Dark | High desert sand, terracotta, and sage |
| `prism.json` | Prism Light, Prism Dark | Vivid, fully saturated colors |
| `lantern.json` | Lantern Light, Lantern Dark | Evening amber with almost no blue light |
| `folio.json` | Folio Light, Folio Dark | Paper and ink for reading and writing |
| `fern.json` | Fern Light, Fern Dark | Calm woodland greens |
| `radar.json` | Radar Green, Radar Amber | A phosphor screen in a dark room |
| `kiln.json` | Kiln Light, Kiln Dark | Warm charcoal or ivory with a fired-clay accent |
| `holly.json` | Holly Light, Holly Dark | Christmas colors of cranberry, pine, gold, and snow |
| `haunt.json` | Haunt | Halloween night in pumpkin and witch violet on violet-black |
| `onyx.json` | Onyx | True black for OLED screens, with soft text and a mint accent |
| `midnight.json` | Midnight | Deep navy night sky with a gold accent |
| `ash.json` | Ash | A dim dark grey for people who find dark themes too dark |
| `reef.json` | Reef Light, Reef Dark | Sunlit aqua shallows or the deep sea |
| `gazette.json` | Gazette | Newsprint in black ink with red headlines and little else |
| `windows.json` | Windows Light, Windows Dark | Flat and square like Windows 10, with system greys, a deeper Windows blue, and Visual Studio code colors |

## Tests

```sh
python3 -I -m unittest discover -s script/tests
```

The tests check the contrast calculations and compare the checker's key tables and schema with
the kit's Rust sources. They also check that every spec produces themes that pass the checks
and match the files in `themes/`.
