# Icon assets in Sitka applications

An `IconName` identifies an SVG path. Register an `AssetSource` that can load that
path. Using an `IconName` or depending on `sitka-gpui-assets` alone doesn't make
the full SVG catalog available at run time.

Add `sitka-gpui` to your app. Its default features include `sitka-gpui-assets`
and GPUI Component:

```toml
[dependencies]
sitka-gpui = "0.10"
```

Choose the source that matches the icons the application uses:

| Need | Register on native desktop | Result |
| --- | --- | --- |
| Built-in component icons | `sitka_gpui::assets::Assets` | Embeds the 101 default component SVGs. |
| A few additional catalog icons | A composite of `icon_assets!` output and `Assets` | Embeds the selected extras and keeps component icons. |
| The complete catalog | `sitka_gpui::assets::AllAssets` | Embeds all catalog SVGs. |
| Your own SVG files | An application `AssetSource` | Loads your paths. Combine with `Assets` for built-in component icons. |

For the default icons, register the source before opening windows:

```rust
let app = sitka_gpui::application().with_assets(sitka_gpui::assets::Assets);
```

For selected extra catalog icons, `icon_assets!` creates a separate source. It
does not change the registered source automatically:

```rust
use sitka_gpui::assets::icon_assets;

icon_assets!(ExtraIcons, [Accessibility, AlarmClock]);
```

Register a composite source that checks `ExtraIcons` before `Assets`. Order matters
because the default native source returns an error for unknown paths. See the
[extra-assets example] for the composite `AssetSource`.

This example's [`main.rs`](src/main.rs) loads and draws custom SVG files. Their
filenames don't create `IconName` variants. Pass the asset keys to `Icon::path`.

On WebAssembly, built-in `Assets` and `AllAssets` use an endpoint and load icons
on demand. The assets crate's [README](../../crates/assets/README.md#explicit-complete-bundle)
says where to deploy them.

[extra-assets example]: ../../crates/assets/examples/extra_assets.rs
