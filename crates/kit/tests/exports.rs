//! Checks the public paths in `sitka_gpui` under each feature set. If a re-export
//! moves or disappears, the corresponding `use` or type alias fails to compile.

#![allow(unused_imports, dead_code)]

/// `use sitka_gpui::*;` alone is GPUI, so a file needs nothing else for it.
mod glob_is_gpui {
    use sitka_gpui::*;

    type Element = Div;
    type Window_ = Window;
    type App_ = App;
    type Geometry = Size<Pixels>;

    actions!(exports, [Quit]);

    #[derive(Action, Clone, PartialEq)]
    struct DerivedAction;

    #[derive(Render)]
    struct DerivedRender;

    #[derive(IntoElement)]
    struct DerivedElement;

    impl RenderOnce for DerivedElement {
        fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
            div()
        }
    }

    fn build() -> impl IntoElement {
        div().child("hello").bg(red())
    }

    fn startup(cx: &mut App) {
        sitka_gpui::init(cx);
        let _ = sitka_gpui::application;
    }
}

/// Importing only the macro must not require a transitive crate named `gpui`.
mod selective_actions_import {
    use sitka_gpui::actions;

    actions!(exports, [SelectivelyImportedAction]);

    fn assert_action<T: sitka_gpui::Action>() {}

    fn action_is_from_the_facade() {
        assert_action::<SelectivelyImportedAction>();
    }
}

/// `sitka_gpui::gpui` is hidden but kept, for code that keeps `gpui::…` paths.
mod gpui_by_name {
    use sitka_gpui::*;

    type Through = gpui::Window;
    type Spelled = sitka_gpui::gpui::Window;
}

/// The layers that are always present.
mod always {
    type Base = sitka_gpui::base::Button;
    const _APPLICATION: fn() -> sitka_gpui::Application = sitka_gpui::application;
    const _PLATFORM_APPLICATION: fn() -> sitka_gpui::Application =
        sitka_gpui::platform::application;
    const _INIT: fn(&mut sitka_gpui::App) = sitka_gpui::init;
}

#[cfg(feature = "component")]
mod component {
    use sitka_gpui::component::button::*;
    use sitka_gpui::component::plot::{IntoPlot, Plot};
    use sitka_gpui::component::{ActiveTheme, Root, Size};
    use sitka_gpui::*;

    type Sizing = Size;

    #[derive(IntoPlot)]
    struct DerivedPlot;

    impl Plot for DerivedPlot {
        fn paint(&mut self, _: Bounds<Pixels>, _: &mut Window, _: &mut App) {}
    }

    fn theme(cx: &App) -> Hsla {
        cx.theme().background
    }

    fn button() -> Button {
        Button::new("ok").primary()
    }

    const _INIT: fn(&mut App) = sitka_gpui::component::init;
}

#[cfg(feature = "assets")]
mod assets {
    type Assets = sitka_gpui::assets::Assets;
}

/// The opt-in facade feature enables GPUI's feature-gated profiler API.
#[cfg(feature = "profiler")]
use sitka_gpui::profiler::WindowProfiler;
