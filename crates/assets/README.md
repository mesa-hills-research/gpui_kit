# Sitka Assets

[Sitka](https://github.com/mesa-hills-research/gpui_kit) exposes its shared icon names
and assets through `sitka_gpui::assets`. This crate depends on GPUI but not GPUI Component,
so Base and other presentation layers can use the entire `IconName` catalog.

`sitka_gpui::assets::IconName` includes all 1,818 Lucide 1.43.0 icons and 12 retained Sitka
icons. `IconName::ALL` lists them. The build generates names from the bundled SVGs without
network access or another crate's source directory.

`Icon::new(...)` accepts both the shared enum and the original `sitka_gpui::component::IconName`.
Existing imports, exhaustive matches, and `.view(cx)` calls on the original enum still work
without a new trait import. Convert an original name to a shared name with `.into()`.

For a component entity from a shared name, use `Icon::new(name).view(cx)`. To call
`name.view(cx)` directly, import `sitka_gpui::component::IconNameExt`.

## Binary size

`Assets` still embeds only the original 101 component icons on native platforms. Apps can
supply more icons through their own `AssetSource` without redeclaring the component icons.
Only registering `AllAssets` embeds all 1,830 SVGs. Depending on this crate or using the
shared `IconName` alone doesn't reference every SVG.

| Native asset configuration | Embedded SVG data | Binary increase vs. default `Assets` |
| --- | ---: | ---: |
| Default component icons (101) | 44.28 KiB | 0 B (baseline) |
| Default + 2 application icons (103) | 45.04 KiB | +15.19 KiB |
| Default + 10 application icons (111) | 48.09 KiB | +19.19 KiB |
| Explicit `AllAssets` (1,830) | 731.45 KiB | +1.02 MiB |

In this example the 10 extra SVGs totaled 3,903 bytes. They added 19,648 bytes (about
19 KiB) to the binary rather than the full catalog. This includes lookup and list
merging code for the extra source, metadata, and alignment. The table shows increases,
not whole app sizes or fixed costs per icon. Results depend on SVG complexity,
toolchain, and source implementation.

The measurements used Lucide 1.43.0 on Linux x86_64 with Rust 1.98.0, `--release`, and
stripped symbols. Each program used the same `IconName` lookup and runtime asset path.
The extra source fell back to `Assets` and merged, sorted, and deduplicated both lists.
The 10 extras were `Accessibility`, `AlarmClock`, `Archive`, `Award`, `Backpack`, `Bike`, `Bird`,
`Camera`, `Coffee`, and `Compass`. The two-icon case used the first two.

Binary size differs from RAM use. Selected sources borrow static bytes without copying
or caching them. Rendering still allocates memory for parsing, rasterization, and render
caches. Shared-name lookup at run time can retain a table of names and paths. Cargo's
downloaded package and build artifacts still include the full catalog.

## Default component icons and application extras

Keep the existing registration:

```rust
use sitka_gpui::assets::Assets;
let app = sitka_gpui::application().with_assets(Assets);
```

On native platforms this embeds the icons in `default-icons.txt`. The existing
`Assets::get`, `Assets::iter`, `Assets::new`, and `AssetSource` APIs still work.
To embed extra SVGs, supply your own source and fall back to `Assets` for component
paths. See [the extra-assets example](examples/extra_assets.rs).

Use the optional macro to create a separate source for bundled extras without
copying SVG files:

```rust
use sitka_gpui::assets::icon_assets;
icon_assets!(ExtraIcons, [Accessibility, AlarmClock]);
```

Combine `ExtraIcons` with `Assets` in your app's `AssetSource`. The macro doesn't
replace the default bundle automatically. Apps without Component can register the
selected source alone.

Choose icons at compile time. On native platforms and WASM the source references
only the selected SVGs. Loads borrow static bytes and return `Ok(None)` for unlisted
paths. To make the source public, use `icon_assets!(pub ExtraIcons, [...])`.

## Explicit complete bundle

Register `AllAssets` to include every bundled icon on native platforms. On WASM,
`Assets::new(endpoint)` and `AllAssets::new(endpoint)` both load icons on demand
from a CDN instead of embedding the bundle. Deploy `assets/icons` under
`{endpoint}/assets/icons/`. The macro-generated source needs no CDN.

## Updating Lucide

`lucide.json` pins the upstream version, archive SHA-256, and canonical icon
count. Update those fields for a new release, then run from the repository root:

```sh
bun script/sync-lucide.ts
bun script/sync-lucide.ts --check
```

Use a version of Bun with `Bun.Archive` support. To work offline, pass
`--archive /path/to/archive.tar.gz`. The script checks the archive hash, copies every
canonical SVG and the upstream license, and preserves custom and retired filenames.
It leaves `default-icons.txt` alone. Expanding the default component bundle requires
an explicit compatibility decision. Use `--check` to compare every upstream file
byte for byte.

## Fonts

The optional `fonts` feature on `sitka-gpui` embeds upright and italic variable fonts
for Work Sans and JetBrains Mono (about 1.3 MiB total). Every weight comes from the
font design. Medium, semibold, and bold text keep their shapes without synthesized
bold. Register the fonts before opening a window and set their families in the theme:

```rust
use sitka_gpui::assets::fonts;
use sitka_gpui::component::{FontOverrides, Theme};

cx.text_system().add_fonts(fonts::all())?;
// As font overrides, which every later theme switch keeps.
Theme::update(cx, |theme| {
    theme.set_font_overrides(
        FontOverrides::new()
            .with_font_family(fonts::WORK_SANS_FAMILY)
            .with_mono_font_family(fonts::JETBRAINS_MONO_FAMILY),
    )
});
```

| File in `fonts/` | Source | SHA-256 |
| --- | --- | --- |
| `work-sans/WorkSans-Variable.ttf` | Google Fonts `ofl/worksans/WorkSans[wght].ttf` (Work Sans repository commit b35c810) | `f50f61f2…1f9f63` |
| `work-sans/WorkSans-Italic-Variable.ttf` | Google Fonts `ofl/worksans/WorkSans-Italic[wght].ttf` | `0a9f935e…2341ec` |
| `jetbrains-mono/JetBrainsMono-Variable.ttf` | JetBrains Mono 2.304 release, `fonts/variable/JetBrainsMono[wght].ttf` | `662a196d…cac016` |
| `jetbrains-mono/JetBrainsMono-Italic-Variable.ttf` | JetBrains Mono 2.304 release, `fonts/variable/JetBrainsMono-Italic[wght].ttf` | `f115aaa1…1063f2` |

The only change to the files is the removal of `[wght]` from their names.
To update a font, download the new release from the same source, replace the
file, and update this table.

## License

The crate code is licensed under Apache-2.0. Lucide SVGs use the ISC license except
for the upstream Feather-derived icons covered by MIT. See [LICENSE-LUCIDE](LICENSE-LUCIDE)
for full attribution. Work Sans and JetBrains Mono use the SIL Open Font License 1.1.
Apps that ship the fonts must include [fonts/work-sans/OFL.txt](fonts/work-sans/OFL.txt)
and [fonts/jetbrains-mono/OFL.txt](fonts/jetbrains-mono/OFL.txt).
