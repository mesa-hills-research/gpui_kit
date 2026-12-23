//! Compatibility facade for rich text now owned by `gpui-base`.

mod compat;
mod frontmatter;
mod selection_menu;
mod style;

pub use compat::{
    Text, TextView, TextViewLayoutState, TextViewPlugin, TextViewPrepaintState, html, markdown,
};
pub use frontmatter::FrontmatterPlugin;
pub use gpui_base::text::{
    CodeBlock, CodeBlockHighlights, InlineElement, InlineRenderContext, MarkdownBlockParserFn,
    MarkdownBlockRenderFn, MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
    RangeHighlight, RangeHighlightError, RenderedText, SelectionFormat, TableData, TextBlock,
    TextBlockContent, TextBlockId, TextViewMotion, TextViewState, markdown_ast,
};
pub(crate) use selection_menu::init;
pub use selection_menu::{TextSelectionMenu, TextSelectionMenuTarget};
pub use style::TextViewStyle;

#[cfg(feature = "tree-sitter")]
use std::cell::RefCell;

use gpui::{AppContext as _, Styled as _, px};

#[cfg(feature = "tree-sitter")]
use crate::highlighter::LanguageRegistry;

#[cfg(all(test, feature = "tree-sitter"))]
mod code_block_perf;
#[cfg(test)]
mod window_selection;

/// Derives the Base rich-text style installed by the component theme adapter.
pub(crate) fn base_text_view_style(theme: &crate::Theme) -> gpui_base::TextViewStyle {
    let radius = theme.semantic_tokens().radius.md;
    let mut table = gpui::StyleRefinement::default();
    table.corner_radii.top_left = Some(radius.into());
    table.corner_radii.top_right = Some(radius.into());
    table.corner_radii.bottom_left = Some(radius.into());
    table.corner_radii.bottom_right = Some(radius.into());
    let mut code_block = gpui::StyleRefinement::default();
    code_block.corner_radii = table.corner_radii.clone();
    let table_head = gpui::StyleRefinement::default()
        .bg(theme.table_head)
        .text_color(theme.table_head_foreground);

    gpui_base::TextViewStyle::default()
        .with_foreground(theme.foreground)
        .with_muted_foreground(theme.muted_foreground)
        .with_link(theme.link)
        .with_selection(theme.selection)
        .with_code_background(theme.editor_background())
        .with_code_border(theme.border)
        .with_border(theme.border)
        .with_code_block(code_block)
        .with_table(table)
        .with_table_head(table_head)
        .with_inline_code(gpui::HighlightStyle {
            background_color: Some(theme.accent),
            ..Default::default()
        })
        .with_dark(theme.is_dark())
}

/// An address wraps at this width.
const MAX_LINK_TOOLTIP: gpui::Pixels = px(400.);

pub(crate) fn install_text_view_defaults(theme: &crate::Theme, cx: &mut gpui::App) {
    // Component's Root sets the theme foreground, so every container that
    // sets its own text color is one a text view should follow.
    let defaults = gpui_base::TextViewDefaults::new()
        .with_style(base_text_view_style(theme))
        .with_inherit_text_color(true)
        // The application's own choice, which a change of the theme keeps.
        .with_remote_images(gpui_base::TextViewDefaults::global(cx).remote_images())
        .with_link_tooltip(
            crate::root::WindowState::tooltip_overlay,
            |target, _, cx| {
                cx.new(|_| crate::tooltip::Tooltip::new(target).max_w(MAX_LINK_TOOLTIP))
            },
        );

    #[cfg(feature = "tree-sitter")]
    let defaults = defaults.with_shared_code_block_highlighter(component_code_block_highlighter(
        theme.highlight_theme.clone(),
        crate::highlighter::language_ready_waiter(cx),
    ));

    defaults.install(cx);
}

/// The code block highlighter for `highlight_theme`.
///
/// Each block's highlighting is kept and extended as the block streams in
/// (see `highlighter::code_block`). With a `waiter`, languages are compiled
/// off the calling thread and `waiter` is told when one is ready.
#[cfg(feature = "tree-sitter")]
pub(crate) fn component_code_block_highlighter(
    highlight_theme: std::sync::Arc<crate::highlighter::HighlightTheme>,
    waiter: Option<crate::highlighter::Waiter>,
) -> impl Fn(&gpui_base::text::CodeBlock) -> gpui_base::text::CodeBlockHighlights + Send + Sync + 'static
{
    move |block| {
        let Some(lang) = block.lang() else {
            return Default::default();
        };
        crate::highlighter::highlight_code_block(
            lang.as_ref(),
            &block.code(),
            block.is_complete(),
            &highlight_theme,
            waiter.as_ref(),
        )
    }
}

/// The type [`shared_code_block_highlighter`] returns.
#[cfg(feature = "tree-sitter")]
pub(crate) type SharedCodeBlockHighlighter =
    dyn Fn(&gpui_base::text::CodeBlock) -> gpui_base::text::CodeBlockHighlights + Send + Sync;

/// The [`component_code_block_highlighter`] for `highlight_theme`, built once
/// and handed out again for the same theme.
///
/// A code block reuses highlights only with the same highlighter `Arc`. A text
/// view with a custom theme runs layout every frame. Creating a new highlighter
/// each time would make tree-sitter reparse every code block. Keep only the
/// most recent few entries because each keeps its theme alive.
///
/// Include the [`LanguageRegistry`] generation in the cache key. Registering a
/// language invalidates the entries so the next frame gets a new highlighter,
/// even for blocks drawn before that language was available. Finishing a
/// background compilation also invalidates the entries.
#[cfg(feature = "tree-sitter")]
pub(crate) fn shared_code_block_highlighter(
    highlight_theme: &std::sync::Arc<crate::highlighter::HighlightTheme>,
    cx: &gpui::App,
) -> std::sync::Arc<SharedCodeBlockHighlighter> {
    shared_code_block_highlighter_at(
        highlight_theme,
        (
            LanguageRegistry::singleton().generation(),
            crate::highlighter::ready_generation(),
        ),
        crate::highlighter::language_ready_waiter(cx),
    )
}

/// [`shared_code_block_highlighter`] at an explicit registry and readiness
/// `generation`.
#[cfg(feature = "tree-sitter")]
fn shared_code_block_highlighter_at(
    highlight_theme: &std::sync::Arc<crate::highlighter::HighlightTheme>,
    generation: (u64, u64),
    waiter: Option<crate::highlighter::Waiter>,
) -> std::sync::Arc<SharedCodeBlockHighlighter> {
    use std::sync::Arc;

    use crate::highlighter::HighlightTheme;

    /// The generations the entries were built at, and the entries.
    type SharedHighlighters = (
        (u64, u64),
        Vec<(Arc<HighlightTheme>, Arc<SharedCodeBlockHighlighter>)>,
    );

    const CAPACITY: usize = 4;
    thread_local! {
        static SHARED: RefCell<SharedHighlighters> = const { RefCell::new(((0, 0), Vec::new())) };
    }

    SHARED.with(|cache| {
        let (cached_generation, shared) = &mut *cache.borrow_mut();
        if *cached_generation != generation {
            *cached_generation = generation;
            shared.clear();
        }
        if let Some((_, highlighter)) = shared
            .iter()
            .find(|(theme, _)| Arc::ptr_eq(theme, highlight_theme))
        {
            return highlighter.clone();
        }

        let highlighter: Arc<SharedCodeBlockHighlighter> = Arc::new(
            component_code_block_highlighter(highlight_theme.clone(), waiter),
        );
        if shared.len() == CAPACITY {
            shared.remove(0);
        }
        shared.push((highlight_theme.clone(), highlighter.clone()));
        highlighter
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{StyleRefinement, Styled as _, px};

    use crate::Theme;

    /// The component highlighter is the only place that still knows about
    /// `LanguageRegistry` and `HighlightTheme`, so these two cases follow it
    /// here from the code block it used to live in.
    #[cfg(feature = "tree-sitter")]
    mod code_block_highlighter {
        use std::ops::Range;

        use gpui::{HighlightStyle, Hsla, SharedString};
        use gpui_base::text::CodeBlock;

        use crate::highlighter::{HighlightTheme, LanguageConfig, LanguageRegistry};

        fn register_json(lang: &SharedString) {
            LanguageRegistry::singleton().register(
                lang.as_ref(),
                &LanguageConfig::new(
                    lang.clone(),
                    tree_sitter_json::LANGUAGE.into(),
                    vec![],
                    "(number) @number",
                    "",
                    "",
                ),
            );
        }

        fn color_at(
            styles: &[(Range<usize>, HighlightStyle)],
            range: Range<usize>,
        ) -> Option<Hsla> {
            styles
                .iter()
                .find(|(span, _)| span.start <= range.start && span.end >= range.end)
                .and_then(|(_, style)| style.color)
        }

        #[test]
        fn registering_a_language_refreshes_the_cached_highlighter() {
            let lang = SharedString::from("json-cache-test");
            let code = SharedString::from(r#"{"value": 42}"#);
            let number = code.find("42").unwrap()..code.find("42").unwrap() + 2;
            let highlighter = super::super::component_code_block_highlighter(
                HighlightTheme::default_light(),
                None,
            );

            // The first call caches a plain-text highlighter for the unknown
            // language. Registering the language must invalidate that entry.
            let block = CodeBlock::from_code(code.clone(), Some(lang.clone()));
            assert_eq!(color_at(&highlighter(&block), number.clone()), None);

            register_json(&lang);

            let block = CodeBlock::from_code(code, Some(lang));
            assert!(
                color_at(&highlighter(&block), number).is_some(),
                "a newly registered language must reach the cached highlighter"
            );
        }

        #[test]
        fn styles_follow_the_highlight_theme_they_were_built_with() {
            let lang = SharedString::from("json-theme-test");
            register_json(&lang);
            let code = SharedString::from(r#"{"value": 42}"#);
            let number = code.find("42").unwrap()..code.find("42").unwrap() + 2;

            let light = HighlightTheme::default_light();
            let dark = HighlightTheme::default_dark();
            let light_number = light.style("number").and_then(|style| style.color);
            let dark_number = dark.style("number").and_then(|style| style.color);
            assert_ne!(
                light_number, dark_number,
                "the default themes must use different number colors"
            );

            let block = CodeBlock::from_code(code, Some(lang));
            let light_styles = super::super::component_code_block_highlighter(light, None)(&block);
            let dark_styles = super::super::component_code_block_highlighter(dark, None)(&block);

            assert_eq!(color_at(&light_styles, number.clone()), light_number);
            assert_eq!(
                color_at(&dark_styles, number),
                dark_number,
                "a theme change must not reuse syntax styles from the previous theme"
            );
        }

        #[test]
        fn shared_highlighter_is_reused_for_the_same_theme() {
            // An explicit generation, so registrations by tests running in
            // parallel cannot drop the entries between calls.
            const GENERATION: (u64, u64) = (u64::MAX, 0);
            let light = HighlightTheme::default_light();
            let dark = HighlightTheme::default_dark();

            let first = super::super::shared_code_block_highlighter_at(&light, GENERATION, None);
            let again = super::super::shared_code_block_highlighter_at(&light, GENERATION, None);
            let other = super::super::shared_code_block_highlighter_at(&dark, GENERATION, None);

            // Code blocks keep their highlights only while the highlighter is
            // the same `Arc`.
            assert!(std::sync::Arc::ptr_eq(&first, &again));
            assert!(!std::sync::Arc::ptr_eq(&first, &other));
        }

        #[test]
        fn registering_a_language_replaces_the_shared_highlighter() {
            let light = HighlightTheme::default_light();

            let before =
                super::super::shared_code_block_highlighter_at(&light, (u64::MAX - 1, 0), None);
            let after =
                super::super::shared_code_block_highlighter_at(&light, (u64::MAX - 2, 0), None);

            // A new `Arc` makes code blocks painted before the registration
            // highlight again.
            assert!(!std::sync::Arc::ptr_eq(&before, &after));
        }
    }

    #[test]
    fn component_theme_adapter_maps_text_colors_without_highlighting() {
        let theme = Theme::default();
        let style = super::base_text_view_style(&theme);

        assert_eq!(style.foreground(), theme.foreground);
        assert_eq!(style.muted_foreground(), theme.muted_foreground);
        assert_eq!(style.link(), theme.link);
        assert_eq!(style.selection(), theme.selection);
        assert_eq!(style.code_background(), theme.editor_background());
        assert_eq!(style.code_border(), Some(theme.border));
        assert_eq!(style.inline_code().background_color, Some(theme.accent));
        let radius = theme.semantic_tokens().radius.md;
        assert_eq!(style.table().corner_radii.top_left, Some(radius.into()));
        assert_eq!(style.table().corner_radii.top_right, Some(radius.into()));
        assert_eq!(style.table().corner_radii.bottom_left, Some(radius.into()));
        assert_eq!(style.table().corner_radii.bottom_right, Some(radius.into()));
    }

    #[test]
    fn component_code_block_background_tracks_the_editor_surface() {
        for mode in [crate::ThemeMode::Light, crate::ThemeMode::Dark] {
            let mut theme = Theme::default();
            theme.mode = mode;
            let editor_background = gpui::rgb(0x123456).into();
            std::sync::Arc::make_mut(&mut theme.highlight_theme)
                .style
                .editor_background = Some(editor_background);
            assert_eq!(
                super::base_text_view_style(&theme).code_background(),
                editor_background
            );

            std::sync::Arc::make_mut(&mut theme.highlight_theme)
                .style
                .editor_background = None;
            assert_eq!(
                super::base_text_view_style(&theme).code_background(),
                theme.input_background()
            );
        }
    }

    #[test]
    fn component_text_view_table_respects_square_base_radius_token() {
        let mut theme = Theme::default();
        theme.radius = gpui::px(0.);

        let style = super::base_text_view_style(&theme);
        let square = Some(gpui::px(0.).into());
        assert_eq!(style.table().corner_radii.top_left, square);
        assert_eq!(style.table().corner_radii.top_right, square);
        assert_eq!(style.table().corner_radii.bottom_left, square);
        assert_eq!(style.table().corner_radii.bottom_right, square);
    }

    #[cfg(feature = "tree-sitter")]
    #[gpui::test]
    fn component_initialization_installs_default_code_highlighting(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);

        cx.update(|cx| {
            assert!(gpui_base::TextViewDefaults::global(cx).has_code_block_highlighter());
        });
    }

    /// The kit installs its defaults again for each theme.
    #[gpui::test]
    fn a_new_theme_keeps_the_applications_choice_about_images(cx: &mut gpui::TestAppContext) {
        use gpui_base::TextViewDefaults;

        cx.update(|cx| {
            crate::init(cx);
            assert!(!TextViewDefaults::global(cx).remote_images());
            TextViewDefaults::global(cx)
                .with_remote_images(true)
                .install(cx);
            Theme::change(crate::theme::ThemeMode::Dark, None, cx);
            assert!(TextViewDefaults::global(cx).remote_images());
        });
    }

    #[test]
    fn legacy_text_paths_reexport_base_implementation() {
        let mut style = super::TextViewStyle::default();
        style.highlight_theme = crate::highlighter::HighlightTheme::default_dark();

        let _: super::TextView = super::markdown("# compatible")
            .style(style)
            .selectable(true)
            .scrollable(true);
    }

    #[test]
    fn legacy_text_view_keeps_element_associated_types() {
        fn assert_element_types<T>()
        where
            T: gpui::Element<
                    RequestLayoutState = super::TextViewLayoutState,
                    PrepaintState = super::TextViewPrepaintState,
                >,
        {
        }

        assert_element_types::<super::TextView>();
    }

    #[test]
    fn legacy_default_style_keeps_active_component_theme_colors() {
        let mut theme = Theme::default();
        theme.foreground = gpui::rgb(0xf4f4f5).into();
        theme.link = gpui::rgb(0x38bdf8).into();
        theme.selection = gpui::rgba(0x2563eb66).into();

        let style = super::compat::resolve_component_style(&theme, super::TextViewStyle::default());

        assert_eq!(style.foreground(), theme.foreground);
        assert_eq!(style.link(), theme.link);
        assert_eq!(style.selection(), theme.selection);
    }

    #[test]
    fn legacy_table_refinement_keeps_component_radius() {
        let theme = Theme::default();
        let mut table = gpui::StyleRefinement::default();
        table.overflow.x = Some(gpui::Overflow::Scroll);

        let style = super::compat::resolve_component_style(
            &theme,
            super::TextViewStyle::default().table(table),
        );

        let radius = Some(theme.semantic_tokens().radius.md.into());
        assert_eq!(style.table().corner_radii.top_left, radius);
        assert_eq!(style.table().corner_radii.top_right, radius);
        assert_eq!(style.table().corner_radii.bottom_left, radius);
        assert_eq!(style.table().corner_radii.bottom_right, radius);
        assert_eq!(style.table().overflow.x, Some(gpui::Overflow::Scroll));
    }

    #[test]
    fn legacy_partial_styles_refine_component_theme_defaults() {
        let theme = Theme::default();
        let mut table_head = gpui::StyleRefinement::default();
        table_head.text.font_weight = Some(gpui::FontWeight::BOLD);
        let inline_code = gpui::HighlightStyle {
            font_style: Some(gpui::FontStyle::Italic),
            ..Default::default()
        };

        let style = super::compat::resolve_component_style(
            &theme,
            super::TextViewStyle::default()
                .table_head(table_head)
                .inline_code(inline_code),
        );

        assert_eq!(style.table_head().background, Some(theme.table_head.into()));
        assert_eq!(
            style.table_head().text.color,
            Some(theme.table_head_foreground)
        );
        assert_eq!(
            style.table_head().text.font_weight,
            Some(gpui::FontWeight::BOLD)
        );
        assert_eq!(style.inline_code().background_color, Some(theme.accent));
        assert_eq!(
            style.inline_code().font_style,
            Some(gpui::FontStyle::Italic)
        );
    }

    #[test]
    fn legacy_heading_configuration_maps_to_base_heading_refinements() {
        let theme = Theme::default();
        let mut legacy = super::TextViewStyle::default();
        legacy.heading_base_font_size = px(10.);
        legacy.heading_font_size = Some(Arc::new(|level, base| base * level as f32));

        let style = super::compat::resolve_component_style(&theme, legacy);

        assert_eq!(
            style.heading(2),
            StyleRefinement::default().text_size(px(20.))
        );
    }
}
