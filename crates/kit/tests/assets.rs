use sitka_gpui::{AssetSource, IntoElement, ParentElement, assets::IconName};

sitka_gpui::assets::icon_assets!(AppAssets, [Search, Check]);

#[test]
fn assets_are_usable_through_kit_without_component() {
    let _ = sitka_gpui::div().child(IconName::Search).into_any_element();
    assert!(AppAssets.load(&IconName::Search.path()).unwrap().is_some());
    assert!(
        AppAssets
            .load(&IconName::Accessibility.path())
            .unwrap()
            .is_none()
    );
}

#[cfg(feature = "component")]
#[test]
fn component_accepts_shared_names_and_preserves_legacy_views() {
    use sitka_gpui::component::{Icon, IconNameExt};
    use sitka_gpui::component::{IconName as LegacyIconName, IconNamed};
    let _: fn(LegacyIconName, &mut sitka_gpui::App) -> sitka_gpui::Entity<Icon> =
        LegacyIconName::view;
    assert_eq!(LegacyIconName::Search.path(), "icons/search.svg");
    let _: sitka_gpui::AnyElement = LegacyIconName::Search.into();
    let shared: IconName = LegacyIconName::Search.into();
    assert_eq!(shared, IconName::Search);
    let _ = Icon::new(shared);
    let _ = Icon::new(IconName::Accessibility);
    let _ = Icon::new(LegacyIconName::Search);
    let _: fn(IconName, &mut sitka_gpui::App) -> sitka_gpui::Entity<Icon> = IconNameExt::view;
}

/// Checks the bundled fonts example from the docs. Font overrides survive a
/// switch to a theme that specifies no fonts. This includes every bundled
/// theme.
#[cfg(feature = "component")]
#[gpui::test]
fn the_documented_bundled_fonts_snippet_keeps_its_fonts(cx: &mut gpui::TestAppContext) {
    use sitka_gpui::assets::fonts;
    use sitka_gpui::component::{FontOverrides, Theme, ThemeConfig};
    cx.update(|cx| {
        sitka_gpui::init(cx);
        cx.text_system()
            .add_fonts(fonts::all())
            .expect("the bundled fonts are valid");
        // As font overrides, which every later theme switch keeps.
        Theme::update(cx, |theme| {
            theme.set_font_overrides(
                FontOverrides::new()
                    .with_font_family(fonts::WORK_SANS_FAMILY)
                    .with_mono_font_family(fonts::JETBRAINS_MONO_FAMILY),
            )
        });

        let dark = std::rc::Rc::new(
            serde_json::from_value::<ThemeConfig>(serde_json::json!({
                "name": "Plain Dark",
                "mode": "dark"
            }))
            .unwrap(),
        );
        Theme::update(cx, |theme| theme.apply_config(&dark));
        let theme = Theme::global(cx);
        assert_eq!(theme.font_family.as_ref(), fonts::WORK_SANS_FAMILY);
        assert_eq!(
            theme.mono_font_family.as_ref(),
            fonts::JETBRAINS_MONO_FAMILY
        );
    });
}
