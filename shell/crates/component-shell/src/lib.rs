//! JavaScript component bindings for [`gpui_shell`].
//!
//! Only this adapter should contain `gpui-component`-specific bindings. It
//! depends on `gpui-shell` and `gpui-component`. The runtime depends on
//! neither the adapter nor the component library, so it can run without a
//! component catalog.

mod shell;

/// Initializes the component library and the shell runtime.
///
/// Call this once at startup before running scripts that use this catalog.
/// Calling [`gpui_shell::init`] alone installs only the base layer.
///
/// The catalog registers `gpui_component::init` as its initializer. A host
/// with only the frozen registry, like the bundled command, gets the same
/// startup sequence through [`gpui_shell::init_with_components`].
pub fn init(cx: &mut gpui_shell::gpui::App) {
    gpui_component::init(cx);
    gpui_shell::init(cx);
}

/// Builds and freezes the catalog of components registered by this adapter.
pub fn components() -> Result<gpui_shell::FrozenComponentRegistry, gpui_shell::RegistryError> {
    let mut registry = gpui_shell::ComponentRegistry::new(
        gpui_shell::COMPONENT_REGISTRY_API_VERSION,
        gpui_shell::DEFAULT_COMPONENT_MODULE,
    )?
    .with_initializer(gpui_component::init)
    .with_window_opener(open_window_with_root);
    register(&mut registry)?;
    registry.freeze()
}

/// Creates an isolated shell runtime with this component catalog.
pub fn new_isolated_runtime() -> gpui_shell::anyhow::Result<std::rc::Rc<gpui_shell::ShellRuntime>> {
    gpui_shell::ShellRuntime::new_isolated_with_components(components()?)
}

/// Wraps the shell's `ShellRoot` in `gpui_component::Root`.
///
/// Dialogs, alert dialogs, sheets, and notifications look up their host with
/// `window.root::<Root>()` and panic if the window has a different root. The
/// adapter supplies `Root` because the runtime doesn't depend on the component
/// library. `ShellRoot` still renders its content and overlays inside it.
fn open_window_with_root(
    cx: &mut gpui_shell::gpui::App,
    options: gpui_shell::gpui::WindowOptions,
    build: &mut dyn FnMut(
        &mut gpui_shell::gpui::Window,
        &mut gpui_shell::gpui::App,
    ) -> gpui_shell::gpui::AnyView,
) -> gpui_shell::anyhow::Result<gpui_shell::gpui::AnyWindowHandle> {
    use gpui_shell::gpui::AppContext as _;

    let handle = cx.open_window(options, |window, cx| {
        let inner = build(window, cx);
        cx.new(|cx| gpui_component::Root::new(inner, window, cx))
    })?;
    Ok(handle.into())
}

/// Adds this adapter's descriptors to the catalog.
fn register(registry: &mut gpui_shell::ComponentRegistry) -> Result<(), gpui_shell::RegistryError> {
    shell::register(registry)
}

#[cfg(test)]
mod tests {
    use gpui_shell::{ArgumentSchema, COMPONENT_REGISTRY_API_VERSION, ComponentRegistry};

    #[test]
    fn the_runtime_does_not_depend_on_the_component_library() {
        let manifest = include_str!("../../shell/Cargo.toml");
        let dependencies = manifest
            .split_once("[dependencies]")
            .expect("dependencies table")
            .1
            .split_once("[dev-dependencies]")
            .expect("dev-dependencies table")
            .0;

        assert!(
            !dependencies.contains("gpui-component"),
            "`gpui-shell` must stay free of the concrete component catalog; \
             the adapter depends on both, not the runtime on one"
        );
    }

    /// Use the catalog to open the window. Supplying our own `Root` would hide
    /// a missing wrapper in the adapter.
    #[gpui::test]
    fn the_catalog_opens_a_window_its_overlays_can_find(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;

        let components = crate::components().unwrap();
        let open = components
            .window_opener()
            .expect("a catalog whose overlays require a window root must open the window");

        cx.update(crate::init);
        let handle = cx
            .update(|cx| {
                let options = gpui::WindowOptions {
                    show: false,
                    ..Default::default()
                };
                open(cx, options, &mut |_window, cx| cx.new(|_| Blank).into())
            })
            .expect("the catalog must open a window");

        let found = handle
            .update(cx, |_, window, _| {
                window.root::<gpui_component::Root>().is_some()
            })
            .expect("the window must be live");
        assert!(
            found,
            "the window is not rooted at gpui_component::Root, so every overlay would panic"
        );
    }

    /// A dialog can be open but invisible if the window never draws the dialog
    /// layer. Check both the state and the rendered bounds.
    #[gpui::test]
    fn a_dialog_opened_through_the_catalog_window_is_drawn(cx: &mut gpui::TestAppContext) {
        use gpui::AppContext as _;
        use gpui_component::WindowExt as _;

        let components = crate::components().unwrap();
        let open = components.window_opener().unwrap();

        cx.update(crate::init);
        let handle = cx
            .update(|cx| {
                let options = gpui::WindowOptions {
                    show: false,
                    ..Default::default()
                };
                open(cx, options, &mut |_window, cx| cx.new(|_| Blank).into())
            })
            .unwrap();

        handle
            .update(cx, |_, window, cx| {
                assert!(!window.has_active_dialog(cx), "nothing is open yet");
                window.open_dialog(cx, |dialog, _, _| dialog.title("Project details"));
                assert!(
                    window.has_active_dialog(cx),
                    "the dialog must reach a host that can hold it"
                );
            })
            .unwrap();

        // `WindowState` mounts the dialog layer separately from the
        // application content.
        let mut visual = gpui::VisualTestContext::from_window(handle, cx);
        visual.run_until_parked();
        visual.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            visual.debug_bounds("dialog-layer").is_some(),
            "the window root must render the dialog layer, or the dialog never appears"
        );
    }

    struct Blank;

    impl gpui::Render for Blank {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }

    #[gpui::test]
    fn init_installs_the_component_catalog_globals(cx: &mut gpui::TestAppContext) {
        cx.update(crate::init);

        cx.read(|cx| assert!(cx.has_global::<gpui_component::Theme>()));
    }

    /// The CLI uses [`crate::components`] without calling [`crate::init`]. The
    /// catalog initializer must install the theme before the first render or
    /// the application panics.
    #[gpui::test]
    fn the_frozen_catalog_carries_its_own_startup(cx: &mut gpui::TestAppContext) {
        let components = crate::components().unwrap();
        assert!(components.initializer().is_some());

        cx.update(|cx| gpui_shell::init_with_components(cx, &components));

        cx.read(|cx| assert!(cx.has_global::<gpui_component::Theme>()));
    }

    #[test]
    fn register_exposes_the_first_leaf_component_batch_in_stable_order() {
        let mut registry = ComponentRegistry::new(
            COMPONENT_REGISTRY_API_VERSION,
            gpui_shell::DEFAULT_COMPONENT_MODULE,
        )
        .unwrap();

        crate::register(&mut registry).unwrap();

        let frozen = registry.freeze().unwrap();
        let descriptors = frozen.descriptors().collect::<Vec<_>>();
        assert_eq!(
            descriptors
                .iter()
                .take(3)
                .map(|descriptor| descriptor.name())
                .collect::<Vec<_>>(),
            ["Spinner", "Separator", "Skeleton"]
        );
        assert_eq!(
            descriptors
                .iter()
                .take(3)
                .flat_map(|descriptor| {
                    descriptor
                        .constructors()
                        .iter()
                        .map(|constructor| constructor.export())
                })
                .collect::<Vec<_>>(),
            [
                "Spinner",
                "Separator",
                "VerticalSeparator",
                "DashedSeparator",
                "VerticalDashedSeparator",
                "Skeleton",
            ]
        );
        let undocumented = descriptors
            .iter()
            .filter(|descriptor| descriptor.documentation().is_none())
            .map(|descriptor| descriptor.name())
            .collect::<Vec<_>>();
        assert!(
            undocumented.is_empty(),
            "every registered component needs documentation: {undocumented:?}"
        );
    }

    #[test]
    fn adapter_runtime_owns_the_registered_component_catalog() {
        let runtime = crate::new_isolated_runtime().unwrap();

        let declarations = runtime.type_declarations();
        assert!(declarations.contains("export const Spinner: { new(): SpinnerElement };"));
        assert!(declarations.contains("export const Skeleton: { new(): SkeletonElement };"));
    }

    #[test]
    fn leaf_descriptors_publish_only_closed_honest_method_schemas() {
        let mut registry = ComponentRegistry::new(
            COMPONENT_REGISTRY_API_VERSION,
            gpui_shell::DEFAULT_COMPONENT_MODULE,
        )
        .unwrap();
        crate::register(&mut registry).unwrap();
        let frozen = registry.freeze().unwrap();

        let spinner = frozen
            .descriptors()
            .find(|item| item.name() == "Spinner")
            .unwrap();
        assert_eq!(
            spinner
                .methods()
                .iter()
                .map(|method| (method.name(), method.arguments()))
                .collect::<Vec<_>>(),
            [
                (
                    "size",
                    [gpui_shell::ArgumentDescriptor::new(
                        "size",
                        ArgumentSchema::Enum(&["xsmall", "small", "medium", "large"]),
                    )]
                    .as_slice(),
                ),
                (
                    "icon",
                    [gpui_shell::ArgumentDescriptor::new(
                        "icon",
                        ArgumentSchema::Enum(&["loader", "loader_circle"]),
                    )]
                    .as_slice(),
                ),
                (
                    "color",
                    [gpui_shell::ArgumentDescriptor::new(
                        "color",
                        ArgumentSchema::String
                    )]
                    .as_slice(),
                ),
                (
                    "ease",
                    [gpui_shell::ArgumentDescriptor::new(
                        "ease",
                        ArgumentSchema::Enum(&["linear", "ease_in_out", "ease_out_quint"]),
                    )]
                    .as_slice(),
                ),
            ]
        );

        let separator = frozen
            .descriptors()
            .find(|item| item.name() == "Separator")
            .unwrap();
        assert_eq!(
            separator
                .methods()
                .iter()
                .map(|method| method.name())
                .collect::<Vec<_>>(),
            ["label", "color", "dashed"]
        );

        let skeleton = frozen
            .descriptors()
            .find(|item| item.name() == "Skeleton")
            .unwrap();
        assert_eq!(
            skeleton
                .methods()
                .iter()
                .map(|method| method.name())
                .collect::<Vec<_>>(),
            ["secondary"]
        );
        let undocumented = frozen
            .descriptors()
            .flat_map(|descriptor| {
                descriptor
                    .methods()
                    .iter()
                    .filter(|method| method.documentation().is_none())
                    .map(move |method| format!("{}.{}", descriptor.name(), method.name()))
            })
            .collect::<Vec<_>>();
        assert!(
            undocumented.is_empty(),
            "every generated TypeScript method needs documentation: {undocumented:?}"
        );
    }

    #[test]
    fn descriptor_vocabulary_uses_snake_case_everywhere() {
        let frozen = crate::components().unwrap();
        let mut non_snake_case = Vec::new();

        for descriptor in frozen.descriptors() {
            for constructor in descriptor.constructors() {
                for argument in constructor.arguments() {
                    if argument.name().chars().any(char::is_uppercase) {
                        non_snake_case.push(format!(
                            "{} constructor argument `{}`",
                            descriptor.name(),
                            argument.name()
                        ));
                    }
                }
            }
            for method in descriptor.methods() {
                if method.name().chars().any(char::is_uppercase) {
                    non_snake_case.push(format!("{}.{}", descriptor.name(), method.name()));
                }
                for argument in method.arguments() {
                    if argument.name().chars().any(char::is_uppercase) {
                        non_snake_case.push(format!(
                            "{}.{} argument `{}`",
                            descriptor.name(),
                            method.name(),
                            argument.name()
                        ));
                    }
                }
            }
        }

        assert!(
            non_snake_case.is_empty(),
            "descriptor vocabulary must follow gpui-component snake_case: {non_snake_case:?}"
        );
    }

    #[test]
    fn main_chat_components_are_registered() {
        let frozen = crate::components().unwrap();
        let names = frozen
            .descriptors()
            .map(|descriptor| descriptor.name())
            .collect::<std::collections::BTreeSet<_>>();

        for expected in [
            "Attachment",
            "Bubble",
            "Marker",
            "Message",
            "MessageScroller",
            "ShimmerText",
        ] {
            assert!(names.contains(expected), "missing `{expected}` descriptor");
        }
    }

    #[test]
    fn runtime_typings_include_leaf_exports_and_methods() {
        let mut registry = ComponentRegistry::new(
            COMPONENT_REGISTRY_API_VERSION,
            gpui_shell::DEFAULT_COMPONENT_MODULE,
        )
        .unwrap();
        crate::register(&mut registry).unwrap();
        let runtime =
            gpui_shell::ShellRuntime::new_isolated_with_components(registry.freeze().unwrap())
                .unwrap();

        let declarations = runtime.type_declarations();
        for expected in [
            "export const Spinner: { new(): SpinnerElement };",
            "size(size: \"xsmall\" | \"small\" | \"medium\" | \"large\"): SpinnerElement;",
            "export const VerticalDashedSeparator: { new(): SeparatorElement };",
            "label(label: string): SeparatorElement;",
            "secondary(): SkeletonElement;",
        ] {
            assert!(declarations.contains(expected), "missing `{expected}`");
        }
    }
}
