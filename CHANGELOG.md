# Changelog

Each release publishes six crates together at one version, and they pin each other exactly:
`mhr-gpui-kit`, `mhr-gpui-kit-component`, `mhr-gpui-kit-base`, `mhr-gpui-kit-writing`,
`mhr-gpui-kit-assets` and `mhr-gpui-kit-component-macros`.

## 0.9.0

The six crates move to 0.9.0 together and pin mhr-gpui 0.2.1.

- Themes can set `control.style` in `colors` to `relief` for raised buttons and inset
  fields or `connected` for flat buttons with shared edges. In both styles a press
  pushes the button in without moving its label. Existing themes keep their usual controls.
- Custom controls can use `Theme::control_style()` and `Theme::control_depth()`.
  See [Control depth](docs/themes.md#control-depth) for the available styles and tokens.

### Breaking change

`ThemeConfigColors` gains two fields. If you construct it with a struct literal, add
`control_style` and `control_shadow` or use `..Default::default()`.

## 0.8.5

- Speech records through Capta, the same way Arko does. Linux builds no longer need ALSA
  or `libasound2-dev`. Recording on Linux uses PulseAudio or PipeWire with `pipewire-pulse`.
- Opening the microphone no longer blocks the UI.

The six crates move to 0.8.5 together and pin mhr-gpui 0.2.1.

## 0.8.4

- A scrollbar acts on a press, a finger on its thumb and the pointer's hover only where its track
  is the topmost hitbox under the pointer. A press on an element over the track, such as a sheet's
  close button, no longer jumps the scrollbar beneath it.

The six crates move to 0.8.4 together and pin mhr-gpui 0.2.1.

## 0.8.3

Text, icons and buttons can lay out by their ink.

- `gpui_kit::component::ink`, from `gpui-base`, makes an element's layout box its ink box, as CSS's
  `text-box-trim` does with `text-box-edge: cap alphabetic`. In a row of trimmed elements,
  `items_center` aligns ink centres, `items_end` puts baselines and ink bottoms on one line, and
  gaps and padding measure between inks. The elements still paint and take clicks over their
  whole boxes.
  - `ink_text` is text whose box runs from the cap top of its first line to the baseline of its
    last, and for text that doesn't wrap, from its first glyph's ink to its last's. The box is
    measured from the lines as shaped, wrapped and truncated. A line in fallback fonts alone,
    such as Chinese or an emoji, runs from the top to the bottom of its glyphs' ink. Hidden
    overflow clips the glyphs that reach past the box, so truncate it with
    `whitespace_nowrap().text_ellipsis().min_w_0()` rather than `truncate()`.
  - `between(leading, center, trailing)` centres an element between the inks of two others, such
    as a title between a back button and a close button.
  - `svg_ink` and `svg_data_ink` measure where an SVG's drawing lands as GPUI paints it, and
    `ink_box` lays an element of known size out by its ink. `TextMetrics` gives a text style's
    cap height, x-height, ascent, descent and baseline.
  - Ink boxes are an even number of device pixels tall and wide, so their centres land on the
    same pixel boundaries as other even boxes, with their ink within half a device pixel.
- `Icon::trim_to_ink`, `Label::trim_to_ink` and `Button::trim_to_ink` lay those out by their ink.
  A padded button centres its label's capitals and its icon's drawing and pads them from their
  ink, with 6 px between icon and label at the extra small and small sizes. An icon button's
  layout box becomes its glyph's drawing, for a close button whose glyph meets a header's
  padding. A turning icon, such as a disclosure chevron, lays out by the square around its
  drawing, so nothing beside it moves. Buttons that don't ask keep their layout.

The six crates move to 0.8.3 together and pin mhr-gpui 0.2.1, which measures glyph ink and trims
text to it.

## 0.8.2

A text field looks focused while its drawn context menu is open.

- A right-click on selected text in a field that shows GPUI's drawn menu hid the selection's
  highlight until the menu closed, and the caret and an input's focus border with it. The drawn
  menu takes the keyboard focus, and the field drew those only while it had the focus itself. It
  now draws as focused while the focus stays in its menu, as under an operating system's menu.
- A field emits no `InputEvent::Blur` as its drawn menu opens, and no `InputEvent::Focus` as it
  closes. It emits `InputEvent::Blur` when the focus moves from the menu somewhere else.
- A menu drawn in the window calls `gpui_base::input::drawn_menu_took_focus` to tell a text field
  it took the field's focus, and the field holds it the same way. `is_focused` on a field's state
  says whether the field has the focus or its menu holds it.

The six crates move to 0.8.2 together and still pin mhr-gpui 0.2.0.

## 0.8.1

The kit's crates compile together with any mix of their test features.

- `mhr-gpui-kit-component` failed to compile when another crate in the build turned on
  `test-support` in `mhr-gpui-kit-base` but not in the component crate. An app's tests did that
  when they depended on `mhr-gpui-kit-base` or `mhr-gpui-kit-writing` with `test-support`. The
  component crate now compiles with the feature on in either crate, in both or in neither.
- The `gpui-kit` and `gpui-kit-design-guides` skills send agents to docs.rs and to this
  repository's source, gallery and examples. They used to fetch pages from upstream GPUI Kit's
  site, which describe upstream's releases.
- The repository no longer carries upstream's web gallery, its WebAssembly example or upstream's
  agent files.

The six crates move to 0.8.1 together and still pin mhr-gpui 0.2.0.

## Earlier releases

- [0.8.0](https://github.com/mesa-hills-research/gpui_kit/releases/tag/v0.8.0)
- [0.7.17](https://github.com/mesa-hills-research/gpui_kit/releases/tag/v0.7.17)
- [0.7.16](https://github.com/mesa-hills-research/gpui_kit/releases/tag/v0.7.16)
- [0.7.15](https://crates.io/crates/mhr-gpui-kit/0.7.15)
- [0.7.14](https://crates.io/crates/mhr-gpui-kit/0.7.14)
- [0.7.13](https://crates.io/crates/mhr-gpui-kit/0.7.13)
- [0.7.12](https://crates.io/crates/mhr-gpui-kit/0.7.12)
- [0.7.11](https://crates.io/crates/mhr-gpui-kit/0.7.11)
- [0.7.10](https://crates.io/crates/mhr-gpui-kit/0.7.10)
- [0.7.9](https://crates.io/crates/mhr-gpui-kit/0.7.9)
- [0.7.8](https://crates.io/crates/mhr-gpui-kit/0.7.8)
- [0.7.7](https://crates.io/crates/mhr-gpui-kit/0.7.7)
- [0.7.6](https://crates.io/crates/mhr-gpui-kit/0.7.6)
- [0.7.5](https://crates.io/crates/mhr-gpui-kit/0.7.5)
- [0.7.4](https://crates.io/crates/mhr-gpui-kit/0.7.4)
- [0.7.3](https://crates.io/crates/mhr-gpui-kit/0.7.3)
- [0.7.2](https://crates.io/crates/mhr-gpui-kit/0.7.2)
