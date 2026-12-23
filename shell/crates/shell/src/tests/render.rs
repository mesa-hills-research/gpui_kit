//! End-to-end tests for the script render protocol.
//!
//! The element description is plain data, so tests can inspect the result of
//! method dispatch in QuickJS and the spec arena without painting a frame.
//! Tests that need layout, focus, or input also draw the view in a window.

use crate::{
    HostModule, HostValue, ScriptView, ShellRuntime, capability::Capabilities, policy::Policy,
};
use gpui::{
    AppContext as _, IntoElement as _, Modifiers, ParentElement as _, TestAppContext,
    VisualTestContext, point, px,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

const COUNTER: &str = r#"
import { div, View } from "sitka-gpui";
import { v_flex, Button } from "gpui-base";

export default class Counter extends View {
  init() {
    this.count = 0;
  }

  render(cx) {
    return v_flex()
      .size_full()
      .items_center()
      .gap_2()
      .p(16)
      .bg(`#ffffff`)
      .child(div().text_color(`#111111`).child(`Count: ${this.count}`))
      .child(
        Button.new("increment")
          .px(12)
          .py(6)
          .rounded(6)
          .bg(`#2563eb`)
          .on_click((event, cx) => {
            this.count += 1;
            cx.notify();
          })
          .child(div().text_color(`#ffffff`).child("Increment")),
      );
  }
}
"#;

/// The entry name for diagnostics.
const ENTRY: &str = "counter.js";

#[gpui::test]
fn component_is_imported_by_name_and_receives_an_explicit_id(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let received = Rc::new(RefCell::new(None));
    let received_by_builder = received.clone();
    let module = HostModule::new("mail").component("Body", move |mut args, _, _| {
        *received_by_builder.borrow_mut() = Some((
            args.id().to_owned(),
            args.props().clone(),
            args.children().len(),
        ));
        gpui::div()
            .children(args.take_children())
            .into_any_element()
    });
    crate::policy::set_default(
        Policy::new()
            .with_host_module(module)
            .expect("component module"),
    );

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { Body } from "mail";

export default class HostBody extends View {
  render() {
    return Body.new("message-body", { html: "<strong>Hello</strong>", zoom: 1.25 })
      .child(div().child("fallback"));
  }
}

"#;
    let view_type = runtime.load_source("host-body.js", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");
    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("render");

    assert!(
        tree.contains("module_component mail.Body \"message-body\""),
        "{tree}"
    );
    assert!(tree.contains("html"), "props missing from dump: {tree}");
    assert!(tree.contains("text \"fallback\""), "child missing: {tree}");
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
    assert_eq!(
        received.borrow().as_ref().map(|(_, _, children)| *children),
        Some(1),
        "the host owns the materialized children",
    );
    assert_eq!(
        received.borrow().as_ref().map(|(id, _, _)| id.as_str()),
        Some("message-body"),
    );
    assert_eq!(
        received
            .borrow()
            .as_ref()
            .and_then(|(_, props, _)| props.get("zoom"))
            .and_then(HostValue::as_number),
        Some(1.25),
    );
    crate::policy::set_default(Policy::new());
}

#[gpui::test]
fn component_requires_an_explicit_string_id(cx: &mut TestAppContext) {
    crate::policy::set_default(
        Policy::new()
            .with_host_module(
                HostModule::new("mail").component("Body", |_, _, _| gpui::div().into_any_element()),
            )
            .expect("component module"),
    );

    for (name, expression) in [
        ("missing-component-id.js", "Body.new()"),
        ("numeric-component-id.js", "Body.new(42, {})"),
    ] {
        let source = format!(
            r#"
import {{ View }} from "sitka-gpui";
import {{ Body }} from "mail";
export default class InvalidBody extends View {{
  render() {{ return {expression}; }}
}}
"#,
        );
        let message = render_error(cx, name, &source);
        assert!(
            message.contains("non-empty string id"),
            "unexpected error for {expression}: {message}"
        );
    }

    crate::policy::set_default(Policy::new());
}

#[gpui::test]
fn revoking_a_component_module_releases_its_builder_while_the_view_lives(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let retained = Rc::new(());
    let captured = retained.clone();
    crate::policy::set_default(
        Policy::new()
            .with_host_module(
                HostModule::new("extension").component("Leaf", move |_, _, _| {
                    let _keep_alive = &captured;
                    gpui::div().into_any_element()
                }),
            )
            .expect("component module"),
    );

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let view_type = runtime
        .load_source(
            "extension.js",
            r#"
import { View } from "sitka-gpui";
import { Leaf } from "extension";
export default class Extension extends View {
  render() { return Leaf.new("leaf", {}); }
}
"#,
        )
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let view = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate");
    draw(&mut context, &view);
    assert_eq!(Rc::strong_count(&retained), 2);

    crate::clear_exported_modules();
    assert_eq!(
        Rc::strong_count(&retained),
        1,
        "a live snapshot must not retain a revoked component factory"
    );
    drop(view);
    crate::policy::set_default(Policy::new());
}

#[gpui::test]
fn text_view_records_format_content_and_behavior(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View } from "sitka-gpui";
import { TextView } from "gpui-base";
export default class RichText extends View {
  render() {
    return TextView.html("message", "<p>Hello <strong>world</strong></p>")
      .selectable(true)
      .scrollable(false)
      .on_link_click((_url, _cx) => {});
  }
}
"#;
    let view_type = runtime.load_source("rich-text.js", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");
    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("render");
    assert!(tree.contains("TextView html \"message\""), "{tree}");
    assert!(tree.contains("<strong>world</strong>"), "{tree}");
    assert!(tree.contains(":selectable"), "{tree}");
    assert!(tree.contains(":on_link_click(fn)"), "{tree}");
}

fn mount_text_view_link(
    cx: &mut TestAppContext,
    source: &str,
) -> (gpui::Entity<ScriptView>, VisualTestContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let view_type = runtime
        .load_source("text-view-link.js", source)
        .expect("load");
    let window = cx.add_window(move |window, cx| {
        let view = runtime
            .instantiate_view_with_policy(&view_type, Rc::new(Policy::new()), window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("root")
        .read_with(&context, |root, _| root.0.clone());
    (view, context)
}

#[gpui::test]
fn text_view_default_links_follow_shell_url_rules(cx: &mut TestAppContext) {
    use gpui::MouseButton;

    for format in ["markdown", "html"] {
        for (url, allowed) in [
            ("file:///tmp/text-view-link", false),
            ("test:example", false),
            ("/docs", false),
            ("https://", false),
            ("http://example.com/docs", true),
            ("https://example.com/docs", true),
        ] {
            for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
                let text = match format {
                    "html" => format!(r#"<a href="{url}">example</a>"#),
                    _ => format!("[example]({url})"),
                };
                let text = serde_json::to_string(&text).expect("text");
                let source = format!(
                    r#"
import {{ View }} from "sitka-gpui";
import {{ TextView }} from "gpui-base";
export default class RichText extends View {{
  render() {{ return TextView.{format}("link", {text}); }}
}}
"#
                );
                // `opened_url` belongs to the app. Use a fresh app for each case.
                let mut app = cx.new_app();
                let (_view, mut context) = mount_text_view_link(&mut app, &source);
                context.simulate_mouse_down(point(px(10.), px(10.)), button, Modifiers::default());
                context.simulate_mouse_up(point(px(10.), px(10.)), button, Modifiers::default());
                let expected = (allowed && button != MouseButton::Right).then(|| url.to_owned());
                assert_eq!(
                    context.opened_url(),
                    expected,
                    "{format}: {url}, {button:?}"
                );
                app.quit();
            }
        }
    }
}

#[gpui::test]
fn text_view_link_callback_still_replaces_default_opening(cx: &mut TestAppContext) {
    use gpui::MouseButton;

    for format in ["markdown", "html"] {
        for url in ["file:///tmp/text-view-link", "https://example.com/docs"] {
            for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
                let text = match format {
                    "html" => format!(r#"<a href="{url}">example</a>"#),
                    _ => format!("[example]({url})"),
                };
                let text = serde_json::to_string(&text).expect("text");
                let source = format!(
                    r#"
import {{ View }} from "sitka-gpui";
import {{ TextView }} from "gpui-base";
export default class RichText extends View {{
  render() {{
    if (this.clicked) return "callback:" + this.clicked;
    return TextView.{format}("link", {text}).on_link_click((url, cx) => {{
      this.clicked = url;
      cx.notify();
    }});
  }}
}}
"#
                );
                let mut app = cx.new_app();
                let (view, mut context) = mount_text_view_link(&mut app, &source);
                context.simulate_mouse_down(point(px(10.), px(10.)), button, Modifiers::default());
                context.simulate_mouse_up(point(px(10.), px(10.)), button, Modifiers::default());
                context.run_until_parked();
                context.update(|window, cx| window.draw(cx).clear(cx));
                let tree = context
                    .update(|_, cx| view.read(cx).snapshot().expect("snapshot").debug_tree());
                assert!(
                    tree.contains(&format!("callback:{url}")),
                    "{format}: {url}, {button:?}: {tree}"
                );
                assert_eq!(context.opened_url(), None, "{format}: {url}, {button:?}");
                app.quit();
            }
        }
    }
}

#[gpui::test]
fn a_script_view_produces_an_element_description(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let view_type = runtime.load_source(ENTRY, COUNTER).expect("load");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context.update(|window, cx| {
        runtime
            .render_to_spec(&object, None, window, cx)
            .expect("render")
    });

    assert!(tree.starts_with("v_flex"), "unexpected root: {tree}");
    assert!(tree.contains("text \"Count: 0\""), "missing label: {tree}");
    assert!(
        tree.contains("Button \"increment\""),
        "missing button: {tree}"
    );
    assert!(tree.contains(":on_click(fn)"), "missing handler: {tree}");
}

#[gpui::test]
fn a_registered_component_payload_reaches_its_materializer(cx: &mut TestAppContext) {
    use gpui::{AnyElement, IntoElement as _, ParentElement as _, div};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use crate::{
        COMPONENT_REGISTRY_API_VERSION, ComponentDescriptor, ComponentMaterializer,
        ComponentPayload, ComponentRegistry, ConstructorDescriptor, MaterializeRequest,
        snapshot::RenderSnapshot,
        spec::{Component, RegisteredComponentSpec, SpecArena},
    };

    struct TestBoxMaterializer(Arc<AtomicUsize>);

    impl ComponentMaterializer for TestBoxMaterializer {
        fn materialize(&self, mut request: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            assert_eq!(request.payload().downcast_ref::<String>().unwrap(), "alpha");
            let error = request
                .with_window_app(|_, _| Err::<(), _>(anyhow::anyhow!("synthetic overlay failed")))
                .expect_err("a scoped overlay error must cross the service seam");
            assert_eq!(error.to_string(), "synthetic overlay failed");
            let has_window = request.with_window_app(|window, cx| {
                Ok(cx.has_global::<gpui_base::Theme>() && window.bounds().size.width > px(0.))
            })?;
            assert!(
                has_window,
                "registered overlays receive the active render window"
            );
            self.0.fetch_add(1, Ordering::SeqCst);
            let children = request.take_children()?;
            Ok(div()
                .child("synthetic overlay")
                .children(children)
                .into_any_element())
        }
    }

    cx.update(|cx| crate::init(cx));
    let calls = Arc::new(AtomicUsize::new(0));
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    let id = registry
        .register(
            ComponentDescriptor::new("TestBox", Arc::new(TestBoxMaterializer(calls.clone())))
                .with_constructors(vec![ConstructorDescriptor::new(
                    "TestBox",
                    Vec::new(),
                    |_| Ok(ComponentPayload::new(())),
                )])
                .with_methods(Vec::new()),
        )
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();

    let mut arena = SpecArena::new();
    let child = arena.push(Component::Registered(RegisteredComponentSpec::new(
        id,
        "TestBox",
        ComponentPayload::new(String::from("alpha")),
    )));
    let root = arena.push(Component::Registered(RegisteredComponentSpec::new(
        id,
        "TestBox",
        ComponentPayload::new(String::from("alpha")),
    )));
    arena.attach(root, child).unwrap();
    let snapshot = RenderSnapshot::new(&runtime, 0, root, arena, None, None);
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    context.update(|window, cx| {
        drop(crate::materialize::materialize(
            &runtime, &snapshot, window, cx,
        ));
    });

    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(snapshot.debug_tree(), "TestBox\n  TestBox\n");
}

#[gpui::test]
fn a_registered_slot_factory_rebuilds_after_its_request_and_snapshot_owner_return(
    cx: &mut TestAppContext,
) {
    use std::cell::RefCell;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    use gpui::{AnyElement, IntoElement as _, div};

    use crate::{
        COMPONENT_REGISTRY_API_VERSION, ComponentDescriptor, ComponentElementFactory,
        ComponentMaterializer, ComponentPayload, ComponentRegistry, ConstructorDescriptor,
        MaterializeRequest,
        snapshot::RenderSnapshot,
        spec::{Component, RegisteredComponentSpec, SpecArena, SpecOp},
    };

    thread_local! {
        static DELAYED_FACTORY: RefCell<Option<ComponentElementFactory>> = const { RefCell::new(None) };
        static FAILING_FACTORY: RefCell<Option<ComponentElementFactory>> = const { RefCell::new(None) };
        static NESTED_FACTORY: RefCell<Option<ComponentElementFactory>> = const { RefCell::new(None) };
        static SELF_FACTORY: RefCell<Option<ComponentElementFactory>> = const { RefCell::new(None) };
    }

    struct DelayedOverlay;
    impl ComponentMaterializer for DelayedOverlay {
        fn materialize(&self, mut request: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            let factory = request
                .take_slot_factory("content")
                .ok_or_else(|| anyhow::anyhow!("missing content factory"))?;
            assert!(request.take_slot("content").unwrap().is_none());
            DELAYED_FACTORY.with(|held| *held.borrow_mut() = Some(factory));
            let failing = request
                .take_slot_factory("failing")
                .ok_or_else(|| anyhow::anyhow!("missing failing factory"))?;
            FAILING_FACTORY.with(|held| *held.borrow_mut() = Some(failing));
            let nested = request
                .take_slot_factory("nested")
                .ok_or_else(|| anyhow::anyhow!("missing nested factory"))?;
            NESTED_FACTORY.with(|held| *held.borrow_mut() = Some(nested));
            request.finish(div())
        }
    }

    struct FailingSlot(Arc<AtomicUsize>);
    impl ComponentMaterializer for FailingSlot {
        fn materialize(&self, _request: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            self.0.fetch_add(1, Ordering::SeqCst);
            anyhow::bail!("nested slot failed")
        }
    }

    struct NestedFactorySlot;
    impl ComponentMaterializer for NestedFactorySlot {
        fn materialize(&self, mut request: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            request.with_window_app(|window, cx| {
                FAILING_FACTORY.with(|held| {
                    held.borrow()
                        .as_ref()
                        .expect("inner factory")
                        .build(window, cx)
                        .map(drop)
                })
            })?;
            request.finish(div())
        }
    }

    cx.update(|cx| crate::init(cx));
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    let id = registry
        .register(
            ComponentDescriptor::new("DelayedOverlay", Arc::new(DelayedOverlay))
                .with_constructors(vec![ConstructorDescriptor::new(
                    "DelayedOverlay",
                    Vec::new(),
                    |_| Ok(ComponentPayload::new(())),
                )])
                .with_methods(Vec::new()),
        )
        .unwrap();
    let failing_calls = Arc::new(AtomicUsize::new(0));
    let failing_id = registry
        .register(
            ComponentDescriptor::new("FailingSlot", Arc::new(FailingSlot(failing_calls.clone())))
                .with_constructors(vec![ConstructorDescriptor::new(
                    "FailingSlot",
                    Vec::new(),
                    |_| Ok(ComponentPayload::new(())),
                )])
                .with_methods(Vec::new()),
        )
        .unwrap();
    let nested_id = registry
        .register(
            ComponentDescriptor::new("NestedFactorySlot", Arc::new(NestedFactorySlot))
                .with_constructors(vec![ConstructorDescriptor::new(
                    "NestedFactorySlot",
                    Vec::new(),
                    |_| Ok(ComponentPayload::new(())),
                )])
                .with_methods(Vec::new()),
        )
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();
    let mut arena = SpecArena::new();
    let content = arena.push(Component::Div);
    let failing = arena.push(Component::Registered(RegisteredComponentSpec::new(
        failing_id,
        "FailingSlot",
        ComponentPayload::new(()),
    )));
    let nested = arena.push(Component::Registered(RegisteredComponentSpec::new(
        nested_id,
        "NestedFactorySlot",
        ComponentPayload::new(()),
    )));
    let root = arena.push(Component::Registered(RegisteredComponentSpec::new(
        id,
        "DelayedOverlay",
        ComponentPayload::new(()),
    )));
    arena
        .push_op(root, SpecOp::Slot("content", content))
        .unwrap();
    arena
        .push_op(root, SpecOp::Slot("failing", failing))
        .unwrap();
    arena.push_op(root, SpecOp::Slot("nested", nested)).unwrap();
    let snapshot = RenderSnapshot::new(&runtime, 7, root, arena, None, None);
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    context.update(|window, cx| {
        drop(crate::materialize::materialize(
            &runtime, &snapshot, window, cx,
        ))
    });
    assert_eq!(
        failing_calls.load(Ordering::SeqCst),
        0,
        "slot factory must be lazy"
    );
    drop(snapshot);
    context.update(|window, cx| {
        DELAYED_FACTORY.with(|held| {
            let factory = held.borrow().clone().expect("factory escaped request");
            drop(factory.build(window, cx).expect("first delayed build"));
            drop(factory.build(window, cx).expect("second delayed build"));
        });
        FAILING_FACTORY.with(|held| {
            let factory = held
                .borrow()
                .clone()
                .expect("failing factory escaped request");
            for _ in 0..2 {
                let error = match factory.build(window, cx) {
                    Ok(_) => panic!("nested materializer failure must propagate"),
                    Err(error) => error,
                };
                assert!(
                    format!("{error:#}").contains("nested slot failed"),
                    "{error:#}"
                );
            }
        });
        NESTED_FACTORY.with(|held| {
            let error = match held.borrow().as_ref().unwrap().build(window, cx) {
                Ok(_) => panic!("nested factory failure must cross both frames"),
                Err(error) => error,
            };
            let chain = format!("{error:#}");
            assert!(chain.contains("NestedFactorySlot"), "{chain}");
            assert!(chain.contains("nested slot failed"), "{chain}");
        });
        let self_factory = ComponentElementFactory::new(|window, cx| {
            SELF_FACTORY.with(|held| held.borrow().as_ref().unwrap().build(window, cx))
        });
        SELF_FACTORY.with(|held| *held.borrow_mut() = Some(self_factory.clone()));
        for _ in 0..2 {
            let error = match self_factory.build(window, cx) {
                Ok(_) => panic!("self-recursive factory must fail"),
                Err(error) => error,
            };
            assert_eq!(
                error.to_string(),
                "component element factory is already building"
            );
        }
        SELF_FACTORY.with(|held| held.borrow_mut().take());

        let panics = Rc::new(Cell::new(true));
        let panic_flag = panics.clone();
        let panic_factory = ComponentElementFactory::new(move |_, _| {
            if panic_flag.replace(false) {
                panic!("synthetic factory panic");
            }
            Ok(div().into_any_element())
        });
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = panic_factory.build(window, cx);
            }))
            .is_err()
        );
        drop(
            panic_factory
                .build(window, cx)
                .expect("guard resets after panic"),
        );
    });
    assert_eq!(failing_calls.load(Ordering::SeqCst), 3);
    drop(runtime);
    context.update(|window, cx| {
        DELAYED_FACTORY.with(|held| {
            let error = match held.borrow().as_ref().unwrap().build(window, cx) {
                Ok(_) => panic!("released runtime must invalidate the factory"),
                Err(error) => error,
            };
            assert_eq!(
                error.to_string(),
                "component element factory runtime has been released"
            );
            held.borrow_mut().take();
        });
        FAILING_FACTORY.with(|held| {
            held.borrow_mut().take();
        });
        NESTED_FACTORY.with(|held| {
            held.borrow_mut().take();
        });
    });
}

#[gpui::test]
fn descriptor_drives_runtime_and_typescript(cx: &mut TestAppContext) {
    use std::sync::{Arc, Mutex};

    use gpui::{AnyElement, IntoElement as _, div};

    use crate::{
        ArgumentDescriptor, ArgumentSchema, COMPONENT_REGISTRY_API_VERSION, ComponentArgument,
        ComponentDescriptor, ComponentMaterializer, ComponentPayload, ComponentRegistry,
        ConstructorDescriptor, MaterializeRequest, MethodDescriptor,
    };

    struct TestBoxMaterializer(Arc<Mutex<Vec<String>>>);

    impl ComponentMaterializer for TestBoxMaterializer {
        fn materialize(&self, request: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            let id = request.payload().downcast_ref::<String>().unwrap().clone();
            let tone = request
                .methods()
                .find(|method| method.name() == "tone")
                .unwrap()
                .payload()
                .downcast_ref::<String>()
                .unwrap()
                .clone();
            self.0.lock().unwrap().extend([id, tone]);
            Ok(div().into_any_element())
        }
    }

    cx.update(|cx| crate::init(cx));
    let materialized = Arc::new(Mutex::new(Vec::new()));
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register(
            ComponentDescriptor::new(
                "TestBox",
                Arc::new(TestBoxMaterializer(materialized.clone())),
            )
            .with_constructors(vec![ConstructorDescriptor::new(
                "TestBox",
                vec![ArgumentDescriptor::new("id", ArgumentSchema::String)],
                |arguments| match arguments {
                    [ComponentArgument::String(id)] => Ok(ComponentPayload::new(id.clone())),
                    _ => Err("TestBox.new(id) expects a string".into()),
                },
            )])
            .with_methods(vec![
                MethodDescriptor::new(
                    "tone",
                    vec![ArgumentDescriptor::new("value", ArgumentSchema::String)],
                    |arguments| match arguments {
                        [ComponentArgument::String(value)] => {
                            Ok(ComponentPayload::new(value.clone()))
                        }
                        _ => Err("tone(value) expects a string".into()),
                    },
                )
                .with_documentation("A test-only method.")
                .with_documentation("Sets the visual tone."),
            ])
            .with_documentation("A test component."),
        )
        .unwrap();
    let components = registry.freeze().unwrap();
    let declarations = crate::typings::declarations_with_components(&components);
    assert!(declarations.contains("declare module \"gpui-component\""));
    // The descriptor omits `disabled`, `selected`, and `on_click`. The generated
    // type must omit them too because the runtime rejects undeclared methods.
    assert!(declarations.contains(
        "export type TestBoxElement = Omit<NativeElement, \"tone\" | \"disabled\" | \"selected\" | \"on_click\" | \"role\" | \"transition\"> & {"
    ));
    assert!(
        declarations.contains(
            "import { ClickEvent, Context, Element, NativeElement } from \"sitka-gpui\";"
        )
    );
    assert!(declarations.contains("export const TestBox: { new(id: string): TestBoxElement }"));
    assert!(declarations.contains("tone(value: string): TestBoxElement;"));
    assert!(declarations.contains("A test component."));
    assert!(declarations.contains("Sets the visual tone."));

    let runtime = ShellRuntime::new_isolated_with_components(components).unwrap();
    let view_type = runtime
        .load_source(
            "registered.js",
            r#"
import { View } from "sitka-gpui";
import { TestBox } from "gpui-component";
export default class Registered extends View {
  render() { return new TestBox("alpha").tone("quiet"); }
}
"#,
        )
        .unwrap();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .unwrap();
    let snapshot = context
        .update(|window, cx| {
            runtime.build_snapshot(&object, None, crate::policy::default(), window, cx)
        })
        .unwrap();
    let tree = snapshot.debug_tree();
    context.update(|window, cx| {
        drop(crate::materialize::materialize(
            &runtime, &snapshot, window, cx,
        ));
    });

    assert!(tree.starts_with("TestBox"), "unexpected tree: {tree}");
    assert!(tree.contains(":tone(registered)"), "missing method: {tree}");
    assert_eq!(*materialized.lock().unwrap(), ["alpha", "quiet"]);
}

#[gpui::test]
fn registered_method_schema_overrides_legacy_dispatch(cx: &mut TestAppContext) {
    use crate::{
        ArgumentDescriptor, ArgumentSchema, COMPONENT_REGISTRY_API_VERSION, ComponentDescriptor,
        ComponentMaterializer, ComponentPayload, ComponentRegistry, ConstructorDescriptor,
        MaterializeRequest, MethodDescriptor,
    };
    use gpui::{AnyElement, IntoElement as _, div};
    use std::sync::Arc;

    struct EmptyMaterializer;
    impl ComponentMaterializer for EmptyMaterializer {
        fn materialize(&self, _: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            Ok(div().into_any_element())
        }
    }

    cx.update(crate::init);
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register(
            ComponentDescriptor::new("StrictBox", Arc::new(EmptyMaterializer))
                .with_constructors(vec![ConstructorDescriptor::new(
                    "StrictBox",
                    Vec::new(),
                    |_| Ok(ComponentPayload::new(())),
                )])
                .with_methods(vec![
                    MethodDescriptor::new(
                        "disabled",
                        vec![ArgumentDescriptor::new("value", ArgumentSchema::Boolean)],
                        |_| Ok(ComponentPayload::new(())),
                    )
                    .with_documentation("A test-only method."),
                ]),
        )
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();
    let view_type = runtime
        .load_source(
            "strict.js",
            r#"
import { View } from "sitka-gpui";
import { StrictBox } from "gpui-component";
export default class Strict extends View { render() { return new StrictBox().disabled("yes"); } }
"#,
        )
        .unwrap();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .unwrap();
    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("disabled(value) expects a boolean"),
        "{error:#}"
    );
}

#[gpui::test]
fn registered_argument_conversion_has_recursive_depth_and_aggregate_budgets(
    cx: &mut TestAppContext,
) {
    use crate::{
        ArgumentDescriptor, ArgumentSchema, COMPONENT_REGISTRY_API_VERSION, ComponentDescriptor,
        ComponentMaterializer, ComponentPayload, ComponentRegistry, ConstructorDescriptor,
        MaterializeRequest,
    };
    use gpui::{AnyElement, IntoElement as _, div};
    use std::sync::Arc;

    struct EmptyMaterializer;
    impl ComponentMaterializer for EmptyMaterializer {
        fn materialize(&self, _: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            Ok(div().into_any_element())
        }
    }

    cx.update(crate::init);
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register(
            ComponentDescriptor::new("BudgetBox", Arc::new(EmptyMaterializer))
                .with_constructors(vec![ConstructorDescriptor::new(
                    "BudgetBox",
                    vec![ArgumentDescriptor::new("value", ArgumentSchema::String)],
                    |_| Ok(ComponentPayload::new(())),
                )])
                .with_methods(Vec::new()),
        )
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    for (name, body, expected) in [
        (
            "deep.js",
            "let value = 'x'; for (let i = 0; i < 40; i++) value = [value]; return new BudgetBox(value);",
            "nested too deeply",
        ),
        (
            "wide.js",
            "let value = []; for (let i = 0; i < 101; i++) { let row = []; for (let j = 0; j < 100; j++) row.push('x'); value.push(row); } return new BudgetBox(value);",
            "too many nested values",
        ),
    ] {
        let source = format!(
            "import {{ View }} from 'sitka-gpui'; import {{ BudgetBox }} from 'gpui-component'; export default class Budgeted extends View {{ render() {{ {body} }} }}"
        );
        let view_type = runtime.load_source(name, &source).unwrap();
        let object = context
            .update(|window, cx| runtime.instantiate(&view_type, window, cx))
            .unwrap();
        let error = context
            .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error:#}");
    }
}

#[gpui::test]
fn failed_registered_factory_does_not_claim_elements_or_persist_callbacks(cx: &mut TestAppContext) {
    use crate::{
        ArgumentDescriptor, ArgumentSchema, COMPONENT_REGISTRY_API_VERSION, ComponentDescriptor,
        ComponentMaterializer, ComponentPayload, ComponentRegistry, ConstructorDescriptor,
        MaterializeRequest, MethodDescriptor,
    };
    use gpui::{AnyElement, IntoElement as _, div};
    use std::sync::Arc;

    struct EmptyMaterializer;
    impl ComponentMaterializer for EmptyMaterializer {
        fn materialize(&self, _: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            Ok(div().into_any_element())
        }
    }

    cx.update(crate::init);
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register(
            ComponentDescriptor::new("RejectBox", Arc::new(EmptyMaterializer))
                .with_constructors(vec![
                    ConstructorDescriptor::new(
                        "RejectBox",
                        vec![
                            ArgumentDescriptor::new("child", ArgumentSchema::Element),
                            ArgumentDescriptor::new(
                                "handler",
                                ArgumentSchema::Callback("() => void"),
                            ),
                        ],
                        |_| Err("RejectBox deliberately rejects its payload".into()),
                    ),
                    ConstructorDescriptor::new("MethodBox", Vec::new(), |_| {
                        Ok(ComponentPayload::new(()))
                    }),
                    ConstructorDescriptor::new(
                        "ValidateBox",
                        vec![
                            ArgumentDescriptor::new(
                                "handler",
                                ArgumentSchema::Callback("() => void"),
                            ),
                            ArgumentDescriptor::new("enabled", ArgumentSchema::Boolean),
                        ],
                        |_| Ok(ComponentPayload::new(())),
                    ),
                ])
                .with_methods(vec![
                    MethodDescriptor::new(
                        "reject",
                        vec![
                            ArgumentDescriptor::new("child", ArgumentSchema::Element),
                            ArgumentDescriptor::new(
                                "handler",
                                ArgumentSchema::Callback("() => void"),
                            ),
                        ],
                        |_| Err("reject deliberately rejects its payload".into()),
                    )
                    .with_documentation("A test-only method."),
                ]),
        )
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();
    let view_type = runtime
        .load_source(
            "transactional-component.js",
            r#"
import { View, div } from "sitka-gpui";
import { MethodBox, RejectBox, ValidateBox } from "gpui-component";
export default class Transactional extends View {
  render() {
    const child = div();
    try { new RejectBox(child, () => {}); } catch (_) {}
    const methodChild = div();
    try { new MethodBox().reject(methodChild, () => {}); } catch (_) {}
    try { new ValidateBox(() => {}, "not boolean"); } catch (_) {}
    return div().child(child).child(methodChild);
  }
}
"#,
        )
        .unwrap();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .unwrap();
    let snapshot = context
        .update(|window, cx| {
            runtime.build_snapshot(&object, None, crate::policy::default(), window, cx)
        })
        .unwrap();

    assert_eq!(snapshot.debug_tree(), "div\n  div\n  div\n");
    assert_eq!(runtime.live_callbacks(), 0);
}

#[gpui::test]
fn registered_entity_arguments_validate_the_actual_entity_kind(cx: &mut TestAppContext) {
    use crate::{
        ArgumentDescriptor, ArgumentSchema, COMPONENT_REGISTRY_API_VERSION, ComponentDescriptor,
        ComponentMaterializer, ComponentPayload, ComponentRegistry, ConstructorDescriptor,
        MaterializeRequest, MethodDescriptor,
    };
    use gpui::{AnyElement, IntoElement as _, div};
    use std::sync::Arc;

    struct EmptyMaterializer;
    impl ComponentMaterializer for EmptyMaterializer {
        fn materialize(&self, _: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            Ok(div().into_any_element())
        }
    }

    cx.update(crate::init);
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register(
            ComponentDescriptor::new("FocusBox", Arc::new(EmptyMaterializer))
                .with_constructors(vec![ConstructorDescriptor::new(
                    "FocusBox",
                    vec![ArgumentDescriptor::new(
                        "focus",
                        ArgumentSchema::Entity("FocusHandle"),
                    )],
                    |_| Ok(ComponentPayload::new(())),
                )])
                .with_methods(vec![
                    MethodDescriptor::new(
                        "disabled",
                        vec![ArgumentDescriptor::new("disabled", ArgumentSchema::Boolean)],
                        |_| Ok(ComponentPayload::new(())),
                    )
                    .with_documentation("A test-only method."),
                    MethodDescriptor::new(
                        "selected",
                        vec![ArgumentDescriptor::new("selected", ArgumentSchema::Boolean)],
                        |_| Ok(ComponentPayload::new(())),
                    )
                    .with_documentation("A test-only method."),
                    MethodDescriptor::new(
                        "on_click",
                        vec![ArgumentDescriptor::new(
                            "handler",
                            ArgumentSchema::Callback("(event, cx) => void"),
                        )],
                        |_| Ok(ComponentPayload::new(())),
                    )
                    .with_documentation("A test-only method."),
                ]),
        )
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();
    let view_type = runtime
        .load_source(
            "wrong-entity-kind.js",
            r#"
import { View } from "sitka-gpui";
import { InputState } from "gpui-base";
import { FocusBox } from "gpui-component";
export default class WrongKind extends View {
  init() { this.input = InputState.new(); }
  render() { return new FocusBox(this.input); }
}
"#,
        )
        .unwrap();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .unwrap();
    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .unwrap_err();

    assert!(
        error
            .to_string()
            .contains("FocusBox(focus) expects a FocusHandle entity"),
        "{error:#}"
    );
}

#[gpui::test]
fn materialize_request_resolves_opaque_component_arguments(cx: &mut TestAppContext) {
    use crate::{
        ArgumentDescriptor, ArgumentSchema, COMPONENT_REGISTRY_API_VERSION, ComponentArgument,
        ComponentCallback, ComponentDescriptor, ComponentMaterializer, ComponentPayload,
        ComponentRegistry, ConstructorDescriptor, MaterializeRequest,
    };
    use gpui::{AnyElement, IntoElement as _, ParentElement as _, div};
    use std::{cell::RefCell, sync::Arc};

    thread_local! {
        static CALLBACK: RefCell<Option<ComponentCallback>> = const { RefCell::new(None) };
    }

    struct ResolvingMaterializer;
    impl ComponentMaterializer for ResolvingMaterializer {
        fn materialize(&self, mut request: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            let arguments = request
                .payload()
                .downcast_ref::<Vec<ComponentArgument>>()
                .unwrap()
                .clone();
            let child = request.resolve_element(&arguments[0])?;
            let entity = request.resolve_entity(&arguments[1])?;
            anyhow::ensure!(entity.kind() == "FocusHandle");
            let callback = request.resolve_callback(&arguments[2])?;
            CALLBACK.with(|stored| *stored.borrow_mut() = Some(callback));
            Ok(div().child(child).into_any_element())
        }
    }

    cx.update(crate::init);
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register(
            ComponentDescriptor::new("ResolvedBox", Arc::new(ResolvingMaterializer))
                .with_constructors(vec![ConstructorDescriptor::new(
                    "ResolvedBox",
                    vec![
                        ArgumentDescriptor::new("child", ArgumentSchema::Element),
                        ArgumentDescriptor::new("focus", ArgumentSchema::Entity("FocusHandle")),
                        ArgumentDescriptor::new("handler", ArgumentSchema::Callback("() => void")),
                    ],
                    |arguments| Ok(ComponentPayload::new(arguments.to_vec())),
                )])
                .with_methods(Vec::new()),
        )
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();
    let view_type = runtime
        .load_source(
            "resolved-component.js",
            r#"
import { View, div } from "sitka-gpui";
import { ResolvedBox } from "gpui-component";
export default class Resolved extends View {
  init(_props, cx) { this.focus = cx.focus_handle(); }
  render() {
    return new ResolvedBox(div(), this.focus, (text, number, flag, cx) => {
      throw new Error(`adapter callback ran: ${text}|${number}|${flag}|${typeof cx.notify}`);
    });
  }
}
"#,
        )
        .unwrap();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .unwrap();
    let snapshot = context
        .update(|window, cx| {
            runtime.build_snapshot(&object, None, crate::policy::default(), window, cx)
        })
        .unwrap();
    context.update(|window, cx| {
        drop(crate::materialize::materialize(
            &runtime, &snapshot, window, cx,
        ));
    });
    let callback = CALLBACK.with(|stored| stored.borrow_mut().take().unwrap());
    let error = context
        .update(|window, cx| {
            callback.invoke_with(
                &[
                    crate::ComponentCallbackArgument::String("alpha".into()),
                    crate::ComponentCallbackArgument::Number(2.5),
                    crate::ComponentCallbackArgument::Boolean(true),
                ],
                window,
                cx,
            )
        })
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("adapter callback ran: alpha|2.5|true|function"),
        "{error:#}"
    );
}

#[gpui::test]
fn registered_component_state_is_created_once_and_updated_during_materialization(
    cx: &mut TestAppContext,
) {
    use crate::{
        ArgumentDescriptor, ArgumentSchema, COMPONENT_REGISTRY_API_VERSION, ComponentArgument,
        ComponentDescriptor, ComponentMaterializer, ComponentPayload, ComponentRegistry,
        ConstructorDescriptor, MaterializeRequest, StateDescriptor,
    };
    use gpui::{AnyElement, IntoElement as _, div};
    use std::cell::RefCell;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    thread_local! {
        static STATE_HANDLE: RefCell<Option<crate::ComponentState<usize>>> = const { RefCell::new(None) };
    }

    struct Adapter(Arc<AtomicUsize>);
    impl ComponentMaterializer for Adapter {
        fn materialize(&self, request: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            let argument = request
                .payload()
                .downcast_ref::<ComponentArgument>()
                .unwrap()
                .clone();
            let value = request.with_state::<usize, _>(&argument, |value| *value)?;
            let handle = request.state_handle(&argument)?;
            STATE_HANDLE.with(|stored| *stored.borrow_mut() = Some(handle));
            self.0.store(value, Ordering::SeqCst);
            Ok(div().into_any_element())
        }
    }

    cx.update(crate::init);
    let created = Arc::new(AtomicUsize::new(0));
    let observed = Arc::new(AtomicUsize::new(0));
    let factory_created = created.clone();
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register_state(StateDescriptor::new(
            "CounterState",
            "CounterState",
            vec![],
            move |_, _, _| {
                factory_created.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(40usize))
            },
        ))
        .unwrap();
    registry
        .register_state(StateDescriptor::new(
            "OtherState",
            "OtherState",
            vec![],
            |_, _, _| Ok(Box::new(())),
        ))
        .unwrap();
    registry
        .register(
            ComponentDescriptor::new("StatefulBox", Arc::new(Adapter(observed.clone())))
                .with_constructors(vec![ConstructorDescriptor::new(
                    "StatefulBox",
                    vec![ArgumentDescriptor::new(
                        "state",
                        ArgumentSchema::Entity("CounterState"),
                    )],
                    |arguments| Ok(ComponentPayload::new(arguments[0].clone())),
                )])
                .with_methods(vec![]),
        )
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();
    let class = runtime
        .load_source(
            "stateful.js",
            r#"
import { View } from "sitka-gpui";
import { CounterState, StatefulBox } from "gpui-component";
export default class Stateful extends View {
  init() { this.state = CounterState(); }
  render() { return new StatefulBox(this.state); }
}"#,
        )
        .unwrap();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&class, window, cx))
        .unwrap();
    for expected in [40, 41] {
        let snapshot = context
            .update(|window, cx| {
                runtime.build_snapshot(&object, None, crate::policy::default(), window, cx)
            })
            .unwrap();
        context.update(|window, cx| {
            drop(crate::materialize::materialize(
                &runtime, &snapshot, window, cx,
            ))
        });
        assert_eq!(observed.load(Ordering::SeqCst), expected);
        if expected == 40 {
            context
                .update(|window, cx| {
                    STATE_HANDLE.with(|stored| {
                        stored
                            .borrow()
                            .as_ref()
                            .unwrap()
                            .update(window, cx, |value, _, _| *value += 1)
                    })
                })
                .unwrap();
        }
    }
    assert_eq!(created.load(Ordering::SeqCst), 1);

    let forged = runtime
        .load_source(
            "forged-state.js",
            r#"
import { View } from "sitka-gpui";
import { StatefulBox } from "gpui-component";
export default class Forged extends View {
  render() {
    return new StatefulBox({ __componentStateHandle: 0, __componentStateProof: "guessed" });
  }
}"#,
        )
        .unwrap();
    let forged = context
        .update(|window, cx| runtime.instantiate(&forged, window, cx))
        .unwrap();
    let error = context
        .update(|window, cx| {
            runtime.build_snapshot(&forged, None, crate::policy::default(), window, cx)
        })
        .err()
        .expect("forged retained state must be rejected");
    assert!(
        error.to_string().contains("expects a CounterState entity"),
        "{error:#}"
    );

    let wrong_kind = runtime
        .load_source(
            "wrong-state-kind.js",
            r#"
import { View } from "sitka-gpui";
import { OtherState, StatefulBox } from "gpui-component";
export default class WrongKind extends View {
  init() { this.state = OtherState(); }
  render() { return new StatefulBox(this.state); }
}"#,
        )
        .unwrap();
    let wrong_kind = context
        .update(|window, cx| runtime.instantiate(&wrong_kind, window, cx))
        .unwrap();
    let error = context
        .update(|window, cx| {
            runtime.build_snapshot(&wrong_kind, None, crate::policy::default(), window, cx)
        })
        .err()
        .expect("wrong retained state kind must be rejected");
    assert!(
        error.to_string().contains("expects a CounterState entity"),
        "{error:#}"
    );
}

#[gpui::test]
fn failed_registered_state_factory_rolls_back_without_retaining_a_slot(cx: &mut TestAppContext) {
    use crate::{
        ArgumentDescriptor, ArgumentSchema, COMPONENT_REGISTRY_API_VERSION, ComponentRegistry,
        StateDescriptor,
    };

    cx.update(crate::init);
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register_state(StateDescriptor::new(
            "BrokenState",
            "BrokenState",
            vec![ArgumentDescriptor::new(
                "callback",
                ArgumentSchema::Callback("() => void"),
            )],
            |_, _, _| Err("state factory refused creation".into()),
        ))
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();
    let class = runtime
        .load_source(
            "broken-state.js",
            r#"
import { View } from "sitka-gpui";
import { BrokenState } from "gpui-component";
export default class Broken extends View { init() { BrokenState(() => {}); } render() { return "never"; } }
"#,
        )
        .unwrap();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let error = context
        .update(|window, cx| runtime.instantiate(&class, window, cx))
        .unwrap_err();
    assert!(
        error.to_string().contains("state factory refused creation"),
        "{error:#}"
    );
    assert_eq!(runtime.retained_component_state_count(), 0);
    assert_eq!(runtime.live_callbacks(), 0);
}

#[gpui::test]
fn failed_application_load_releases_states_created_during_module_evaluation(
    cx: &mut TestAppContext,
) {
    use crate::{COMPONENT_REGISTRY_API_VERSION, ComponentRegistry, StateDescriptor};

    cx.update(crate::init);
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register_state(StateDescriptor::new(
            "LoadState",
            "LoadState",
            vec![],
            |_, _, _| Ok(Box::new(())),
        ))
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "gpui-shell-failed-state-load-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("main.js"),
        r#"
import { LoadState } from "gpui-component";
LoadState();
throw new Error("module load failed after state creation");
export default class Never {}
"#,
    )
    .unwrap();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let error = context
        .update(|window, cx| {
            let (_scope, _) = crate::scope::enter_runtime(
                &runtime,
                window,
                cx,
                crate::scope::ScopePhase::Event,
                None,
            );
            runtime.load_app(&directory, "main.js")
        })
        .err()
        .expect("application load must fail");
    assert!(
        error
            .to_string()
            .contains("module load failed after state creation"),
        "{error:#}"
    );
    assert_eq!(runtime.retained_component_state_count(), 0);
    let _ = std::fs::remove_dir_all(&directory);
}

#[gpui::test]
fn successful_application_reload_purges_old_state_and_keeps_new_generation(
    cx: &mut TestAppContext,
) {
    use crate::{COMPONENT_REGISTRY_API_VERSION, ComponentRegistry, StateDescriptor};

    cx.update(crate::init);
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register_state(StateDescriptor::new(
            "ReloadState",
            "ReloadState",
            vec![],
            |_, _, _| Ok(Box::new(())),
        ))
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();
    let directory = std::env::temp_dir().join(format!(
        "gpui-shell-successful-state-reload-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let source = |version| {
        format!(
            r#"
import {{ ReloadState }} from "gpui-component";
ReloadState();
export default class Reloaded {{ render() {{ return "version {version}"; }} }}
"#
        )
    };
    std::fs::write(directory.join("main.js"), source(1)).unwrap();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let first = context
        .update(|window, cx| {
            let (_scope, _) = crate::scope::enter_runtime(
                &runtime,
                window,
                cx,
                crate::scope::ScopePhase::Event,
                None,
            );
            runtime.load_app(&directory, "main.js")
        })
        .unwrap();
    std::fs::write(directory.join("main.js"), source(2)).unwrap();
    let second = context
        .update(|window, cx| {
            let (_scope, _) = crate::scope::enter_runtime(
                &runtime,
                window,
                cx,
                crate::scope::ScopePhase::Event,
                None,
            );
            runtime.load_app(&directory, "main.js")
        })
        .unwrap();
    let first = context
        .update(|window, cx| runtime.instantiate(&first, window, cx))
        .unwrap();
    let second = context
        .update(|window, cx| runtime.instantiate(&second, window, cx))
        .unwrap();
    assert_eq!(runtime.retained_component_state_count(), 2);
    let old = first.application_generation().unwrap();
    let new = second.application_generation().unwrap();

    context.update(|_, cx| runtime.release_application_generation(&old, cx));

    assert_eq!(runtime.retained_component_state_count(), 1);
    assert!(!old.is_active());
    assert!(new.is_active());
    context.update(|_, cx| runtime.release_application_generation(&new, cx));
    assert_eq!(runtime.retained_component_state_count(), 0);
    let _ = std::fs::remove_dir_all(&directory);
}

#[gpui::test]
fn registered_parent_can_inspect_and_materialize_a_registered_typed_child(cx: &mut TestAppContext) {
    use crate::{
        COMPONENT_REGISTRY_API_VERSION, ComponentDescriptor, ComponentMaterializer,
        ComponentPayload, ComponentRegistry, ConstructorDescriptor, MaterializeRequest,
    };
    use gpui::{AnyElement, ParentElement as _, div};
    use std::{cell::RefCell, sync::Arc};

    thread_local! {
        static CHILD_NAME: RefCell<Option<&'static str>> = const { RefCell::new(None) };
    }

    struct LeafMaterializer;
    impl ComponentMaterializer for LeafMaterializer {
        fn materialize(&self, request: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            request.finish(div().child("leaf"))
        }
    }

    struct ParentMaterializer;
    impl ComponentMaterializer for ParentMaterializer {
        fn materialize(&self, mut request: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            let mut children = request.take_typed_children().unwrap();
            anyhow::ensure!(children.len() == 1);
            let mut child = children.pop().unwrap();
            CHILD_NAME.with(|name| *name.borrow_mut() = child.component_name());
            let child = request.materialize_child(&mut child)?;
            request.finish(div().child(child))
        }
    }

    fn descriptor(
        name: &'static str,
        materializer: Arc<dyn ComponentMaterializer>,
    ) -> ComponentDescriptor {
        ComponentDescriptor::new(name, materializer)
            .with_constructors(vec![ConstructorDescriptor::new(name, Vec::new(), |_| {
                Ok(ComponentPayload::new(()))
            })])
            .with_methods(Vec::new())
    }

    cx.update(crate::init);
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register(descriptor("TypedLeaf", Arc::new(LeafMaterializer)))
        .unwrap();
    registry
        .register(descriptor("TypedParent", Arc::new(ParentMaterializer)))
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();
    let view_type = runtime
        .load_source(
            "typed-child.js",
            r#"
import { View } from "sitka-gpui";
import { TypedLeaf, TypedParent } from "gpui-component";
export default class TypedChildView extends View {
  render() { return new TypedParent().child(new TypedLeaf()); }
}
"#,
        )
        .unwrap();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .unwrap();
    let snapshot = context
        .update(|window, cx| {
            runtime.build_snapshot(&object, None, crate::policy::default(), window, cx)
        })
        .unwrap();
    context.update(|window, cx| {
        drop(crate::materialize::materialize(
            &runtime, &snapshot, window, cx,
        ));
    });

    assert_eq!(CHILD_NAME.with(|name| *name.borrow()), Some("TypedLeaf"));
}

#[gpui::test]
fn registered_button_receives_common_parts_and_dispatches_click(cx: &mut TestAppContext) {
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    };

    use gpui::AnyElement;
    use gpui_base::Button;

    use crate::{
        ArgumentDescriptor, ArgumentSchema, COMPONENT_REGISTRY_API_VERSION, ComponentDescriptor,
        ComponentMaterializer, ComponentPayload, ComponentRegistry, ConstructorDescriptor,
        MaterializeRequest, MethodDescriptor,
    };

    #[derive(Default)]
    struct Observed {
        states: Mutex<Vec<(String, bool, bool, usize)>>,
        click_recordings: AtomicUsize,
    }

    struct AdapterButton(Arc<Observed>);

    impl ComponentMaterializer for AdapterButton {
        fn materialize(&self, request: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            let id = request.payload().downcast_ref::<String>().unwrap().clone();
            self.0.states.lock().unwrap().push((
                id.clone(),
                request.disabled(),
                request.selected(),
                request.children_len(),
            ));
            let mut button = Button::new(id).disabled(request.disabled());
            if let Some(on_click) = request.on_click() {
                button = button.on_click(move |event, window, cx| {
                    on_click.invoke(event, window, cx);
                });
            }
            request.finish(button)
        }
    }

    cx.update(crate::init);
    let observed = Arc::new(Observed::default());
    let observed_clicks = Arc::clone(&observed);
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register(
            ComponentDescriptor::new(
                "AdapterButton",
                Arc::new(AdapterButton(Arc::clone(&observed))),
            )
            .with_constructors(vec![ConstructorDescriptor::new(
                "AdapterButton",
                vec![ArgumentDescriptor::new("id", ArgumentSchema::String)],
                |arguments| match arguments {
                    [crate::ComponentArgument::String(id)] => Ok(ComponentPayload::new(id.clone())),
                    _ => unreachable!("argument schema validated before payload construction"),
                },
            )])
            .with_methods(vec![
                MethodDescriptor::new(
                    "disabled",
                    vec![ArgumentDescriptor::new("disabled", ArgumentSchema::Boolean)],
                    |_| Ok(ComponentPayload::new(())),
                )
                .with_documentation("A test-only method."),
                MethodDescriptor::new(
                    "selected",
                    vec![ArgumentDescriptor::new("selected", ArgumentSchema::Boolean)],
                    |_| Ok(ComponentPayload::new(())),
                )
                .with_documentation("A test-only method."),
                MethodDescriptor::new(
                    "on_click",
                    vec![ArgumentDescriptor::new(
                        "handler",
                        ArgumentSchema::Callback("(event, cx) => void"),
                    )],
                    move |_| {
                        observed_clicks
                            .click_recordings
                            .fetch_add(1, Ordering::SeqCst);
                        Ok(ComponentPayload::new(()))
                    },
                )
                .with_documentation("A test-only method."),
            ]),
        )
        .unwrap();
    registry
        .register(
            ComponentDescriptor::new(
                "RejectClick",
                Arc::new(AdapterButton(Arc::clone(&observed))),
            )
            .with_constructors(vec![ConstructorDescriptor::new(
                "RejectClick",
                Vec::new(),
                |_| Ok(ComponentPayload::new(String::from("reject"))),
            )])
            .with_methods(vec![
                MethodDescriptor::new(
                    "on_click",
                    vec![ArgumentDescriptor::new(
                        "handler",
                        ArgumentSchema::Callback("(event, cx) => void"),
                    )],
                    |_| Err("click recorder refused the handler".into()),
                )
                .with_documentation("A test-only method."),
            ]),
        )
        .unwrap();
    let runtime = ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap();
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { AdapterButton } from "gpui-component";
export default class AdapterButtons extends View {
  init() { this.clicks = 0; }
  render() {
    return div().w(300).h(100)
      .child(new AdapterButton("disabled").disabled(true).selected(true).w(120).h(40).child("Disabled"))
      .child(new AdapterButton("active").w(120).h(40).on_click((_event, cx) => {
        this.clicks += 1;
        cx.notify();
      }).child("Clicks: " + this.clicks));
  }
}
"#;
    let view_type = runtime.load_source("adapter-button.js", source).unwrap();
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        ScriptView::new(runtime_for_view, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let refusing = runtime
        .load_source(
            "refusing-click.js",
            r#"
import { View } from "sitka-gpui";
import { RejectClick } from "gpui-component";
export default class RefusingClick extends View {
  render() { return new RejectClick().on_click(() => {}); }
}
"#,
        )
        .unwrap();
    let object = context
        .update(|window, cx| runtime.instantiate(&refusing, window, cx))
        .unwrap();
    let callbacks_before = runtime.live_callbacks();
    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("click recorder refused the handler"),
        "{error:#}"
    );
    assert_eq!(
        runtime.live_callbacks(),
        callbacks_before,
        "a recorder failure must roll back the callback it validated"
    );

    let undeclared = runtime
        .load_source(
            "undeclared-common.js",
            r#"
import { View } from "sitka-gpui";
import { AdapterButton } from "gpui-component";
export default class UndeclaredCommon extends View {
  render() { return new AdapterButton("bad").checked(true); }
}
"#,
        )
        .unwrap();
    let object = context
        .update(|window, cx| runtime.instantiate(&undeclared, window, cx))
        .unwrap();
    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unknown element method `checked`")
    );

    let view = window.root(&mut context).unwrap();
    context.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    context.run_until_parked();
    context.update(|window, _| window.refresh());
    context.update(|window, cx| window.draw(cx).clear(cx));

    let initial_tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        !initial_tree.is_empty(),
        "script view did not publish a snapshot"
    );
    let states = observed.states.lock().unwrap().clone();
    assert!(
        states.contains(&("disabled".into(), true, true, 1)),
        "{states:?}"
    );
    assert!(
        states.contains(&("active".into(), false, false, 1)),
        "{states:?}"
    );
    assert_eq!(observed.click_recordings.load(Ordering::SeqCst), 1);
    assert_eq!(
        runtime.live_callbacks(),
        1,
        "the descriptor transaction and common Behavior must share one callback"
    );

    context.simulate_click(point(px(20.), px(60.)), Modifiers::default());
    context.run_until_parked();
    let view = window.root(&mut context).unwrap();
    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(tree.contains("Clicks: 1"), "{tree}");
}

#[gpui::test]
fn deprecated_alias_constructs_the_same_component_and_warns_once(cx: &mut TestAppContext) {
    use crate::{
        COMPONENT_REGISTRY_API_VERSION, ComponentDescriptor, ComponentMaterializer,
        ComponentPayload, ComponentRegistry, ConstructorDescriptor, MaterializeRequest,
    };
    use gpui::{AnyElement, IntoElement as _, div};
    use std::sync::Arc;

    struct EmptyMaterializer;
    impl ComponentMaterializer for EmptyMaterializer {
        fn materialize(&self, _: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            Ok(div().into_any_element())
        }
    }

    cx.update(crate::init);
    let mut registry = ComponentRegistry::new(
        COMPONENT_REGISTRY_API_VERSION,
        crate::DEFAULT_COMPONENT_MODULE,
    )
    .unwrap();
    registry
        .register(
            ComponentDescriptor::new("TestBox", Arc::new(EmptyMaterializer))
                .with_constructors(vec![
                    ConstructorDescriptor::new("TestBox", Vec::new(), |_| {
                        Ok(ComponentPayload::new(()))
                    }),
                    ConstructorDescriptor::new("OldTestBox", Vec::new(), |_| {
                        Ok(ComponentPayload::new(()))
                    })
                    .with_deprecation("TestBox", "Use TestBox instead."),
                ])
                .with_methods(Vec::new())
                .with_documentation("A test box."),
        )
        .unwrap();
    let components = registry.freeze().unwrap();
    let declarations = crate::typings::declarations_with_components(&components);
    assert!(declarations.contains("@deprecated Use TestBox instead."));
    let runtime = ShellRuntime::new_isolated_with_components(components).unwrap();
    let view_type = runtime
        .load_source(
            "alias.js",
            r#"
import { View } from "sitka-gpui";
import { OldTestBox } from "gpui-component";
export default class Alias extends View { render() { return new OldTestBox(); } }
"#,
        )
        .unwrap();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .unwrap();
    for _ in 0..2 {
        let tree = context
            .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
            .unwrap();
        assert_eq!(tree, "TestBox\n");
    }
    assert_eq!(runtime.deprecation_warning_count("OldTestBox"), 1);
}

#[test]
fn isolated_runtimes_write_their_own_component_declarations() {
    use crate::{
        COMPONENT_REGISTRY_API_VERSION, ComponentDescriptor, ComponentMaterializer,
        ComponentPayload, ComponentRegistry, ConstructorDescriptor, MaterializeRequest,
    };
    use gpui::{AnyElement, IntoElement as _, div};
    use std::sync::Arc;

    struct EmptyMaterializer;
    impl ComponentMaterializer for EmptyMaterializer {
        fn materialize(&self, _: MaterializeRequest<'_>) -> anyhow::Result<AnyElement> {
            Ok(div().into_any_element())
        }
    }

    let runtime = |export: &'static str| {
        let mut registry = ComponentRegistry::new(
            COMPONENT_REGISTRY_API_VERSION,
            crate::DEFAULT_COMPONENT_MODULE,
        )
        .unwrap();
        registry
            .register(
                ComponentDescriptor::new(export, Arc::new(EmptyMaterializer))
                    .with_constructors(vec![ConstructorDescriptor::new(export, Vec::new(), |_| {
                        Ok(ComponentPayload::new(()))
                    })])
                    .with_methods(Vec::new()),
            )
            .unwrap();
        ShellRuntime::new_isolated_with_components(registry.freeze().unwrap()).unwrap()
    };

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("gpui-shell-component-types-{unique}"));
    let first = root.join("first");
    let second = root.join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    std::fs::write(first.join("main.js"), "export default class First {}").unwrap();
    std::fs::write(second.join("main.js"), "export default class Second {}").unwrap();
    let first_runtime = runtime("FirstBox");
    let second_runtime = runtime("SecondBox");
    first_runtime.load_app(&first, "main.js").unwrap();
    second_runtime.load_app(&second, "main.js").unwrap();

    let first_types = std::fs::read_to_string(first.join("sitka-gpui.d.ts")).unwrap();
    let second_types = std::fs::read_to_string(second.join("sitka-gpui.d.ts")).unwrap();
    assert!(first_types.contains("FirstBox"));
    assert!(!first_types.contains("SecondBox"));
    assert!(second_types.contains("SecondBox"));
    assert!(!second_types.contains("FirstBox"));
    assert_eq!(first_types, first_runtime.type_declarations());
    assert_eq!(second_types, second_runtime.type_declarations());
    std::fs::remove_dir_all(root).unwrap();
}

#[gpui::test]
fn element_map_returns_the_transform_result(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";

export default class MappedElement extends View {
  render(cx) {
    return div().map((root) =>
      root.id("mapped-root").child(div().map(() => "mapped child"))
    );
  }
}
"#;
    let view_type = runtime
        .load_source("mapped-element.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");
    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("render");

    assert!(tree.contains("mapped-root"), "missing mapped root: {tree}");
    assert!(
        tree.contains("text \"mapped child\""),
        "missing mapped result: {tree}"
    );
}

#[gpui::test]
fn flex_elements_record_pointer_handlers(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r##"
import { View, div } from "sitka-gpui";

export default class PointerHandlers extends View {
  render(cx) {
    return div()
      .id("plot")
      .on_mouse_move((_event, _cx) => {})
      .on_hover((_hovered, _cx) => {})
      .child("Plot");
  }
}
"##;
    let view_type = runtime
        .load_source("pointer-handlers.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");
    let tree = context.update(|window, cx| {
        runtime
            .render_to_spec(&object, None, window, cx)
            .expect("render")
    });

    assert!(
        tree.contains(":on_mouse_move(fn)"),
        "missing move handler: {tree}"
    );
    assert!(
        tree.contains(":on_hover(fn)"),
        "missing hover handler: {tree}"
    );
}

#[gpui::test]
fn a_mouse_move_rebuild_keeps_later_callbacks_live(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex, Button } from "gpui-base";

export default class PointerRebuild extends View {
  init() {
    this.moves = 0;
    this.clicks = 0;
    this.hovered = false;
    this.hoverEvents = 0;
    this.moveFunction = null;
    this.clickFunction = null;
  }
  render(cx) {
    return v_flex()
      .w(300)
      .h(160)
      .child(
        div()
          .id("plot")
          .w(300)
          .h(80)
          .on_mouse_move((event, cx) => {
            this.moves += 1;
            this.moveFunction = event.modifiers.function;
            cx.notify();
          })
          .on_hover((hovered, cx) => {
            this.hoverEvents += 1;
            if (this.hovered === hovered) return;
            this.hovered = hovered;
            cx.notify();
          })
          .child(`Moves: ${this.moves}; Move function: ${this.moveFunction}; Hovered: ${this.hovered}; Hover events: ${this.hoverEvents}`),
      )
      .child(
        Button.new("after-hover")
          .w(300)
          .h(80)
          .on_click((event, cx) => {
            this.clicks += 1;
            this.clickFunction = event.modifiers.function;
            cx.notify();
          })
          .child(`Clicks: ${this.clicks}; Click function: ${this.clickFunction}`),
      );
  }
}
"#;
    let view_type = runtime
        .load_source("pointer-rebuild.js", source)
        .expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        ScriptView::new(runtime_for_view, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let tree = |context: &mut VisualTestContext| {
        let view = window.root(context).expect("view");
        context.update(|_, cx| {
            view.read(cx)
                .snapshot()
                .map(crate::RenderSnapshot::debug_tree)
                .unwrap_or_default()
        })
    };

    context.update(|window, cx| window.draw(cx).clear(cx));
    context.simulate_mouse_move(point(px(20.), px(20.)), None, Modifiers::default());
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));
    assert!(tree(&mut context).contains("Moves: 1"));
    assert!(tree(&mut context).contains("Move function: false"));
    assert!(tree(&mut context).contains("Hovered: true"));
    assert!(
        tree(&mut context).contains("Hover events: 1"),
        "replacing a snapshot under a stationary pointer must not dispatch a stale exit"
    );

    context.simulate_mouse_move(point(px(20.), px(120.)), None, Modifiers::default());
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));
    assert!(tree(&mut context).contains("Hovered: false"));
    assert!(
        tree(&mut context).contains("Hover events: 2"),
        "leaving the element must still dispatch a real exit"
    );

    context.simulate_click(point(px(20.), px(120.)), Modifiers::default());
    context.run_until_parked();
    assert!(tree(&mut context).contains("Clicks: 1"));
    assert!(tree(&mut context).contains("Click function: false"));
}

#[gpui::test]
fn flex_elements_dispatch_their_click_handlers(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { h_flex, v_flex } from "gpui-base";

export default class ClickableFlexes extends View {
  init(_props, cx) { this.clicks = [0, 0, 0]; }

  row(element, index, name) {
    return element
      .w_full()
      .h(40)
      .on_click((_event, cx) => {
        this.clicks[index] += 1;
        cx.notify();
      })
      .child(`${name}: ${this.clicks[index]}`);
  }

  render(cx) {
    return v_flex()
      .w(300)
      .h(120)
      .child(this.row(div(), 0, "div"))
      .child(this.row(h_flex(), 1, "h_flex"))
      .child(this.row(v_flex(), 2, "v_flex"));
  }
}
"#;
    let view_type = runtime
        .load_source("clickable-flexes.js", source)
        .expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        ScriptView::new(runtime_for_view, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    for y in [20., 60., 100.] {
        context.simulate_click(point(px(10.), px(y)), Modifiers::default());
    }
    context.update(|window, cx| window.draw(cx).clear(cx));

    let view = window.root(&mut context).expect("view");
    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    for label in ["div: 1", "h_flex: 1", "v_flex: 1"] {
        assert!(tree.contains(&format!("text {label:?}")), "{tree}");
    }
}

#[gpui::test]
fn a_full_color_image_survives_script_render_and_materialize(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View, image } from "sitka-gpui";
export default class BrandImage extends View {
  render(cx) { return image("assets/brand.svg").size(28); }
}
"#;
    let view_type = runtime.load_source("brand-image.js", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");
    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("render");

    assert!(tree.contains("image \"assets/brand.svg\""), "{tree}");
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
}

#[gpui::test]
fn an_external_link_survives_the_script_render(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { Link } from "gpui-base";
export default class ExternalLink extends View {
  render() {
    return Link.new("authorize")
      .href("https://example.com/device")
      .child("Open authorization");
  }
}
"#;
    let view_type = runtime
        .load_source("external-link.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");
    let tree = context.update(|window, cx| {
        runtime
            .render_to_spec(&object, None, window, cx)
            .expect("render")
    });

    assert!(tree.contains("Link \"authorize\""), "missing Link: {tree}");
    assert!(
        tree.contains(":href[Str(\"https://example.com/device\")]"),
        "missing external target: {tree}"
    );
}

#[gpui::test]
fn an_external_link_requires_a_parseable_http_origin(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { Link } from "gpui-base";
export default class InvalidExternalLink extends View {
  render() { return Link.new("broken").href("https://"); }
}
"#;
    let view_type = runtime
        .load_source("invalid-external-link.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("a URL without an origin must be refused at the call site");
    assert!(
        error.to_string().contains("absolute HTTP(S) URL"),
        "unexpected error: {error}"
    );
}

#[gpui::test]
fn render_context_exposes_base_aligned_theme_tokens(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
export default class Themed extends View {
  render(cx) {
    return div()
      .text_color(cx.theme().foreground)
      .bg(cx.theme().surface)
      .p(cx.theme().spacing.md)
      .rounded(cx.theme().radius.md).child("semantic");
  }
}

"#;
    let view_type = runtime
        .load_source("context-theme.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");
    let tree = context.update(|window, cx| {
        runtime
            .render_to_spec(&object, None, window, cx)
            .expect("render with cx.theme()")
    });
    assert!(
        tree.contains("text_color[Str(\"#"),
        "theme color was not resolved: {tree}"
    );
    assert!(
        tree.contains("p[Number("),
        "theme spacing was not resolved: {tree}"
    );
}

#[gpui::test]
fn repeated_theme_reads_cross_the_snapshot_boundary_once(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View } from "sitka-gpui";

let snapshotReads = 0;
const readSnapshot = globalThis.__theme_snapshot;
globalThis.__theme_snapshot = () => {
  snapshotReads += 1;
  return readSnapshot();
};

export default class Themed extends View {
  render(cx) {
    cx.theme();
    cx.theme();
    cx.theme();
    return `${snapshotReads}:${cx.theme().appearance}`;
  }
}
"#;
    let view_type = runtime
        .load_source("cached-context-theme.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let first = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("one render must transfer one theme snapshot");
    assert!(
        first.contains("text \"1:light\""),
        "unexpected theme: {first}"
    );
    let unchanged = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("an unchanged later render must reuse the transferred theme snapshot");
    assert!(
        unchanged.contains("text \"1:light\""),
        "unchanged theme crossed the snapshot boundary again: {unchanged}"
    );

    context.update(|_, cx| {
        gpui_base::Theme::global_mut(cx).appearance = gpui_base::ThemeAppearance::Dark;
    });
    let changed = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("a changed appearance must refresh the transferred theme snapshot");
    assert!(
        changed.contains("text \"2:dark\""),
        "changed theme did not cross the snapshot boundary exactly once: {changed}"
    );
}

#[gpui::test]
fn render_context_theme_snapshot_is_deeply_readonly(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
export default class Themed extends View {
  render(cx) {
    const theme = cx.theme();
    if (!Object.isFrozen(theme)
        || !Object.isFrozen(theme.colors)
        || !Object.isFrozen(theme.spacing)
        || !Object.isFrozen(theme.radius)) {
      throw new Error("theme snapshot must be deeply frozen");
    }
    return "semantic";
  }
}
"#;
    let view_type = runtime
        .load_source("read-only-context-theme.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("all nested theme token groups must be read-only");
}

#[gpui::test]
fn render_context_theme_rejects_a_stale_context(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
export default class Themed extends View {
  render(cx) {
    if (this.savedTheme) this.savedTheme();
    else this.savedTheme = cx.theme;
    return "semantic";
  }
}
"#;
    let view_type = runtime
        .load_source("stale-context-theme.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("first render captures cx.theme");
    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("a theme reader from an earlier render must be stale");
    assert!(
        error.to_string().contains("cx is no longer valid"),
        "{error}"
    );
}

#[test]
fn link_typings_expose_a_real_external_target() {
    let types =
        crate::typings::declarations_with_components(&crate::FrozenComponentRegistry::default());
    assert!(types.contains("export const Link: ComponentType;"));
    assert!(types.contains("href<Self extends Element>(this: Self, url: string): Self;"));
}

#[gpui::test]
fn an_element_cannot_be_added_to_two_parents(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Broken extends View {
  render() {
    const shared = div().child("reused");
    return v_flex().child(shared).child(shared);
  }
}
"#;

    let view_type = runtime.load_source("broken", source).expect("load");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("reusing an element must fail");

    assert!(
        error.to_string().contains("already added to a parent"),
        "unexpected error: {error}"
    );
}

#[gpui::test]
fn an_unknown_style_method_suggests_the_closest_name(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let source = r#"
import { View, div } from "sitka-gpui";

export default class Typo extends View {
  render() {
    return div().items_centre();
  }
}
"#;

    let view_type = runtime.load_source("typo", source).expect("load");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("a typo must fail");

    assert!(
        error.to_string().contains("items_center"),
        "expected a suggestion, got: {error}"
    );
}

#[gpui::test]
fn a_view_renders_through_gpui(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let view_type = runtime.load_source(ENTRY, COUNTER).expect("load");

    // Construct the view here so `init` has a live `Window` for retained state.
    let runtime_for_view = runtime.clone();
    let window = cx.add_window(|window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        ScriptView::new(runtime_for_view.clone(), object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    // Paint a frame to catch panics during materialization.
    context.draw(
        gpui::Point::default(),
        gpui::size(gpui::px(400.), gpui::px(300.)),
        |_, _| gpui::div(),
    );
    context.run_until_parked();
}

/// Exercises a nested view with initial props, parent updates, and callbacks.
/// The child can rebuild without replacing the parent's published description.
#[gpui::test]
fn nested_view_updates_and_callbacks_rebuild_only_the_child(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex, Checkbox, InputState } from "gpui-base";

class Child extends View {
  init(props) {
    this.label = "pending";
    this.clicks = 0;
    Promise.resolve().then(() => {
      this.label = props.label;
      this.input = InputState.new({ value: "owned by child" });
    });
  }

  update(props) {
    Promise.resolve().then(() => { this.label = props.label; });
  }

  render(cx) {
    return Checkbox.new("child")
      .w(300)
      .h(40)
      .on_change((_checked, cx) => {
        const expected = this.clicks === 0 ? "before" : "after";
        if (this.label !== expected) return;
        this.clicks += 1;
        cx.notify();
      })
      .child(`${this.label}:${this.clicks}`);
  }
}

export default class Parent extends View {
  init(_props, cx) {
    this.renders = 0;
    this.child = cx.new(Child, { label: "before" });
  }

  render(cx) {
    this.renders += 1;
    return v_flex()
      .w(300)
      .h(80)
      .child(
        Checkbox.new("update-child")
          .w(300)
          .h(40)
          .on_change(() => this.child.set_props({ label: "after" }))
          .child(`parent renders:${this.renders}`),
      )
      .child(
        Checkbox.new("refresh-parent")
          .on_change((_checked, cx) => cx.notify()),
      )
      .child(this.child);
  }
}
"#;
    let view_type = runtime
        .load_source("nested-view-isolation.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let parent = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate parent");

    draw(&mut context, &parent);
    assert_eq!(runtime.metrics().read().script_renders(), 2);
    let parent_tree = |context: &mut VisualTestContext| {
        context.update(|_, cx| {
            parent
                .read(cx)
                .snapshot()
                .map(crate::RenderSnapshot::debug_tree)
                .unwrap_or_default()
        })
    };
    assert!(parent_tree(&mut context).contains("parent renders:1"));
    let child = context.update(|_, cx| {
        let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find_map(|node| match node.component() {
                Some(crate::spec::Component::ChildView(child)) => Some(child.view().clone()),
                _ => None,
            })
            .expect("retained child entity")
    });
    let change_callback =
        |context: &mut VisualTestContext, view: &gpui::Entity<ScriptView>, target: &str| {
            context.update(|_, cx| {
                let snapshot = view.read(cx).snapshot().expect("view snapshot");
                (0..snapshot.len() as u32)
                    .filter_map(|id| snapshot.arena().node(id))
                    .find(|node| {
                        matches!(
                            node.component(),
                            Some(crate::spec::Component::Checkbox(id)) if id == target
                        )
                    })
                    .and_then(|node| {
                        node.ops().iter().find_map(|op| match op {
                            crate::spec::SpecOp::Callback("on_change", id) => Some(*id),
                            _ => None,
                        })
                    })
                    .expect("on_change callback")
            })
        };

    // The child notifies only if `init` received the expected label.
    let callback = change_callback(&mut context, &child, "child");
    context.update(|window, cx| runtime.dispatch_change(callback, true, window, cx));
    draw(&mut context, &parent);
    assert_eq!(runtime.metrics().read().script_renders(), 3);
    assert!(parent_tree(&mut context).contains("parent renders:1"));

    // `set_props` refreshes the child once and does not rebuild the parent.
    let callback = change_callback(&mut context, &parent, "update-child");
    context.update(|window, cx| runtime.dispatch_change(callback, true, window, cx));
    draw(&mut context, &parent);
    assert_eq!(runtime.metrics().read().script_renders(), 4);
    assert!(parent_tree(&mut context).contains("parent renders:1"));

    // The child owns its callback generation. Replacing the parent's snapshot
    // must leave that generation active.
    let child_callback = change_callback(&mut context, &child, "child");
    let callback = change_callback(&mut context, &parent, "refresh-parent");
    context.update(|window, cx| runtime.dispatch_change(callback, true, window, cx));
    draw(&mut context, &parent);
    assert_eq!(runtime.metrics().read().script_renders(), 5);
    assert!(parent_tree(&mut context).contains("parent renders:2"));

    // The child should still receive the callback and see the updated props.
    context.update(|window, cx| runtime.dispatch_change(child_callback, true, window, cx));
    draw(&mut context, &parent);
    assert_eq!(runtime.metrics().read().script_renders(), 6);
    assert!(parent_tree(&mut context).contains("parent renders:2"));
}

#[gpui::test]
fn targeted_notify_accepts_a_child_created_in_the_same_init(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View } from "sitka-gpui";

class Child extends View {
  init(props) { this.shared = props.shared; }
  render() { return `child:${this.shared.label}`; }
}

export default class Parent extends View {
  init(_props, cx) {
    this.shared = { label: "before" };
    this.child = cx.new(Child, { shared: this.shared });
    this.shared.label = "after";
    cx.notify(this.child);
  }
  render() { return this.child; }
}
"#;
    let view_type = runtime
        .load_source("targeted-notify-during-init.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let parent = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("a newly returned Entity is live for notification");

    draw(&mut context, &parent);
    let child_tree = context.update(|_, cx| {
        let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
        let child = (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find_map(|node| match node.component() {
                Some(crate::spec::Component::ChildView(child)) => Some(child.view().clone()),
                _ => None,
            })
            .expect("retained child entity");
        child
            .read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(child_tree.contains("child:after"), "{child_tree}");
}

#[gpui::test]
fn targeted_notify_rebuilds_the_child_without_running_update(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View } from "sitka-gpui";
import { v_flex, Checkbox } from "gpui-base";

class Child extends View {
  init(props) {
    this.shared = props.shared;
    this.renders = 0;
    this.updates = 0;
  }
  update() { this.updates += 1; }
  render() {
    this.renders += 1;
    return `child:${this.shared.label}:renders=${this.renders}:updates=${this.updates}`;
  }
}

export default class Parent extends View {
  init(_props, cx) {
    this.renders = 0;
    this.shared = { label: "before" };
    this.child = cx.new(Child, { shared: this.shared });
  }
  render() {
    this.renders += 1;
    return v_flex()
      .child(
        Checkbox.new("notify-child")
          .on_change((_checked, cx) => {
            this.shared.label = "after";
            cx.notify(this.child);
            cx.notify(this.child);
          })
          .child(`parent renders:${this.renders}`),
      )
      .child(this.child);
  }
}
"#;
    let view_type = runtime
        .load_source("targeted-notify.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let parent = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate parent");

    draw(&mut context, &parent);
    let child = context.update(|_, cx| {
        let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find_map(|node| match node.component() {
                Some(crate::spec::Component::ChildView(child)) => Some(child.view().clone()),
                _ => None,
            })
            .expect("retained child entity")
    });
    let callback = context.update(|_, cx| {
        let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find(|node| {
                matches!(
                    node.component(),
                    Some(crate::spec::Component::Checkbox(id)) if id == "notify-child"
                )
            })
            .and_then(|node| {
                node.ops().iter().find_map(|op| match op {
                    crate::spec::SpecOp::Callback("on_change", id) => Some(*id),
                    _ => None,
                })
            })
            .expect("notify callback")
    });
    let before = runtime.metrics().read();

    context.update(|window, cx| runtime.dispatch_change(callback, true, window, cx));
    draw(&mut context, &parent);

    let delta = runtime.metrics().read().since(&before);
    assert_eq!(delta.script_renders(), 1, "two notifications coalesce");
    let parent_tree = context.update(|_, cx| {
        parent
            .read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(parent_tree.contains("parent renders:1"), "{parent_tree}");
    let child_tree = context.update(|_, cx| {
        child
            .read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        child_tree.contains("child:after:renders=2:updates=0"),
        "{child_tree}"
    );
}

#[gpui::test]
fn targeted_notify_rejects_malformed_and_released_entities(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View } from "sitka-gpui";
import { v_flex, Checkbox } from "gpui-base";

class Child extends View { render() { return "child"; } }

export default class Parent extends View {
  init(_props, cx) {
    this.child = cx.new(Child);
    this.showChild = true;
    this.error = "none";
  }
  render() {
    return v_flex()
      .child(Checkbox.new("malformed").on_change((_checked, cx) => {
        try { cx.notify({}); }
        catch (error) { this.error = error.message; cx.notify(); }
      }))
      .child(Checkbox.new("released").on_change((_checked, cx) => {
        this.showChild = false;
        this.child.release();
        try { cx.notify(this.child); }
        catch (error) { this.error = error.message; cx.notify(); }
      }))
      .child(this.error)
      .children(this.showChild ? [this.child] : []);
  }
}
"#;
    let view_type = runtime
        .load_source("targeted-notify-errors.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let parent = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate parent");
    draw(&mut context, &parent);

    let callback = |target: &str, context: &mut VisualTestContext| {
        context.update(|_, cx| {
            let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
            (0..snapshot.len() as u32)
                .filter_map(|id| snapshot.arena().node(id))
                .find(|node| {
                    matches!(
                        node.component(),
                        Some(crate::spec::Component::Checkbox(id)) if id == target
                    )
                })
                .and_then(|node| {
                    node.ops().iter().find_map(|op| match op {
                        crate::spec::SpecOp::Callback("on_change", id) => Some(*id),
                        _ => None,
                    })
                })
                .expect("targeted notify error callback")
        })
    };
    let tree = |context: &mut VisualTestContext| {
        context.update(|_, cx| {
            parent
                .read(cx)
                .snapshot()
                .map(crate::RenderSnapshot::debug_tree)
                .unwrap_or_default()
        })
    };

    let malformed = callback("malformed", &mut context);
    context.update(|window, cx| runtime.dispatch_change(malformed, true, window, cx));
    draw(&mut context, &parent);
    assert!(tree(&mut context).contains("expects an Entity"));

    let released = callback("released", &mut context);
    context.update(|window, cx| runtime.dispatch_change(released, true, window, cx));
    draw(&mut context, &parent);
    let released_tree = tree(&mut context);
    assert!(
        released_tree.contains("expects a live Entity"),
        "{released_tree}"
    );
}

/// Checks that a nested `with_js` call during child construction leaves later
/// operations in the queue. The first update must follow creation, and each
/// grandchild must belong to the child that requested it in `init`.
#[gpui::test]
fn nested_view_operations_from_one_job_are_fifo_and_keep_descendant_ownership(
    cx: &mut TestAppContext,
) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex, Checkbox } from "gpui-base";

class Grandchild extends View {
  render() { return "grandchild"; }
}

class Child extends View {
  init(props, cx) {
    this.label = props.label;
    this.grandchild = cx.new(Grandchild);
  }
  update(props) { this.label = props.label; }
  render() {
    return v_flex().child(this.label).child(this.grandchild);
  }
}

export default class Parent extends View {
  init(_props, cx) {
    this.first = cx.new(Child, { label: "first" });
    this.first.set_props({ label: "updated" });
    this.second = cx.new(Child, { label: "second" });
  }
  render(cx) {
    return v_flex()
      .child(Checkbox.new("release-first").on_change(() => this.first.release()))
      .child(this.first)
      .child(this.second);
  }
}
"#;
    let view_type = runtime
        .load_source("nested-view-fifo.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let parent = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("the queued creates and update must apply in source order");

    draw(&mut context, &parent);
    let children = context.update(|_, cx| {
        let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .filter_map(|node| match node.component() {
                Some(crate::spec::Component::ChildView(child)) => Some(child.view().clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(children.len(), 2);
    let trees = context.update(|_, cx| {
        children
            .iter()
            .map(|child| {
                child
                    .read(cx)
                    .snapshot()
                    .map(crate::RenderSnapshot::debug_tree)
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
    });
    assert!(trees[0].contains("updated"), "first child: {}", trees[0]);
    assert!(trees[1].contains("second"), "second child: {}", trees[1]);
    assert_eq!(
        runtime.entities().len(),
        4,
        "two children and their two owned grandchildren must be retained"
    );

    let release = context.update(|_, cx| {
        let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find(|node| {
                matches!(
                    node.component(),
                    Some(crate::spec::Component::Checkbox(id)) if id == "release-first"
                )
            })
            .and_then(|node| {
                node.ops().iter().find_map(|op| match op {
                    crate::spec::SpecOp::Callback("on_change", id) => Some(*id),
                    _ => None,
                })
            })
            .expect("release callback")
    });
    context.update(|window, cx| runtime.dispatch_change(release, true, window, cx));
    assert_eq!(
        runtime.entities().len(),
        2,
        "releasing the first child must release its grandchild, not its sibling subtree"
    );
    assert!(context.update(|_, cx| children[0].read(cx).snapshot().is_none()));
    assert!(context.update(|_, cx| children[1].read(cx).snapshot().is_some()));
}

/// Requests a release from a promise while the runtime is creating the child.
/// The release must run after creation finishes or it will miss the new entity
/// and leave it alive.
#[gpui::test]
fn a_release_during_nested_view_creation_retires_the_candidate(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
class Child extends View { render() { return "child"; } }
export default class Parent extends View {
  init(_props, cx) {
    this.released = false;
    this.child = cx.new(Child);
    Promise.resolve().then(() => { this.released = this.child.release(); });
  }
  render(cx) { return `released:${this.released}`; }
}
"#;
    let view_type = runtime
        .load_source("nested-view-in-flight-release.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let parent = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate parent");

    draw(&mut context, &parent);
    let tree = context.update(|_, cx| {
        parent
            .read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(tree.contains("released:true"), "{tree}");
    assert!(runtime.entities().is_empty(), "the candidate remained live");
}

/// Checks that a failed update leaves the live child unchanged. The runtime
/// updates an isolated instance and uses a checkpoint to roll back entities
/// and tasks created by the update or its continuations.
#[gpui::test]
fn failed_nested_update_rolls_back_script_fields_entities_and_tasks(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex, Checkbox, InputState } from "gpui-base";

class Child extends View {
  init() {
    this.callback = () => {};
    this.callback.label = "callable-good";
    this.state = { label: "good", clicks: 0 };
  }
  update(props) {
    this.state.label = props.label;
    this.state.partial = "must disappear";
    this.callback.label = "callable-bad";
    this.input = InputState.new({ value: "must roll back" });
    this.tick = cx.timer.every(60_000, () => {});
    Promise.resolve().then(() => {
      this.later = InputState.new({ value: "causal rollback" });
    });
    throw new Error("reject update");
  }
  render(cx) {
    return Checkbox.new("child-after-failure")
      .on_change((_checked, cx) => { this.state.clicks += 1; cx.notify(); })
      .child(`${this.state.label}:${this.state.clicks}:${this.state.partial ?? "clean"}:${this.callback.label}`);
  }
}

export default class Parent extends View {
  init(_props, cx) { this.child = cx.new(Child); }
  render(cx) {
    return v_flex()
      .child(Checkbox.new("fail-update").on_change(() => {
        this.child.set_props({ label: "half committed" });
      }))
      .child(this.child);
  }
}
"#;
    let view_type = runtime
        .load_source("nested-update-rollback.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let parent = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate parent");
    draw(&mut context, &parent);
    let child = context.update(|_, cx| {
        let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find_map(|node| match node.component() {
                Some(crate::spec::Component::ChildView(child)) => Some(child.view().clone()),
                _ => None,
            })
            .expect("child")
    });
    let change =
        |context: &mut VisualTestContext, view: &gpui::Entity<ScriptView>, target: &str| {
            context.update(|_, cx| {
                let snapshot = view.read(cx).snapshot().expect("snapshot");
                (0..snapshot.len() as u32)
                    .filter_map(|id| snapshot.arena().node(id))
                    .find(|node| {
                        matches!(
                            node.component(),
                            Some(crate::spec::Component::Checkbox(id)) if id == target
                        )
                    })
                    .and_then(|node| {
                        node.ops().iter().find_map(|op| match op {
                            crate::spec::SpecOp::Callback("on_change", id) => Some(*id),
                            _ => None,
                        })
                    })
                    .expect("change callback")
            })
        };
    let retained_before = runtime.entities().len();
    let aliases_before = runtime.nested_view_alias_count();
    let tasks_before = crate::engine::quickjs::task_count();
    let fail = change(&mut context, &parent, "fail-update");
    context.update(|window, cx| runtime.dispatch_change(fail, true, window, cx));
    assert_eq!(runtime.entities().len(), retained_before);
    assert_eq!(runtime.nested_view_alias_count(), aliases_before);
    assert_eq!(crate::engine::quickjs::task_count(), tasks_before);

    // Rebuild with the old callback to expose any partial changes to the
    // live object.
    let refresh = change(&mut context, &child, "child-after-failure");
    context.update(|window, cx| runtime.dispatch_change(refresh, true, window, cx));
    draw(&mut context, &parent);
    let tree = context.update(|_, cx| {
        child
            .read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("good:1:clean:callable-good"),
        "failed update leaked into child: {tree}"
    );
}

/// Checks that sharing a runtime doesn't let one application use another's
/// retained view tokens to mount, update, or release a child.
#[gpui::test]
fn nested_view_tokens_reject_foreign_application_mount_update_and_release(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let root = std::env::temp_dir().join(format!(
        "gpui-shell-nested-token-provenance-{}",
        std::process::id()
    ));
    let victim_dir = root.join("victim");
    let attacker_dir = root.join("attacker");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&victim_dir).expect("victim directory");
    std::fs::create_dir_all(&attacker_dir).expect("attacker directory");
    std::fs::write(
        victim_dir.join("main.js"),
        r#"import { div, View } from "sitka-gpui";
class Child extends View {
  init(props) { this.label = props.label; }
  update(props) { this.label = props.label; }
  render() { return this.label; }
}
export default class Victim extends View {
  init(_props, cx) { this.child = cx.new(Child, { label: "victim-intact" }); }
  render() { return this.child; }
}"#,
    )
    .expect("victim source");
    std::fs::write(
        attacker_dir.join("main.js"),
        r#"import { div, View } from "sitka-gpui";
export default class Attacker extends View {
  init() {
    this.results = [];
    try { globalThis.__view_set_props(0, { label: "stolen" }); this.results.push("updated"); }
    catch (_) { this.results.push("update-refused"); }
    try { globalThis.__view_release(0); this.results.push("released"); }
    catch (_) { this.results.push("release-refused"); }
  }
  render(cx) {
    try { globalThis.__child_view(0); this.results.push("mounted"); }
    catch (_) { this.results.push("mount-refused"); }
    return this.results.join(",");
  }
}"#,
    )
    .expect("attacker source");

    let victim_type = runtime
        .load_app(&victim_dir, "main.js")
        .expect("load victim");
    let attacker_type = runtime
        .load_app(&attacker_dir, "main.js")
        .expect("load attacker");
    let victim_policy = Rc::new(Policy::default());
    let attacker_policy = Rc::new(Policy::default());
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let victim = context
        .update(|window, cx| {
            runtime.instantiate_view_with_policy(&victim_type, victim_policy.clone(), window, cx)
        })
        .expect("instantiate victim");
    draw(&mut context, &victim);
    let victim_child = context.update(|_, cx| {
        let snapshot = victim.read(cx).snapshot().expect("victim snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find_map(|node| match node.component() {
                Some(crate::spec::Component::ChildView(child)) => Some(child.view().clone()),
                _ => None,
            })
            .expect("victim child")
    });
    let attacker = context
        .update(|window, cx| {
            runtime.instantiate_view_with_policy(
                &attacker_type,
                attacker_policy.clone(),
                window,
                cx,
            )
        })
        .expect("foreign operations must be synchronously catchable");
    draw(&mut context, &attacker);
    let tree = |view: &gpui::Entity<ScriptView>, context: &mut VisualTestContext| {
        context.update(|_, cx| {
            view.read(cx)
                .snapshot()
                .map(crate::RenderSnapshot::debug_tree)
                .unwrap_or_default()
        })
    };
    assert!(tree(&victim_child, &mut context).contains("victim-intact"));
    let attacker_tree = tree(&attacker, &mut context);
    assert!(attacker_tree.contains("update-refused"), "{attacker_tree}");
    assert!(attacker_tree.contains("release-refused"), "{attacker_tree}");
    assert!(attacker_tree.contains("mount-refused"), "{attacker_tree}");
    let _ = std::fs::remove_dir_all(root);
}

/// Checks that releasing a child retires the entire subtree without unmounting
/// the parent. Cleanup covers typed records, opaque aliases, tasks, callbacks,
/// and snapshots retained for earlier frames.
#[gpui::test]
fn public_nested_release_retires_descendants_callbacks_tasks_snapshots_and_aliases(
    cx: &mut TestAppContext,
) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex, Checkbox, InputState } from "gpui-base";
class Grandchild extends View {
  init(_props, cx) {
    this.input = InputState.new({ value: "grandchild" });
    this.tick = cx.timer.every(60_000, () => {});
  }
  render() { return Checkbox.new("grandchild-event").on_change(() => {}).child("grandchild"); }
}
class Child extends View {
  init(_props, cx) {
    this.input = InputState.new({ value: "child" });
    this.tick = cx.timer.every(60_000, () => {});
    this.grandchild = cx.new(Grandchild);
  }
  render() {
    return v_flex()
      .child(Checkbox.new("child-event").on_change(() => {}).child("child"))
      .child(this.grandchild);
  }
}
export default class Parent extends View {
  init(_props, cx) { this.child = cx.new(Child); }
  render(cx) {
    return v_flex()
      .child(Checkbox.new("release-subtree").on_change(() => this.child.release()))
      .child(this.child);
  }
}
"#;
    let baseline_tasks = crate::engine::quickjs::task_count();
    let view_type = runtime
        .load_source("nested-public-release-cleanup.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let parent = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate parent");
    draw(&mut context, &parent);
    let child = context.update(|_, cx| {
        let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find_map(|node| match node.component() {
                Some(crate::spec::Component::ChildView(child)) => Some(child.view().clone()),
                _ => None,
            })
            .expect("child")
    });
    let grandchild = context.update(|_, cx| {
        let snapshot = child.read(cx).snapshot().expect("child snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find_map(|node| match node.component() {
                Some(crate::spec::Component::ChildView(child)) => Some(child.view().clone()),
                _ => None,
            })
            .expect("grandchild")
    });
    assert_eq!(runtime.entities().len(), 4);
    assert_eq!(runtime.nested_view_alias_count(), 2);
    assert_eq!(crate::engine::quickjs::task_count(), baseline_tasks + 2);
    assert_eq!(runtime.live_callbacks(), 3);

    let release = context.update(|_, cx| {
        let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find(|node| {
                matches!(
                    node.component(),
                    Some(crate::spec::Component::Checkbox(id)) if id == "release-subtree"
                )
            })
            .and_then(|node| {
                node.ops().iter().find_map(|op| match op {
                    crate::spec::SpecOp::Callback("on_change", id) => Some(*id),
                    _ => None,
                })
            })
            .expect("release callback")
    });
    context.update(|window, cx| runtime.dispatch_change(release, true, window, cx));

    assert!(runtime.entities().is_empty());
    assert_eq!(runtime.nested_view_alias_count(), 0);
    assert_eq!(crate::engine::quickjs::task_count(), baseline_tasks);
    assert_eq!(
        runtime.live_callbacks(),
        1,
        "only the still-mounted parent's release callback may remain live"
    );
    assert!(context.update(|_, cx| child.read(cx).snapshot().is_none()));
    assert!(context.update(|_, cx| grandchild.read(cx).snapshot().is_none()));
}

/// Triggers a child render failure. As with the root, the runtime should record
/// the error and keep the last good snapshot. The parent shouldn't rebuild.
#[gpui::test]
fn child_render_failure_preserves_its_previous_good_snapshot(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex, Checkbox } from "gpui-base";
class Child extends View {
  init() { this.fail = false; }
  render(cx) {
    if (this.fail) throw new Error("child render rejected");
    return Checkbox.new("break-child")
      .on_change((_checked, cx) => { this.fail = true; cx.notify(); })
      .child("last good child");
  }
}
export default class Parent extends View {
  init(_props, cx) { this.renders = 0; this.child = cx.new(Child); }
  render(cx) {
    this.renders += 1;
    return v_flex().child(`parent:${this.renders}`).child(this.child);
  }
}
"#;
    let view_type = runtime
        .load_source("nested-child-render-failure.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let parent = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate parent");
    draw(&mut context, &parent);
    let child = context.update(|_, cx| {
        let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find_map(|node| match node.component() {
                Some(crate::spec::Component::ChildView(child)) => Some(child.view().clone()),
                _ => None,
            })
            .expect("child")
    });
    let previous = context.update(|_, cx| {
        child
            .read(cx)
            .snapshot()
            .expect("good child snapshot")
            .debug_tree()
    });
    let callback = context.update(|_, cx| {
        let snapshot = child.read(cx).snapshot().expect("child snapshot");
        (0..snapshot.len() as u32)
            .filter_map(|id| snapshot.arena().node(id))
            .find_map(|node| {
                node.ops().iter().find_map(|op| match op {
                    crate::spec::SpecOp::Callback("on_change", id) => Some(*id),
                    _ => None,
                })
            })
            .expect("child callback")
    });
    context.update(|window, cx| runtime.dispatch_change(callback, true, window, cx));
    draw(&mut context, &parent);

    context.update(|_, cx| {
        let child = child.read(cx);
        assert_eq!(
            child.snapshot().map(crate::RenderSnapshot::debug_tree),
            Some(previous)
        );
        assert!(
            child
                .build_error()
                .is_some_and(|error| error.contains("child render rejected"))
        );
        let parent = parent.read(cx);
        let tree = parent
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default();
        assert!(tree.contains("parent:1"), "parent rebuilt: {tree}");
    });
}

#[gpui::test]
fn a_released_nested_view_cannot_be_mounted_again(cx: &mut TestAppContext) {
    let message = nested_view_build_error(
        cx,
        "released-nested-view.js",
        r#"
import { div, View } from "sitka-gpui";
class Child extends View { render() { return "child"; } }
export default class Parent extends View {
  init(_props, cx) {
    this.child = cx.new(Child);
    if (!this.child.release()) throw new Error("the live child was not released");
  }
  render() { return this.child; }
}
"#,
    );
    assert!(message.contains("released"), "unexpected error: {message}");
}

#[gpui::test]
fn a_nested_view_handle_can_only_be_mounted_once_per_snapshot(cx: &mut TestAppContext) {
    let message = nested_view_build_error(
        cx,
        "duplicate-nested-view.js",
        r#"
import { div, View } from "sitka-gpui";
import { v_flex } from "gpui-base";
class Child extends View { render() { return "child"; } }
export default class Parent extends View {
  init(_props, cx) { this.child = cx.new(Child); }
  render(cx) {
    return v_flex().child(this.child).child(this.child);
  }
}
"#,
    );
    assert!(
        message.contains("once") && message.contains("snapshot"),
        "unexpected error: {message}"
    );
}

#[gpui::test]
fn nested_view_creation_rejects_constructible_non_view_functions(cx: &mut TestAppContext) {
    let message = nested_view_build_error(
        cx,
        "nested-view-class-contract.js",
        r#"
import { div, View } from "sitka-gpui";
function ConstructibleButNotAView() {}
export default class Parent extends View {
  render(cx) {
    cx.new(ConstructibleButNotAView);
    return "parent";
  }
}
"#,
    );
    assert!(
        message.contains("expects a View subclass"),
        "unexpected class validation error: {message}"
    );
}

/// Checks that constructor and `init` errors reach Rust synchronously. The
/// runtime can't drain the queue recursively inside the native call, so the
/// enclosing host call reports the failure. The runtime must also release
/// anything the failed creation retained.
#[gpui::test]
fn public_nested_constructor_failure_reaches_the_host_boundary_and_rolls_back(
    cx: &mut TestAppContext,
) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { InputState } from "gpui-base";
class Child extends View {
  // `init` is where a view is handed a context, so it is where a view that
  // allocates can allocate. A `constructor` has none, which is the point of
  // this fixture: the rollback still has to reach what it made.
  init(_props, cx) {
    this.input = InputState.new({ value: "constructor allocation" });
    this.tick = cx.timer.every(60_000, () => {});
    throw new Error("child constructor rejected");
  }
  render() { return "unreachable"; }
}
export default class Parent extends View {
  init(_props, cx) { this.child = cx.new(Child); }
  render(cx) { return "parent"; }
}
"#;
    let tasks = crate::engine::quickjs::task_count();
    let view_type = runtime
        .load_source("nested-public-constructor-failure.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let error = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect_err("the enclosing host entry must report constructor failure");
    assert!(
        error.to_string().contains("child constructor rejected"),
        "{error}"
    );
    assert!(runtime.entities().is_empty());
    assert_eq!(runtime.nested_view_alias_count(), 0);
    assert_eq!(crate::engine::quickjs::task_count(), tasks);
}

#[gpui::test]
fn nested_view_creation_updates_and_release_are_rejected_during_render(cx: &mut TestAppContext) {
    let creation = nested_view_build_error(
        cx,
        "nested-view-created-in-render.js",
        r#"
import { div, View } from "sitka-gpui";
class Child extends View { render(cx) { return "child"; } }
export default class Parent extends View {
  render(cx) {
    cx.new(Child);
    return "parent";
  }
}
"#,
    );
    assert!(
        creation.contains("cx.new") && creation.contains("during render"),
        "unexpected creation error: {creation}"
    );

    let update = nested_view_build_error(
        cx,
        "nested-view-updated-in-render.js",
        r#"
import { div, View } from "sitka-gpui";
class Child extends View { render() { return "child"; } }
export default class Parent extends View {
  init(_props, cx) { this.child = cx.new(Child); }
  render() {
    this.child.set_props({ value: 2 });
    return "parent";
  }
}
"#,
    );
    assert!(
        update.contains("set_props") && update.contains("during render"),
        "unexpected update error: {update}"
    );

    let release = nested_view_build_error(
        cx,
        "nested-view-released-in-render.js",
        r#"
import { div, View } from "sitka-gpui";
class Child extends View { render() { return "child"; } }
export default class Parent extends View {
  init(_props, cx) { this.child = cx.new(Child); }
  render(cx) {
    this.child.release();
    return "parent";
  }
}
"#,
    );
    assert!(
        release.contains("release") && release.contains("during render"),
        "unexpected release error: {release}"
    );
}

/// Catches errors in the JavaScript layout callback and publishes the messages
/// in the next parent snapshot. Each message should identify the layout phase
/// rather than render.
#[gpui::test]
fn nested_view_creation_updates_and_release_name_the_layout_phase(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex, v_virtual_list, Button } from "gpui-base";
class Child extends View { render() { return "child"; } }
export default class Parent extends View {
  init(_props, cx) {
    this.child = cx.new(Child);
    this.errors = [];
  }
  render(cx) {
    return v_flex()
      .w(300)
      .h(80)
      .child(Button.new("publish").h(40).on_click((_event, cx) => cx.notify()).child(this.errors.join(" | ")))
      .child(v_virtual_list("rows", 1, 40, (index) => String(index), (_range, cx) => {
        this.errors = [];
        // The renderer's own `cx`, not the render pass's: the outer one names a
        // call the nested layout scope has already replaced.
        try { cx.new(Child); } catch (error) { this.errors.push(String(error)); }
        try { this.child.set_props({ value: 2 }); } catch (error) { this.errors.push(String(error)); }
        try { this.child.release(); } catch (error) { this.errors.push(String(error)); }
        return ["row"];
      }));
  }
}
"#;
    let view_type = runtime
        .load_source("nested-view-layout-phase.js", source)
        .expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let parent = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate parent");
        RootedScriptView(parent)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let parent = window
        .root(&mut context)
        .expect("parent view")
        .read_with(&context, |root, _| root.0.clone());
    context.simulate_click(point(px(20.), px(20.)), Modifiers::default());
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = context.update(|_, cx| {
        parent
            .read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(tree.contains("cx.new"), "creation error missing: {tree}");
    assert!(tree.contains("set_props"), "update error missing: {tree}");
    assert!(tree.contains("release"), "release error missing: {tree}");
    assert!(tree.matches("during layout").count() >= 3, "{tree}");
}

fn nested_view_build_error(cx: &mut TestAppContext, name: &str, source: &str) -> String {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let view_type = runtime.load_source(name, source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let parent = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate parent");
    draw(&mut context, &parent);
    context.update(|_, cx| {
        parent
            .read(cx)
            .build_error()
            .expect("the nested-view call must fail where it was written")
            .to_owned()
    })
}

struct Empty;

/// A window root that draws an existing script view without wrapping its
/// retained state.
struct RootedScriptView(gpui::Entity<ScriptView>);

impl gpui::Render for RootedScriptView {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        self.0.clone()
    }
}

impl gpui::Render for Empty {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div()
    }
}

use std::ops::Deref;

#[gpui::test]
fn the_bundled_example_application_loads_and_renders(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    // Load the application from the README quickstart.
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../examples/js_todolist")
        .canonicalize()
        .expect("example directory");

    let view_type = runtime
        .load_app(&directory, "main.js")
        .expect("load example");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context.update(|window, cx| {
        runtime
            .render_to_spec(&object, None, window, cx)
            .expect("render")
    });

    assert!(tree.contains("Button"), "example has no button: {tree}");
    assert!(tree.contains("text"), "example has no text: {tree}");
}

#[gpui::test]
fn state_styles_reuse_the_ordinary_style_methods(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let source = r#"
import { View, div } from "sitka-gpui";
import { Button } from "gpui-base";

export default class Styled extends View {
  render(cx) {
    return div()
      .hover((el) => el.bg(`#eff6ff`))
      .child(
        Button.new("go")
          .bg(`#2563eb`)
          .hover((el) => el.opacity(0.9))
          .active((el) => el.opacity(0.8))
          .child("Go"),
      );
  }
}
"#;

    let view_type = runtime.load_source("styled", source).expect("load");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context.update(|window, cx| {
        runtime
            .render_to_spec(&object, None, window, cx)
            .expect("render")
    });

    assert!(tree.contains(":hover(.bg"), "hover not recorded: {tree}");
    assert!(
        tree.contains(":active(.opacity"),
        "active not recorded: {tree}"
    );
}

#[gpui::test]
fn transition_declarations_survive_the_script_render(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let source = r#"
import { View, div } from "sitka-gpui";

export default class Motion extends View {
  render() {
    return div()
      .id("sidebar")
      .w(320)
      .transition("width", { duration: 180, delay: 20, easing: "ease-out" });
  }
}
"#;

    let view_type = runtime.load_source("motion", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context.update(|window, cx| {
        runtime
            .render_to_spec(&object, None, window, cx)
            .expect("render")
    });

    assert!(
        tree.contains(":transition(width, 180ms, 20ms, ease-out)"),
        "the native motion target and policy were not retained in the snapshot: {tree}"
    );
}

#[gpui::test]
fn native_overflow_scroll_behaviors_survive_script_render_and_materialize(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class ScrollableQuotes extends View {
  render() {
    return v_flex()
      .child(v_flex().id("both").size(80).overflow_scroll().child("Both"))
      .child(v_flex().id("horizontal").size(80).overflow_x_scroll().child("Horizontal"))
      .child(v_flex().id("watchlist-quotes").h(120).overflow_y_scroll()
        .children(Array.from({ length: 30 }, (_, index) => `Quote ${index}`)))
      .child(v_flex().id("bar-both").size(80).overflow_scrollbar().child("Both bars"))
      .child(v_flex().id("bar-horizontal").size(80).overflow_x_scrollbar().child("Horizontal bar"))
      .child(v_flex().id("bar-vertical").h(120).overflow_y_scrollbar()
        .children(Array.from({ length: 30 }, (_, index) => `Bar quote ${index}`)));
  }
}
"#;

    let view_type = runtime.load_source("scroll-y", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("native overflow scroll methods must be supported behaviors");
    for behavior in [
        "overflow_scroll",
        "overflow_x_scroll",
        "overflow_y_scroll",
        "overflow_scrollbar",
        "overflow_x_scrollbar",
        "overflow_y_scrollbar",
    ] {
        assert!(
            tree.contains(&format!(":{behavior}")),
            "missing {behavior}: {tree}"
        );
    }
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
}

/// Pairs a `Scrollbar` with a scroll area using only their shared ID.
#[gpui::test]
fn a_scrollbar_drives_the_scroll_area_that_shares_its_name(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { Scrollbar, v_flex } from "gpui-base";

export default class Watchlist extends View {
  render() {
    return v_flex()
      .relative()
      .h(120)
      .child(
        v_flex().id("watchlist").size_full().overflow_y_scroll()
          .children(Array.from({ length: 40 }, (_, index) => `Quote ${index}`)))
      .child(
        Scrollbar.vertical("watchlist")
          .mode("always")
          .viewport_from_layout()
          .absolute()
          .inset_0());
  }
}
"#;
    let view_type = runtime.load_source("scrollbar", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("Scrollbar must be a supported component");

    assert!(
        tree.contains("Scrollbar \"watchlist\""),
        "missing scrollbar: {tree}"
    );
    assert!(
        tree.contains(":axis"),
        "`Scrollbar.vertical` narrows the axis, so the description must carry it: {tree}"
    );
    assert!(
        tree.contains(":mode") && tree.contains(":viewport_from_layout"),
        "the show mode and the layout viewport must survive into the description: {tree}"
    );

    // The first layout registers the scroll position under `watchlist`. The
    // bar can report a missing area only on the next frame.
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
    draw(&mut context, &view);
}

/// Checks that the description records each tab's selection state and activation
/// handler. The script owns the selection, not the tab list.
#[gpui::test]
fn a_tab_list_carries_selection_in_and_activation_out(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { Tabs, Tab } from "gpui-base";

export default class Settings extends View {
  init() { this.tab = 0; }
  render(cx) {
    const names = ["Account", "Network"];
    return Tabs.new("settings").children(
      names.map((name, index) =>
        Tab.new(`settings-${index}`)
          .selected(index === this.tab)
          .disabled(index === 1)
          .accessibility_label(name)
          .set_position(index + 1, names.length)
          .on_click((_event, cx) => { this.tab = index; cx.notify(); })
          .child(name)));
  }
}
"#;
    let view_type = runtime.load_source("tabs", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("Tabs and Tab must be supported components");

    assert!(
        tree.contains("Tabs \"settings\""),
        "missing tab list: {tree}"
    );
    assert!(
        tree.contains("Tab \"settings-0\""),
        "missing first tab: {tree}"
    );
    assert!(
        tree.contains(":set_position"),
        "the announced position must survive into the description: {tree}"
    );
    assert!(
        tree.contains(":selected"),
        "selection is controlled, so it must be described: {tree}"
    );
    assert!(
        tree.contains(":on_click"),
        "activation is reported back, so the handler must be described: {tree}"
    );

    // Draw the tabs to apply state styles to each `Stateful<Div>`.
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
}

/// Checks that a logarithmic range reaching zero raises a script `TypeError`
/// before it can trigger an assertion in Base.
#[gpui::test]
fn a_logarithmic_slider_that_reaches_zero_is_refused_rather_than_asserted(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { SliderState } from "gpui-base";

export default class Gain extends View {
  init() { this.gain = SliderState.new({ min: 0, max: 1000, scale: "logarithmic" }); }
  render(cx) { return "unreachable"; }
}
"#;
    let view_type = runtime.load_source("gain", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    let Err(error) = context.update(|window, cx| runtime.instantiate(&view_type, window, cx))
    else {
        panic!("a logarithmic scale cannot start at zero");
    };
    assert!(
        error.to_string().contains("logarithmic"),
        "the error has to name what is wrong: {error}"
    );
}

/// Passes two finite `f64` bounds above `f32::MAX` to a logarithmic slider.
/// The shell must reject them before converting to Base's `f32`. Otherwise both
/// would become infinity and trigger an assertion.
#[gpui::test]
fn a_slider_rejects_numbers_that_do_not_fit_its_native_representation(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { SliderState } from "gpui-base";

export default class Gain extends View {
  init() { this.gain = SliderState.new({ min: 1e100, max: 2e100, scale: "logarithmic" }); }
  render(cx) { return "unreachable"; }
}
"#;
    let view_type = runtime.load_source("huge-gain", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        context.update(|window, cx| runtime.instantiate(&view_type, window, cx))
    }));
    let result = result.expect("a script number must not reach Base as infinity and panic");
    let error = result.expect_err("a number outside f32 must be a script error");
    assert!(
        error.to_string().contains("native slider"),
        "the error must explain the representable boundary: {error}"
    );
}

/// Builds a slider, track, indicator, and thumb in JavaScript. The shell
/// positions the thumb. A drag updates native state without running the script,
/// so the next frame must read the new value from that state.
#[gpui::test]
fn a_slider_is_composed_by_the_script_and_positioned_by_the_shell(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { SliderState, Slider, SliderTrack, SliderIndicator, SliderThumb, v_flex } from "gpui-base";

export default class Volume extends View {
  init(_props, cx) {
    this.volume = SliderState.new({ min: 0, max: 100, step: 5, value: 40 });
    this.volume.on("change", (value, cx) => { this.latest = value; cx.notify(); });
  }
  render(cx) {
    return v_flex()
      .child(`${this.volume.value()} of ${this.volume.max_value()}`)
      .child(
        Slider.new(this.volume).child(
          SliderTrack.new(this.volume).flex().items_center().h(24).w_full().child(
            SliderIndicator.new(this.volume)
              .relative()
              .w_full()
              .h(6)
              .bg(`#e5e7eb`)
              .range_style((fill) => fill.bg(`#2563eb`))
              .child(SliderThumb.new(this.volume).size(16).bg(`#2563eb`)),
          ),
        ),
      );
  }
}
"#;
    let view_type = runtime.load_source("slider", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("Slider and its three parts must be supported components");

    for part in [
        "Slider #",
        "SliderTrack #",
        "SliderIndicator #",
        "SliderThumb #",
    ] {
        assert!(tree.contains(part), "missing {part}: {tree}");
    }
    assert!(
        tree.contains(":range_style("),
        "the fill is declared as a style, not described as an element: {tree}"
    );
    // The script can read the value to display it beside the slider.
    assert!(
        tree.contains("40 of 100"),
        "the state must be readable: {tree}"
    );
    // Recording a position would freeze the thumb at the last scripted value.
    for frozen in [".left[", ".bottom[", ".absolute"] {
        assert!(
            !tree.contains(frozen),
            "the description must carry no slider geometry, found `{frozen}`: {tree}"
        );
    }

    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime.clone(), object)));
    draw(&mut context, &view);
    let renders = runtime.metrics().read().script_renders();

    // Changing the native value should update the slider geometry and the
    // announced value without another script render.
    let state = runtime
        .entities()
        .first_slider()
        .expect("the script's slider state");
    context.update(|window, cx| {
        state.update(cx, |state, cx| state.set_value(80.0f32, window, cx));
    });
    draw(&mut context, &view);

    assert_eq!(
        runtime.metrics().read().script_renders(),
        renders,
        "moving a slider must repaint without re-entering the script"
    );
}

/// Checks the editor slot and both step button slots on `NumberInput`. Base
/// supplies unstyled step buttons and a frame without an editor. The same
/// `InputState` used by text fields holds the value, step, bounds, and mask.
#[gpui::test]
fn a_number_input_carries_three_slots_over_a_plain_input_state(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { NumberInput, InputState, h_flex } from "gpui-base";

export default class Quantity extends View {
  init() {
    this.state = InputState.new({ value: "1" });
    this.state.set_step(1);
    this.state.set_min(0);
    this.state.set_max(10);
    this.stepped = null;
  }
  render(cx) {
    return NumberInput.new(this.state)
      .decrement_button(h_flex().w(20).child("-"))
      .increment_button(h_flex().w(20).child("+"))
      .input(h_flex().flex_1())
      .controls_right()
      .on_step((action, cx) => { this.stepped = action; cx.notify(); });
  }
}
"#;
    let view_type = runtime.load_source("quantity", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("NumberInput must be a supported component");

    assert!(tree.contains("NumberInput #"), "missing the root: {tree}");
    for slot in ["@input", "@decrement_button", "@increment_button"] {
        assert!(
            tree.contains(slot),
            "a slot element is rendered by the component and never as a child, so {slot} must \
             survive into the description: {tree}"
        );
    }
    assert!(
        tree.contains(":controls_right"),
        "where the buttons go is the script's choice, so it must be described: {tree}"
    );
    assert!(
        tree.contains(":on_step(fn)"),
        "stepping is reported back, so the handler must be described: {tree}"
    );

    // The shell applies each button slot to a `Button` built by Base instead
    // of creating a separate element. Drawing exercises that step.
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
}

/// Checks that the binding rejects zero cells and reports the valid range of
/// 1 to 64. Base doesn't enforce those limits. An empty code accepts no input,
/// and an excessive length could force layout of thousands of cells.
#[gpui::test]
fn an_otp_length_outside_the_usable_range_is_refused(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { OtpState } from "gpui-base";

export default class Code extends View {
  init() { this.code = OtpState.new(0); }
  render(cx) { return "unreachable"; }
}
"#;
    let view_type = runtime.load_source("code", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    let Err(error) = context.update(|window, cx| runtime.instantiate(&view_type, window, cx))
    else {
        panic!("a code with no cells is not a code");
    };
    assert!(
        error.to_string().contains("between 1 and 64"),
        "the error has to name the range: {error}"
    );
}

/// Styles OTP cells in the script and leaves the digits to the shell. Recording
/// the digits in the description would leave them stale until the next script
/// render.
#[gpui::test]
fn an_otp_input_is_styled_by_the_script_and_filled_by_the_shell(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { OtpState, OtpInput, v_flex } from "gpui-base";

export default class Code extends View {
  init(_props, cx) {
    this.code = OtpState.new(6);
    this.code.on("change", (event, cx) => { this.done = true; cx.notify(); });
  }
  render(cx) {
    return v_flex()
      .child(`${this.code.len()} digits`)
      .child(
        OtpInput.new(this.code)
          .flex()
          .gap(8)
          .cell_style((cell) => cell.size(40).border_1().rounded(6))
          .cell_active_style((cell) => cell.border_color(`#2563eb`))
          .caret_style((caret) => caret.w(2).h(18).bg(`#111111`)),
      );
  }
}
"#;
    let view_type = runtime.load_source("otp", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");
    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("OtpInput must be a supported component");

    assert!(tree.contains("OtpInput #"), "missing OtpInput: {tree}");
    for template in [":cell_style(", ":cell_active_style(", ":caret_style("] {
        assert!(
            tree.contains(template),
            "the cells are declared as styles, not described as elements: \
             missing {template}: {tree}"
        );
    }
    // The script can use the code length in a label.
    assert!(
        tree.contains("6 digits"),
        "the state must be readable: {tree}"
    );

    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime.clone(), object)));
    draw(&mut context, &view);
    let renders = runtime.metrics().read().script_renders();

    // Setting a partial code directly on the native state should repaint the
    // cells without another script render.
    let state = runtime
        .entities()
        .first_otp()
        .expect("the script's OTP state");
    context.update(|window, cx| {
        state.update(cx, |state, cx| state.set_value("12", window, cx));
    });
    draw(&mut context, &view);

    assert_eq!(
        runtime.metrics().read().script_renders(),
        renders,
        "a digit landing must repaint without re-entering the script"
    );
}

/// Types two digits into a four-digit OTP field. Base handles keystrokes and
/// the shell draws the cells. The partial code should appear without another
/// script render.
#[gpui::test]
fn typing_into_an_otp_input_reaches_the_state_without_the_script(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { OtpState, OtpInput } from "gpui-base";

export default class Code extends View {
  init() { this.code = OtpState.new(4); }
  render(cx) {
    return OtpInput.new(this.code)
      .flex()
      .gap(8)
      .cell_style((cell) => cell.size(40).border_1());
  }
}
"#;
    let view_type = runtime.load_source("otp-keys", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let (_root, context) = cx.add_window_view(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        let view = cx.new(|_| ScriptView::new(runtime_for_view, object));
        crate::root::ShellRoot::new(view.into(), window, cx)
    });
    context.update(|window, cx| window.draw(cx).clear(cx));

    let state = runtime
        .entities()
        .first_otp()
        .expect("the script's OTP state");
    context.update(|window, cx| {
        state.update(cx, |state, cx| state.focus(window, cx));
    });
    context.update(|window, cx| window.draw(cx).clear(cx));

    let renders = runtime.metrics().read().script_renders();
    context.simulate_keystrokes("1 2");
    context.update(|window, cx| window.draw(cx).clear(cx));

    assert_eq!(
        context.update(|_, cx| state.read(cx).value().to_string()),
        "12",
        "keys typed into the code have to reach the state base owns"
    );
    assert_eq!(
        runtime.metrics().read().script_renders(),
        renders,
        "and drawing them must not need the script"
    );
}

/// Distinguishes `change` on each edit from `complete` when the code is full.
/// A script can validate input and update the submit button on each edit but
/// wait for completion before requesting verification.
#[gpui::test]
fn otp_change_and_complete_are_distinct_events(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { OtpState, OtpInput, v_flex } from "gpui-base";

export default class Code extends View {
  init(_props, cx) {
    this.code = OtpState.new(2);
    this.changes = 0;
    this.completes = 0;
    this.code.on("change", (_event, cx) => { this.changes += 1; cx.notify(); });
    this.code.on("complete", (_event, cx) => { this.completes += 1; cx.notify(); });
  }
  render(cx) {
    return v_flex()
      .child(OtpInput.new(this.code).cell_style((cell) => cell.size(40)))
      .child(`changes ${this.changes} completes ${this.completes}`);
  }
}
"#;
    let view_type = runtime.load_source("otp-events.js", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("view")
        .read_with(&context, |root, _| root.0.clone());
    let state = runtime.entities().first_otp().expect("OTP state");
    context.update(|window, cx| state.update(cx, |state, cx| state.focus(window, cx)));
    context.update(|window, cx| window.draw(cx).clear(cx));

    context.simulate_keystrokes("1");
    context.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(
        context.update(|_, cx| state.read(cx).value().to_string()),
        "1",
        "the real key event must reach the focused OTP state"
    );
    let partial = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        partial.contains("changes 1 completes 0"),
        "a partial edit is a change, not a completion: {partial}"
    );

    context.simulate_keystrokes("2");
    context.update(|window, cx| window.draw(cx).clear(cx));
    let complete = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        complete.contains("changes 2 completes 1"),
        "the final edit reports both semantic events once: {complete}"
    );
}

/// Checks that script setters repaint native cells and refresh the script's
/// UI without an extra `cx.notify()`. Registering a listener for the same event
/// replaces the previous one so repeated initialization can't accumulate
/// subscriptions.
#[gpui::test]
fn otp_setters_refresh_script_ui_and_same_event_subscription_is_replaced(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { Button, OtpState, OtpInput, v_flex } from "gpui-base";

export default class Code extends View {
  init(_props, cx) {
    this.code = OtpState.new(2);
    this.old_calls = 0;
    this.new_calls = 0;
    this.code.on("change", (_event, cx) => { this.old_calls += 1; cx.notify(); });
    this.code.on("change", (_event, cx) => { this.new_calls += 1; cx.notify(); });
  }
  render(cx) {
    return v_flex()
      .child(Button.new("set-code").w(100).h(40).on_click(() => {
        this.code.set_value("42");
        this.code.set_masked(true);
      }))
      .child(OtpInput.new(this.code).cell_style((cell) => cell.size(40)))
      .child(`value ${this.code.value()} masked ${this.code.is_masked()} old ${this.old_calls} new ${this.new_calls}`);
  }
}
"#;
    let view_type = runtime
        .load_source("otp-controlled.js", source)
        .expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("view")
        .read_with(&context, |root, _| root.0.clone());
    let state = runtime.entities().first_otp().expect("OTP state");
    context.update(|window, cx| state.update(cx, |state, cx| state.focus(window, cx)));
    context.update(|window, cx| window.draw(cx).clear(cx));

    context.simulate_keystrokes("1");
    context.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(
        context.update(|_, cx| state.read(cx).value().to_string()),
        "1",
        "the real key event must reach the focused OTP state"
    );
    let after_change = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        after_change.contains("value 1 masked false old 0 new 1"),
        "registering the same event replaces the old listener: {after_change}"
    );

    context.simulate_click(point(px(50.), px(20.)), Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));
    let after_set = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        after_set.contains("value 42 masked true old 0 new 1"),
        "rendered-event setters invalidate script-derived UI themselves: {after_set}"
    );
}

/// Checks both the value the progress bar announces and the width the script
/// computes for the indicator. Only the track and indicator are visible.
#[gpui::test]
fn a_progress_bar_announces_a_value_the_script_draws_itself(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { Progress, ProgressTrack, ProgressIndicator } from "gpui-base";

export default class Download extends View {
  init() { this.percent = 40; }
  render(cx) {
    return Progress.new("download")
      .value(this.percent)
      .accessibility_label("Downloading")
      .child(
        ProgressTrack.new()
          .w(200)
          .h(6)
          .bg(`#e5e7eb`)
          .child(
            ProgressIndicator.new()
              .w(`${this.percent}%`)
              .h(6)
              .bg(`#2563eb`)));
  }
}

"#;
    let view_type = runtime.load_source("progress", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("Progress and its two parts must be supported components");

    assert!(
        tree.contains("Progress \"download\""),
        "missing progress root: {tree}"
    );
    assert!(
        tree.contains(":value[Number(40.0)]"),
        "the announced percentage is controlled, so it must be described: {tree}"
    );
    assert!(
        tree.contains(":accessibility_label[Str(\"Downloading\")]"),
        "the progress name must survive into the description: {tree}"
    );
    assert!(
        tree.contains("ProgressTrack") && tree.contains("ProgressIndicator"),
        "the visible bar is built from the two parts: {tree}"
    );
    assert!(
        tree.contains(".w[Str(\"40%\")]"),
        "the indicator's own width has to survive into the description: {tree}"
    );

    // Draw the bar to check that `finish` accepts noninteractive parts.
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
}

#[gpui::test]
fn fps_monitor_is_available_as_a_native_overlay(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { fps_monitor } from "gpui-fps";

export default class Monitor extends View {
  render(cx) {
    return div().relative().size_full().child(
      fps_monitor()
        .anchor("bottom_left")
        .frame_budget(8.33)
    );
  }
}
"#;
    let view_type = runtime.load_source("fps-monitor.js", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let spec = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("render spec");
    assert!(
        spec.contains("FpsMonitor :anchor") && spec.contains(":frame_budget[Number(8.33)]"),
        "the snapshot must retain the native monitor and its performance options: {spec}"
    );

    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
}

/// Checks how the two controls report changes to state owned by the script.
/// A radio reports only when it becomes selected. A toggle reports the new
/// value in either direction.
#[gpui::test]
fn a_radio_group_and_a_toggle_carry_their_controlled_state_both_ways(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { Radio, Toggle, v_flex } from "gpui-base";

export default class Preferences extends View {
  init() { this.appearance = 0; this.bold = false; }
  render(cx) {
    const names = ["Light", "Dark"];
    return v_flex()
      .children(names.map((name, index) =>
        Radio.new(`appearance-${index}`)
          .checked(index === this.appearance)
          .disabled(index === 1)
          .accessibility_label(name)
          .set_position(index + 1, names.length)
          .on_change((_checked, cx) => { this.appearance = index; cx.notify(); })
          .child(name)))
      .child(
        Toggle.new("bold")
          .pressed(this.bold)
          .accessibility_label("Bold")
          .on_change((pressed, cx) => { this.bold = pressed; cx.notify(); })
          .child("B"));
  }
}
"#;
    let view_type = runtime.load_source("radio_toggle", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("Radio and Toggle must be supported components");

    assert!(
        tree.contains("Radio \"appearance-0\""),
        "missing first radio: {tree}"
    );
    assert!(tree.contains("Toggle \"bold\""), "missing toggle: {tree}");
    assert!(
        tree.contains(":checked") && tree.contains(":pressed"),
        "both controlled states must be described: {tree}"
    );
    assert!(
        tree.contains(":set_position"),
        "the announced position must survive into the description: {tree}"
    );
    assert!(
        tree.contains(":on_change"),
        "the reported change must be described: {tree}"
    );

    // Draw both controls to apply state styles to their `Stateful<Div>` elements.
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
}

/// Checks the table structure and one-based accessibility indices. The script
/// nests groups, rows, and cells and passes indices to the constructors so each
/// cell can announce its position.
#[gpui::test]
fn a_table_describes_its_shape_and_its_accessibility_indices(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { Table, TableHeader, TableBody, TableRow, TableHead, TableCell, TableCaption } from "gpui-base";

export default class Positions extends View {
  init() { this.picked = -1; }
  render(cx) {
    const columns = ["Symbol", "Last"];
    const rows = [["AAPL", "228.52"], ["MSFT", "417.14"]];
    return Table.new("positions")
      .accessibility_label("Open positions")
      .row_count(200)
      .column_count(columns.length)
      .child(TableCaption.new("positions-caption").child("Open positions"))
      .child(
        TableHeader.new("positions-header").child(
          TableRow.new("positions-head-row", 1).children(
            columns.map((name, index) =>
              TableHead.new(`positions-head-${index}`, index + 1).child(name)))))
      .child(
        TableBody.new("positions-body").children(
          rows.map((cells, row) =>
            TableRow.new(`positions-row-${row}`, row + 2)
              .hover((el) => el.bg(`#ffffff`))
              .on_click((_event, cx) => { this.picked = row; cx.notify(); })
              .children(
                cells.map((value, column) =>
                  TableCell.new(`positions-cell-${row}-${column}`, column + 1)
                    .child(value))))));
  }
}
"#;
    let view_type = runtime.load_source("table", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("the Table family must be supported");

    assert!(
        tree.contains("Table \"positions\""),
        "missing table root: {tree}"
    );
    assert!(
        tree.contains(":row_count") && tree.contains(":column_count"),
        "the whole table's size must survive into the description: {tree}"
    );
    assert!(
        tree.contains(":accessibility_label[Str(\"Open positions\")]"),
        "the table name must survive into the description: {tree}"
    );
    // The header counts as row 1, so the first body row is row 2.
    assert!(
        tree.contains("TableRow \"positions-row-0\" #2"),
        "a row must carry its one-based index: {tree}"
    );
    assert!(
        tree.contains("TableCell \"positions-cell-0-1\" #2"),
        "a cell must carry its one-based column index: {tree}"
    );
    assert!(
        tree.contains("TableCaption \"positions-caption\""),
        "the caption slot must be described: {tree}"
    );
    assert!(
        tree.contains(":on_click"),
        "a row is where a table's click lands, so the handler must be described: {tree}"
    );

    // Draw the table to apply state styles to each part's `Stateful<Div>`.
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
}

/// Checks that the shell rejects column zero at the call site. Columns start
/// at one, so a zero-based index would announce the wrong position.
#[gpui::test]
fn a_table_index_below_one_is_refused_at_the_call_site(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { TableCell } from "gpui-base";

export default class BadTable extends View {
  render(cx) { return TableCell.new("cell", 0).child("AAPL"); }
}

"#;
    let view_type = runtime.load_source("bad-table", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("a zero column index must fail at the script call site");

    assert!(
        error.to_string().contains("whole number of at least 1"),
        "the error must say what a valid index is: {error}"
    );
}

#[gpui::test]
fn accessibility_counts_and_positions_reject_invalid_numbers(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    for (name, expression, expected) in [
        (
            "position-zero",
            "Tab.new('tab').set_position(0, 2)",
            "set_position",
        ),
        (
            "position-after-size",
            "Tab.new('tab').set_position(3, 2)",
            "set_position",
        ),
        (
            "position-fraction",
            "Tab.new('tab').set_position(1.5, 2)",
            "set_position",
        ),
        (
            "row-negative",
            "Table.new('table').row_count(-1)",
            "row_count",
        ),
        (
            "column-fraction",
            "Table.new('table').column_count(2.5)",
            "column_count",
        ),
        (
            "progress-nan",
            "Progress.new('progress').value(NaN)",
            "value",
        ),
    ] {
        let runtime = ShellRuntime::new_isolated().expect("runtime");
        let source = format!(
            "import {{ View }} from 'sitka-gpui'; import {{ Tab, Table, Progress }} from 'gpui-base'; export default class Bad extends View {{ render() {{ return {expression}; }} }}"
        );
        let view_type = runtime.load_source(name, &source).expect("load");
        let window = cx.add_window(|_, _| Empty);
        let mut context = VisualTestContext::from_window(*window.deref(), cx);
        let object = context
            .update(|window, cx| runtime.instantiate(&view_type, window, cx))
            .expect("instantiate");

        let error = context
            .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
            .expect_err("an invalid accessibility number must fail at its call site");
        assert!(
            error.to_string().contains(expected),
            "{name} must identify {expected}: {error}"
        );
    }
}

#[gpui::test]
fn motion_rejects_properties_the_native_layer_cannot_interpolate(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";

export default class BadMotion extends View {
  render() {
    return div().id("panel").transition("padding", 120);
  }
}
"#;
    let view_type = runtime.load_source("bad-motion", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("unsupported motion properties must fail at the script call site");

    assert!(
        error
            .to_string()
            .contains("opacity, width, height, left or top"),
        "the error must name the supported native motion properties: {error}"
    );
}

#[gpui::test]
fn spring_declarations_survive_the_script_render(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";

export default class Motion extends View {
  render() {
    return div().id("indicator").left(48).spring("left", {
      response: 250,
      damping: 0.85,
      epsilon: 0.25,
    });
  }
}
"#;
    let view_type = runtime.load_source("spring-motion", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context.update(|window, cx| {
        runtime
            .render_to_spec(&object, None, window, cx)
            .expect("render")
    });
    assert!(
        tree.contains(":spring(left, 250ms, 0.85, 0.25)"),
        "the native spring target and policy were not retained in the snapshot: {tree}"
    );
}

#[gpui::test]
fn transition_rejects_an_unknown_native_easing(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
export default class BadMotion extends View {
  render() {
    return div().opacity(0.5).transition("opacity", { duration: 120, easing: "bounce" });
  }
}
"#;
    let view_type = runtime.load_source("bad-easing", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");
    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("an easing Rust cannot sample must fail at the call site");
    assert!(
        error
            .to_string()
            .contains("linear, ease-in, ease-out or ease-in-out"),
        "the error must name the snapshot-safe easing values: {error}"
    );
}

#[gpui::test]
fn motion_rejects_non_finite_or_physically_invalid_policies(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    for (name, declaration, expected) in [
        (
            "nan-duration",
            r#"div().opacity(0.5).transition("opacity", { duration: NaN })"#,
            "duration must be a finite non-negative number",
        ),
        (
            "negative-delay",
            r#"div().opacity(0.5).transition("opacity", { duration: 120, delay: -1 })"#,
            "delay must be a finite non-negative number",
        ),
        (
            "negative-damping",
            r#"div().left(20).spring("left", { damping: -0.1 })"#,
            "damping must be a finite non-negative number",
        ),
        (
            "zero-epsilon",
            r#"div().left(20).spring("left", { epsilon: 0 })"#,
            "epsilon must be a finite positive number",
        ),
    ] {
        let source = format!(
            r#"
import {{ View, div }} from "sitka-gpui";
export default class BadMotion extends View {{
  render() {{ return {declaration}; }}
}}
"#
        );
        let view_type = runtime.load_source(name, &source).expect("load");
        let object = context
            .update(|window, cx| runtime.instantiate(&view_type, window, cx))
            .expect("instantiate");
        let error = context
            .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
            .expect_err("invalid motion policies must fail at the script call site");
        assert!(
            error.to_string().contains(expected),
            "`{name}` must explain its invalid field: {error}"
        );
    }
}

#[gpui::test]
fn theme_tokens_resolve_outside_a_call_scope(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::init(cx);
        gpui_base::Theme::global_mut(cx).tokens.colors.background = gpui::white();
        gpui_base::Theme::global_mut(cx).tokens.colors.primary = gpui::white();
        crate::theme_tokens::sync(cx);
    });

    // Materialization happens after the call scope closes. If the palette
    // needed that scope, every color would resolve to `None` and the window
    // would appear black.
    assert!(
        crate::theme_tokens::token_color("background").is_some(),
        "semantic tokens must resolve without an open call scope"
    );
    assert!(crate::theme_tokens::token_color("primary").is_some());
    assert!(crate::theme_tokens::token_color("not_a_token").is_none());
}

#[gpui::test]
fn javascript_can_replace_the_active_gpui_base_theme(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r##"
import { View, div } from "sitka-gpui";
import { set_theme } from "gpui-base";
export default class ThemeSwitch extends View {
  init() {
    const color = "#111111";
    set_theme({ appearance: "dark", tokens: {
      colors: {
        background: color, foreground: color, surface: color, surface_foreground: color,
        primary: color, primary_foreground: color, secondary: color, secondary_foreground: color,
        muted: color, muted_foreground: color, accent: color, accent_foreground: color,
        destructive: color, destructive_foreground: color, border: color, input: color, ring: color,
        selection: color,
      },
      spacing: { xxs: 2, xs: 4, sm: 8, md: 12, lg: 16, xl: 24, xxl: 32 },
      radius: { none: 0, sm: 3, md: 6, lg: 8, xl: 12, full: 9999 },
    }});
  }
  render(cx) { return div(); }
}
"##;
    let view_type = runtime.load_source("theme-switch", source).expect("load");
    let loaded = runtime.clone();
    let window = cx.add_window(move |window, cx| {
        let object = loaded.instantiate(&view_type, window, cx).unwrap();
        ScriptView::new(loaded, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));

    context.update(|_, cx| {
        assert_eq!(
            gpui_base::Theme::global(cx).appearance,
            gpui_base::ThemeAppearance::Dark
        );
    });
}

/// Overrides one size in the theme and checks that the other values survive.
/// `ShellRoot` uses `md` as its base size. Without that override, a 12 px
/// application could display toasts at GPUI's default of 16 px.
#[gpui::test]
fn javascript_can_state_the_type_scale(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r##"
import { View, div } from "sitka-gpui";
import { set_theme } from "gpui-base";
const color = "#111111";
const base = {
  colors: {
    background: color, foreground: color, surface: color, surface_foreground: color,
    primary: color, primary_foreground: color, secondary: color, secondary_foreground: color,
    muted: color, muted_foreground: color, accent: color, accent_foreground: color,
    destructive: color, destructive_foreground: color, border: color, input: color, ring: color,
    selection: color,
  },
  spacing: { xxs: 2, xs: 4, sm: 8, md: 12, lg: 16, xl: 24, xxl: 32 },
  radius: { none: 0, sm: 3, md: 6, lg: 8, xl: 12, full: 9999 },
};
export default class TypeScale extends View {
  init() {
    // Only what this application has an opinion about. The line height, the
    // weight and both font families are left as they are.
    set_theme({ appearance: "light", tokens: { ...base, typography: { md: { size: 12 } } } });
  }
  render(cx) { return div(); }
}
"##;
    let view_type = runtime.load_source("type-scale", source).expect("load");
    let loaded = runtime.clone();
    let window = cx.add_window(move |window, cx| {
        let object = loaded.instantiate(&view_type, window, cx).unwrap();
        ScriptView::new(loaded, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));

    context.update(|_, cx| {
        let typography = gpui_base::Theme::global(cx).tokens.typography.clone();
        assert_eq!(
            typography.md.size,
            gpui::px(12.),
            "the size the script stated is the one the theme carries"
        );
        assert_eq!(
            typography.md.line_height,
            gpui_base::TypographyTokens::default().md.line_height,
            "and an entry it left out keeps the value it had"
        );
        assert_eq!(
            typography.sans,
            gpui_base::TypographyTokens::default().sans,
            "including the font families, which it never mentioned"
        );
        assert_eq!(
            typography.sm.size,
            gpui_base::TypographyTokens::default().sm.size,
            "and the steps beside the one it named"
        );
    });
}

#[gpui::test]
fn a_type_scale_of_zero_is_refused(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r##"
import { View, div } from "sitka-gpui";
import { set_theme } from "gpui-base";
const color = "#111111";
export default class ZeroScale extends View {
  init() {
    this.refused = "";
    try {
      set_theme({ appearance: "light", tokens: {
        colors: {
          background: color, foreground: color, surface: color, surface_foreground: color,
          primary: color, primary_foreground: color, secondary: color, secondary_foreground: color,
          muted: color, muted_foreground: color, accent: color, accent_foreground: color,
          destructive: color, destructive_foreground: color, border: color, input: color,
          ring: color, selection: color,
        },
        spacing: { xxs: 2, xs: 4, sm: 8, md: 12, lg: 16, xl: 24, xxl: 32 },
        radius: { none: 0, sm: 3, md: 6, lg: 8, xl: 12, full: 9999 },
        typography: { md: { size: 0 } },
      }});
    } catch (error) {
      this.refused = String(error && error.message ? error.message : error);
    }
  }
  render(cx) { return div().child(this.refused || "applied"); }
}
"##;
    let view_type = runtime.load_source("zero-scale", source).expect("load");
    let loaded = runtime.clone();
    let window = cx.add_window(move |window, cx| {
        let object = loaded.instantiate(&view_type, window, cx).unwrap();
        ScriptView::new(loaded, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));

    context.update(|_, cx| {
        assert_eq!(
            gpui_base::Theme::global(cx).tokens.typography.md.size,
            gpui_base::TypographyTokens::default().md.size,
            "a refused scale leaves the one that was working alone"
        );
    });
}

/// Checks the initial render of the todo list example. It combines retained
/// input state, controlled checkboxes, a dialog, a toast, and storage that
/// requires a capability grant. The filter should survive each edit.
#[gpui::test]
fn the_todolist_example_exercises_the_runtime(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../examples/js_todolist")
        .canonicalize()
        .expect("example directory");

    let view_type = runtime
        .load_app(&directory, "main.js")
        .expect("load example");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    // `init` creates retained state, so instantiation needs a live host call.
    let object = context.update(|window, cx| runtime.instantiate(&view_type, window, cx));
    let object = object.expect("instantiate");

    let tree = context.update(|window, cx| {
        runtime
            .render_to_spec(&object, None, window, cx)
            .expect("render")
    });

    for expected in [
        "Todo",             // the object
        "Input",            // retained state reached the description
        "\"Add\"",          // the action that creates work
        "No items yet",     // the empty state explains the next step
        "Clear completed…", // an ellipsis, because it opens a dialog
    ] {
        assert!(
            tree.contains(expected),
            "todolist is missing `{expected}`:\n{tree}"
        );
    }
}

/// Renders a textarea beside a single-line input. Their state types differ in
/// Rust, so the store, elements, and subscriptions must distinguish them. A
/// textarea also defaults to one row. Dropping `rows` could make it look like
/// a single-line input.
#[gpui::test]
fn a_textarea_holds_multi_line_state_beside_an_input(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { Input, InputState, Textarea, TextareaState } from "gpui-base";

export default class Note extends View {
  init() {
    this.title = InputState.new({ value: "Shopping" });
    this.body = TextareaState.new({ placeholder: "Notes", value: "milk", rows: 6 });
    this.body.on("change", () => {});
    this.body.set_soft_wrap(true);
    this.body.set_auto_grow(3, 12);
  }
  render(cx) {
    return div()
      .child(Input.new(this.title))
      .child(Textarea.new(this.body).h(160))
      .child(this.body.value());
  }
}
"#;
    let view_type = runtime.load_source("note", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("Textarea must be a supported component");

    assert!(tree.contains("Textarea #"), "missing the textarea: {tree}");
    assert!(
        tree.contains("Input #"),
        "the single-line input must still be its own component: {tree}"
    );
    assert!(
        tree.contains("\"milk\""),
        "the retained text must be readable from the script: {tree}"
    );

    // Draw both controls to catch handles that resolve to the wrong state type.
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
}

#[gpui::test]
fn an_unknown_input_event_names_the_valid_ones(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let source = r#"
import { View, div } from "sitka-gpui";
import { InputState } from "gpui-base";

export default class Bad extends View {
  init() {
    this.field = InputState.new({});
    this.field.on("entered", () => {});
  }
  render(cx) {
    return div();
  }
}
"#;

    let view_type = runtime.load_source("bad", source).expect("load");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    let error = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect_err("an unknown event name must fail");

    assert!(
        error.to_string().contains("submit"),
        "the error should list the valid events, got: {error}"
    );
}

/// Edits an imported module and reloads the application. QuickJS caches
/// evaluated modules by name and can't unload an ES module. Running `main.js`
/// again under the same import names can leave the old dependencies in use.
#[gpui::test]
fn a_reload_picks_up_a_change_in_an_imported_module(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let directory = std::env::temp_dir().join(format!("gpui-shell-reload-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("temp directory");

    std::fs::write(
        directory.join("main.js"),
        r#"
import { div, View } from "sitka-gpui";
import { v_flex } from "gpui-base";
import { caption } from "./caption.js";

export default class Reloading extends View {
  render(cx) {
    return v_flex().child(caption());
  }
}
"#,
    )
    .expect("write main");
    std::fs::write(
        directory.join("caption.js"),
        "export const caption = () => \"before\";\n",
    )
    .expect("write caption");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    let render = |context: &mut VisualTestContext| {
        let view_type = runtime.load_app(&directory, "main.js").expect("load");
        let object = context
            .update(|window, cx| runtime.instantiate(&view_type, window, cx))
            .expect("instantiate");
        context.update(|window, cx| {
            runtime
                .render_to_spec(&object, None, window, cx)
                .expect("render")
        })
    };

    assert!(render(&mut context).contains("before"));

    std::fs::write(
        directory.join("caption.js"),
        "export const caption = () => \"after\";\n",
    )
    .expect("rewrite caption");

    let reloaded = render(&mut context);
    assert!(
        reloaded.contains("after"),
        "the imported module was served from the cache:\n{reloaded}"
    );

    std::fs::remove_dir_all(&directory).ok();
}

#[gpui::test]
fn oversized_entry_and_imported_modules_are_refused(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    let directory =
        std::env::temp_dir().join(format!("gpui-shell-module-limit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("application directory");

    let entry = directory.join("main.js");
    let file = std::fs::File::create(&entry).expect("entry module");
    file.set_len(8 * 1024 * 1024 + 1).expect("sparse entry");
    let error = runtime
        .load_app(&directory, "main.js")
        .expect_err("oversized entry module must fail");
    assert!(error.to_string().contains("module") && error.to_string().contains("limit"));

    std::fs::write(&entry, "import './huge.js'; export default class Panel {};")
        .expect("entry module");
    let imported = std::fs::File::create(directory.join("huge.js")).expect("imported module");
    imported
        .set_len(8 * 1024 * 1024 + 1)
        .expect("sparse import");
    let error = runtime
        .load_app(&directory, "main.js")
        .expect_err("oversized imported module must fail");
    assert!(error.to_string().contains("module") && error.to_string().contains("limit"));
    let _ = std::fs::remove_dir_all(directory);
}

/// Starts a watcher directly in both debug and release builds. An embedded
/// runtime should then reload on save as the standalone binary does with
/// `--watch`.
#[gpui::test]
fn an_embedded_runtime_reloads_when_a_source_changes(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let directory = std::env::temp_dir().join(format!("gpui-shell-watch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("a temporary application");
    let source = |caption: &str| {
        format!(
            "import {{ div, View }} from \"sitka-gpui\";\n\
             import {{ v_flex }} from \"gpui-base\";\n\
             export default class Panel extends View {{\n\
               render() {{ return v_flex().child(\"{caption}\"); }}\n\
             }}\n"
        )
    };
    std::fs::write(directory.join("main.js"), source("before")).expect("writing main.js");

    let view_type = runtime.load_app(&directory, "main.js").expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    let view = context.update(|window, cx| {
        let object = runtime
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        let view = cx.new(|_| ScriptView::new(runtime.clone(), object));
        let watch =
            crate::watch::Watcher::start(&runtime, &view, directory.clone(), "main.js", window, cx)
                .expect("watch");
        watch.forget();
        view
    });

    let description = |context: &mut VisualTestContext| {
        context.update(|_, cx| {
            view.read(cx)
                .snapshot()
                .map(crate::RenderSnapshot::debug_tree)
                .unwrap_or_default()
        })
    };

    draw(&mut context, &view);
    assert!(description(&mut context).contains("before"));

    // The watcher compares modification times. Separate the writes so they
    // don't fall in the same filesystem clock tick.
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(directory.join("main.js"), source("after")).expect("rewriting main.js");

    // The executor's clock schedules polls, but the debounce interval uses
    // real time to group editor saves. Advance the clock to detect the change,
    // wait for the files to settle, then advance it again to report the change.
    let settle = |context: &mut VisualTestContext| {
        context
            .executor()
            .advance_clock(crate::watch::POLL_INTERVAL * 2);
        context.run_until_parked();
    };
    settle(&mut context);
    std::thread::sleep(std::time::Duration::from_millis(250));
    settle(&mut context);

    draw(&mut context, &view);

    assert!(
        description(&mut context).contains("after"),
        "a saved change should have reached the view without anyone asking: {}",
        description(&mut context)
    );

    let _ = std::fs::remove_dir_all(&directory);
}

/// Checks that children created during the replacement's `init` belong to the
/// new application even though the root still holds the old object. Committing
/// the reload retires the old child's snapshots and token alias.
#[gpui::test]
fn hot_reload_keeps_replacement_children_and_retires_old_snapshots_and_aliases(
    cx: &mut TestAppContext,
) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let directory =
        std::env::temp_dir().join(format!("gpui-shell-nested-reload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("application directory");
    let source = |caption: &str, probe_stale_token: bool| {
        let probe = if probe_stale_token {
            "this.probe = []; try { globalThis.__view_set_props(0, {}); } catch (_) { this.probe.push('update-refused'); } try { globalThis.__view_release(0); } catch (_) { this.probe.push('release-refused'); }"
        } else {
            "this.probe = [];"
        };
        format!(
            "import {{ div, View }} from \"sitka-gpui\";\n\
             import {{ v_flex }} from \"gpui-base\";\n\
             class Child extends View {{ render() {{ return \"{caption}\"; }} }}\n\
             export default class Parent extends View {{\n\
               init(_props, cx) {{ this.child = cx.new(Child); {probe} }}\n\
               render(cx) {{ if ({probe_stale_token}) {{ try {{ globalThis.__child_view(0); }} catch (_) {{ this.probe.push('mount-refused'); }} }} return v_flex().child(this.child).child(this.probe.join(',')); }}\n\
             }}\n"
        )
    };
    std::fs::write(directory.join("main.js"), source("old child", false)).expect("initial source");

    let view_type = runtime.load_app(&directory, "main.js").expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let parent = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate parent");
    draw(&mut context, &parent);
    let mounted_child = |context: &mut VisualTestContext| {
        context.update(|_, cx| {
            let snapshot = parent.read(cx).snapshot().expect("parent snapshot");
            (0..snapshot.len() as u32)
                .filter_map(|id| snapshot.arena().node(id))
                .find_map(|node| match node.component() {
                    Some(crate::spec::Component::ChildView(child)) => Some(child.view().clone()),
                    _ => None,
                })
                .expect("mounted child")
        })
    };
    let old_child = mounted_child(&mut context);
    assert_eq!(runtime.entities().len(), 1);
    assert_eq!(runtime.nested_view_alias_count(), 1);

    std::fs::write(directory.join("main.js"), source("replacement child", true))
        .expect("replacement source");
    context
        .update(|window, cx| {
            crate::watch::reload(&runtime, &parent, &directory, "main.js", window, cx)
        })
        .expect("reload");

    assert!(
        context.update(|_, cx| old_child.read(cx).snapshot().is_none()),
        "application retirement left the old mounted child snapshot live"
    );
    assert_eq!(
        runtime.entities().len(),
        1,
        "only the replacement child lives"
    );
    assert_eq!(
        runtime.nested_view_alias_count(),
        1,
        "the old opaque token alias survived application release"
    );

    draw(&mut context, &parent);
    let replacement = mounted_child(&mut context);
    let tree = context.update(|_, cx| {
        replacement
            .read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(tree.contains("replacement child"), "{tree}");
    let parent_tree = context.update(|_, cx| {
        parent
            .read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(parent_tree.contains("update-refused"), "{parent_tree}");
    assert!(parent_tree.contains("release-refused"), "{parent_tree}");
    assert!(parent_tree.contains("mount-refused"), "{parent_tree}");
    let _ = std::fs::remove_dir_all(directory);
}

#[gpui::test]
fn reload_replaces_old_tasks_and_rolls_back_failed_new_tasks(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    let directory =
        std::env::temp_dir().join(format!("gpui-shell-reload-tasks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("application directory");

    let source = |caption: &str| {
        format!(
            "import {{ div, View }} from \"sitka-gpui\";\n\
             export default class Panel extends View {{\n\
               init(_props, cx) {{ cx.timer.every(60_000, () => {{}}); }}\n\
               render(cx) {{ return \"{caption}\"; }}\n\
             }}\n"
        )
    };
    std::fs::write(directory.join("main.js"), source("first")).expect("initial source");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let baseline = crate::engine::quickjs::task_count();
    let view = context.update(|window, cx| {
        let policy = Rc::new(Policy::default());
        let (_scope, _) = crate::scope::enter_with_runtime(
            &runtime,
            window,
            cx,
            crate::scope::ScopePhase::Task,
            None,
            policy.clone(),
        );
        let view_type = runtime.load_app(&directory, "main.js").expect("load");
        runtime
            .instantiate_view_with_policy(&view_type, policy, window, cx)
            .expect("instantiate")
    });
    assert_eq!(crate::engine::quickjs::task_count(), baseline + 1);

    std::fs::write(directory.join("main.js"), source("second")).expect("replacement source");
    context
        .update(|window, cx| {
            crate::watch::reload(&runtime, &view, &directory, "main.js", window, cx)
        })
        .expect("successful reload");
    assert_eq!(
        crate::engine::quickjs::task_count(),
        baseline + 1,
        "the old instance's timer must be retired when the new one commits"
    );

    std::fs::write(
        directory.join("main.js"),
        "import { with_cx } from \"sitka-gpui\";\n\
         cx.timer.every(60_000, () => {});\n\
         throw new Error(\"reload failed\");",
    )
    .expect("failing source");
    context
        .update(|window, cx| {
            crate::watch::reload(&runtime, &view, &directory, "main.js", window, cx)
        })
        .expect_err("the replacement must fail");
    assert_eq!(
        crate::engine::quickjs::task_count(),
        baseline + 1,
        "work created by a failed reload must be rolled back"
    );

    std::fs::write(
        directory.join("main.js"),
        "import { View } from \"sitka-gpui\";\n\
         export default class Broken extends View {\n\
           init(_props, cx) { cx.timer.every(60_000, () => {}); throw new Error(\"init failed\"); }\n\
           render(cx) { return \"unreachable\"; }\n\
         }",
    )
    .expect("initialization-failing source");
    context
        .update(|window, cx| {
            crate::watch::reload(&runtime, &view, &directory, "main.js", window, cx)
        })
        .expect_err("initialization failure must roll back the candidate generation");
    assert_eq!(
        crate::engine::quickjs::task_count(),
        baseline + 1,
        "work created by a candidate init must be rolled back without touching the live app"
    );

    let _ = std::fs::remove_dir_all(directory);
}

#[gpui::test]
fn reload_evaluates_modules_under_the_views_frozen_capabilities(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let observed = Rc::new(Cell::new(false));
    crate::export_module(HostModule::new("audit").function("observe", {
        let observed = observed.clone();
        move |_| {
            observed.set(crate::scope::policy().capabilities().has_read_access());
            Ok(HostValue::from(true))
        }
    }))
    .expect("`audit` is not a reserved name");

    let directory =
        std::env::temp_dir().join(format!("gpui-shell-reload-policy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("application directory");
    let source = |caption: &str| {
        format!(
            "import {{ div, View }} from \"sitka-gpui\";\n\
             import {{ observe }} from \"audit\";\n\
             observe();\n\
             export default class Panel extends View {{\n\
               render() {{ return \"{caption}\"; }}\n\
             }}"
        )
    };
    std::fs::write(directory.join("main.js"), source("first")).expect("initial source");

    crate::set_capabilities(Capabilities::new().read_roots([directory.clone()]));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let view = context.update(|window, cx| {
        let view_type = runtime.load_app(&directory, "main.js").expect("load");
        runtime
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate")
    });

    crate::set_capabilities(Capabilities::new());
    observed.set(false);
    std::fs::write(directory.join("main.js"), source("second")).expect("replacement source");
    context
        .update(|window, cx| {
            crate::watch::reload(&runtime, &view, &directory, "main.js", window, cx)
        })
        .expect("reload");
    assert!(
        observed.get(),
        "module evaluation must keep the view's frozen capability grant"
    );

    crate::clear_exported_modules();
    let _ = std::fs::remove_dir_all(directory);
}

#[gpui::test]
fn loading_a_second_application_keeps_the_first_dynamic_import_root(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    let base = std::env::temp_dir().join(format!("gpui-shell-multi-root-{}", std::process::id()));
    let first = base.join("first");
    let second = base.join("second");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&first).expect("first application");
    std::fs::create_dir_all(&second).expect("second application");
    std::fs::write(
        first.join("feature.js"),
        "export const label = 'first feature';",
    )
    .expect("first feature");
    std::fs::write(
        first.join("main.js"),
        "import { View } from \"sitka-gpui\";\n\
         export default class First extends View {\n\
           init(_props, cx) {\n\
             this.label = 'waiting';\n\
             cx.spawn(async (cx) => {\n\
               await cx.sleep(1);\n\
               this.label = (await import('./feature.js')).label;\n\
               cx.notify();\n\
             });\n\
           }\n\
           render(cx) { return this.label; }\n\
         }",
    )
    .expect("first entry");
    std::fs::write(
        second.join("main.js"),
        "import { View } from \"sitka-gpui\";\n\
         export default class Second extends View { render() { return 'second'; } }",
    )
    .expect("second entry");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let first_view = context.update(|window, cx| {
        let view_type = runtime.load_app(&first, "main.js").expect("load first");
        runtime
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate first")
    });
    context.update(|window, cx| {
        let view_type = runtime.load_app(&second, "main.js").expect("load second");
        runtime
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate second")
    });

    context
        .executor()
        .advance_clock(std::time::Duration::from_millis(2));
    context.run_until_parked();
    draw(&mut context, &first_view);
    let tree = context.update(|_, cx| {
        first_view
            .read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("first feature"),
        "the first application's lazy import used the wrong root: {tree}"
    );

    let _ = std::fs::remove_dir_all(base);
}

/// Imports an unknown bare module name. The error should list the built-ins
/// to help distinguish a typo from a mismatch between the application and
/// runtime versions.
#[gpui::test]
fn an_unknown_built_in_module_names_the_ones_that_exist(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let directory =
        std::env::temp_dir().join(format!("gpui-shell-unknown-module-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("application directory");
    std::fs::write(
        directory.join("main.js"),
        "import { View } from \"sitka-gpui\";\n\
         import { Button } from \"gpui-future\";\n\
         export default class Panel extends View { render() { return Button.new(\"x\"); } }\n",
    )
    .expect("main.js");

    let error = runtime
        .load_app(&directory, "main.js")
        .expect_err("an unknown built-in must be refused");
    let message = error.to_string();
    for expected in [
        "`sitka-gpui`",
        "`gpui-base`",
        "`gpui-fps`",
        "different versions",
    ] {
        assert!(
            message.contains(expected),
            "the refusal must name {expected}: {message}"
        );
    }

    let _ = std::fs::remove_dir_all(directory);
}

/// Checks that `.child()` identifies a retained handle passed as an element.
/// A `{__handle}` wrapper lacks an element ID. Trying to convert that missing
/// ID to a number would hide the mistake behind a conversion error.
#[gpui::test]
fn child_names_what_it_will_not_accept(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let view_type = runtime
        .load_source(
            "wrong-child.js",
            r#"
import { div, View } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Wrong extends View {
  init(_props, cx) {
    this.focus = cx.focus_handle();
  }
  render(cx) {
    return v_flex().child(this.focus);
  }
}
"#,
        )
        .expect("load");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");
    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("a focus handle is not a child");
    let message = error.to_string();
    assert!(
        message.contains("element, a string, or an entity"),
        "the refusal must say what it wanted: {message}"
    );
}

/// Checks that work started from `init` reaches the scheduler. A module has no
/// `cx` at the top level because there's no view to own or cancel a task there.
#[gpui::test]
fn work_starts_from_init_where_the_context_is(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let directory =
        std::env::temp_dir().join(format!("gpui-shell-top-level-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("application directory");
    std::fs::write(
        directory.join("main.js"),
        r#"
import { View } from "sitka-gpui";

export default class Panel extends View {
  init(_props, cx) {
    this.task = cx.spawn(async () => {});
  }
  render() {
    return "started";
  }
}
"#,
    )
    .expect("main.js");

    let before = crate::engine::quickjs::task_count();
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| {
        let policy = Rc::new(Policy::default());
        let (_scope, _) = crate::scope::enter_with_runtime(
            &runtime,
            window,
            cx,
            crate::scope::ScopePhase::Task,
            None,
            policy.clone(),
        );
        let view_type = runtime.load_app(&directory, "main.js").expect("load");
        runtime
            .instantiate_view_with_policy(&view_type, policy, window, cx)
            .expect("instantiate")
    });

    assert_eq!(
        crate::engine::quickjs::task_count(),
        before + 1,
        "work started from init must reach the scheduler"
    );

    let _ = std::fs::remove_dir_all(directory);
}

/// Uses a task's `cx` after an `await`. The context is independent of the call
/// frame that started the task, so a continuation doesn't need `with_cx` to
/// get a fresh one.
#[gpui::test]
fn a_task_context_still_works_after_an_await(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let view_type = runtime
        .load_source(
            "async-context.js",
            r#"
import { div, View } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Panel extends View {
  init(_props, cx) {
    this.label = "waiting";
    cx.spawn(async (cx) => {
      await cx.sleep(1);
      // Both of these are the `cx` this body was handed, used well after the
      // call that handed it over returned.
      this.label = `resumed during ${cx.phase()}`;
      cx.notify();
    });
  }
  render(cx) {
    return v_flex().child(this.label);
  }
}
"#,
        )
        .expect("load");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    // Use `instantiate_view` to give the task an owner. With `instantiate` the
    // scope has no view for `cx.notify()` to reach.
    let view = context.update(|window, cx| {
        runtime
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate")
    });

    draw(&mut context, &view);
    context
        .executor()
        .advance_clock(std::time::Duration::from_millis(5));
    context.run_until_parked();
    draw(&mut context, &view);

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("resumed during task"),
        "a task context must survive its await and report the live phase: {tree}"
    );
}

fn draw(context: &mut VisualTestContext, view: &gpui::Entity<ScriptView>) {
    let view = view.clone();
    context.draw(
        gpui::Point::default(),
        gpui::size(gpui::px(400.), gpui::px(300.)),
        move |_, _| gpui::IntoElement::into_any_element(view),
    );
}

/// Checks that a group announces its axis without laying out its children.
/// The children keep their own state.
#[gpui::test]
fn a_group_announces_its_axis_without_laying_its_children_out(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { RadioGroup, ToggleGroup, Checkbox, Button } from "gpui-base";

export default class Preferences extends View {
  init() { this.density = 0; this.bold = false; }
  render(cx) {
    const densities = ["Compact", "Comfortable"];
    return RadioGroup.new("density")
      .axis("vertical")
      .flex()
      .flex_col()
      .children(
        densities.map((name, index) =>
          Checkbox.new(`density-${index}`)
            .checked(index === this.density)
            .accessibility_label(name)
            .on_change((_checked, cx) => { this.density = index; cx.notify(); })
            .child(name)))
      .child(
        ToggleGroup.new("formatting")
          .axis("horizontal")
          .flex()
          .child(
            Button.new("bold")
              .selected(this.bold)
              .on_click((_event, cx) => { this.bold = !this.bold; cx.notify(); })
              .child("Bold")));
  }
}
"#;
    let view_type = runtime.load_source("groups", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("RadioGroup and ToggleGroup must be supported components");

    assert!(
        tree.contains("RadioGroup \"density\""),
        "missing radio group: {tree}"
    );
    assert!(
        tree.contains("ToggleGroup \"formatting\""),
        "missing toggle group: {tree}"
    );
    assert!(
        tree.contains(":axis"),
        "the announced orientation must survive into the description: {tree}"
    );
    // Even with `axis("vertical")`, the script needs `flex_col()` to stack the
    // children.
    assert!(
        tree.contains(".flex_col"),
        "axis must not stand in for layout: {tree}"
    );

    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
}

/// Checks that the script gets an error for an unknown `gpui::Axis` value
/// instead of silently using the container's default.
#[gpui::test]
fn an_unknown_axis_is_rejected_at_the_call_site(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { ToggleGroup } from "gpui-base";

export default class BadAxis extends View {
  render(cx) {
    return ToggleGroup.new("formatting").axis("inline");
  }
}
"#;
    let view_type = runtime.load_source("bad-axis", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("an unknown axis must fail at the script call site");

    assert!(
        error.to_string().contains("horizontal or vertical"),
        "the error must name the legal axes: {error}"
    );
}

/// A collapsible with a configurable initial state. The description includes
/// the content whether the panel is open or closed. A click handler lets the
/// tests tell whether the content appears on screen.
const COLLAPSIBLE: &str = r#"
import { View, div } from "sitka-gpui";
import { v_flex, Collapsible } from "gpui-base";

export default class Section extends View {
  init() { this.open = OPEN; this.hits = 0; }

  render(cx) {
    return v_flex()
      .w(300)
      .h(200)
      .child(
        Collapsible.new()
          .flex_col()
          .w(300)
          .open(this.open)
          .child(div().w_full().h(40).child("Header"))
          .content(
            div()
              .id("body")
              .w_full()
              .h(40)
              .on_click((_event, cx) => { this.hits += 1; cx.notify(); })
              .child(`Body: ${this.hits}`),
          ),
      );
  }
}
"#;

/// Renders the collapsible, clicks where its content would appear, and returns
/// the resulting description.
fn collapsible_tree(cx: &mut TestAppContext, open: bool) -> String {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = COLLAPSIBLE.replace("OPEN", if open { "true" } else { "false" });
    let view_type = runtime.load_source("section.js", &source).expect("load");

    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        ScriptView::new(runtime_for_view, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    // Click below the 40 px header so only visible content can receive it.
    context.simulate_click(point(px(10.), px(60.)), Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));

    let view = window.root(&mut context).expect("view");
    context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    })
}

/// Clicks the open panel's content and checks that the description records it
/// as a slot rather than a child.
#[gpui::test]
fn an_open_collapsible_renders_the_element_in_its_content_slot(cx: &mut TestAppContext) {
    let tree = collapsible_tree(cx, true);

    assert!(tree.contains("Collapsible"), "missing collapsible: {tree}");
    assert!(
        tree.contains(":open[Bool(true)]"),
        "the open state is controlled, so it must be described: {tree}"
    );
    // Filling a slot removes its element from `children`. The dump must visit
    // slots separately and print them under their owner.
    assert!(
        tree.contains("@content"),
        "the content must be described as a slot: {tree}"
    );
    assert!(
        tree.contains("text \"Body: 1\""),
        "an open collapsible must draw its content, so the click must land: {tree}"
    );
}

#[gpui::test]
fn a_closed_collapsible_describes_its_content_without_drawing_it(cx: &mut TestAppContext) {
    let tree = collapsible_tree(cx, false);

    assert!(
        tree.contains(":open[Bool(false)]"),
        "the closed state must be described: {tree}"
    );
    // The header should remain visible even when the panel is closed.
    assert!(
        tree.contains("@content"),
        "a closed collapsible still describes its content: {tree}"
    );
    assert!(
        tree.contains("text \"Header\""),
        "ordinary children are drawn either way: {tree}"
    );
    assert!(
        !tree.contains("text \"Body: 1\""),
        "a closed collapsible draws no content, so there is nothing there to click: {tree}"
    );
}

/// Checks that filling a slot consumes the element just as adding it to a parent
/// does. The check also covers state styles, so the error must distinguish a
/// reused slot element from a reused style.
#[gpui::test]
fn an_element_given_to_a_slot_cannot_also_be_a_child(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex, Collapsible } from "gpui-base";

export default class Reused extends View {
  render(cx) {
    const body = div().child("body");
    return v_flex().child(Collapsible.new().open(true).content(body)).child(body);
  }
}
"#;
    let view_type = runtime.load_source("reused-slot", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("an element given to a slot must not also be a child");

    let message = error.to_string();
    assert!(
        message.contains("named slot such as content"),
        "the error must name the reason the element is gone: {message}"
    );
    assert!(
        !message.contains("this element holds the declarations of a state style"),
        "a slot is not a state style, and the error must not say it is: {message}"
    );
}

/// Grants permission to call `process.exit` and records the requested code in
/// the host's handler. A success result in the script alone wouldn't show
/// whether the host got the request.
#[gpui::test]
fn a_granted_exit_reaches_the_host(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    crate::set_capabilities(crate::Capabilities::new().exit(true));

    let asked: std::rc::Rc<std::cell::Cell<Option<i32>>> = Default::default();
    let recorded = asked.clone();
    crate::on_exit_request(move |request, _, _| recorded.set(Some(request.code())));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Quitter extends View {
  init() {
    process.exit(7);
  }

  render(cx) {
    return v_flex().child("still here");
  }
}
"#;
    let view_type = runtime.load_source("quitter.js", source).expect("load");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    assert_eq!(
        asked.get(),
        Some(7),
        "the host was never told the script asked to exit"
    );

    crate::clear_exit_handler();
}

/// Checks that a watcher releases its view. It polls every 250 ms and must
/// stop when the view disappears. A strong reference would keep a removed
/// panel and its runtime alive and leave the watcher polling its directory.
#[gpui::test]
fn a_watcher_releases_its_view(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let directory = std::env::temp_dir().join(format!("gpui-shell-release-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("a temporary application");
    std::fs::write(
        directory.join("main.js"),
        "import { View } from \"sitka-gpui\";\n\
         import { v_flex } from \"gpui-base\";\n\
         export default class Panel extends View { render(cx) { return v_flex(); } }\n",
    )
    .expect("writing main.js");

    let view_type = runtime.load_app(&directory, "main.js").expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    let weak = context.update(|window, cx| {
        let object = runtime
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        let view = cx.new(|_| ScriptView::new(runtime.clone(), object));
        let watch =
            crate::watch::Watcher::start(&runtime, &view, directory.clone(), "main.js", window, cx)
                .expect("watch");
        watch.forget();
        view.downgrade()
    });

    // Only the weak reference remains, as when a dock removes a panel.
    context
        .executor()
        .advance_clock(crate::watch::POLL_INTERVAL * 2);
    context.run_until_parked();

    assert!(
        weak.upgrade().is_none(),
        "the watcher is still holding the view it was watching for"
    );

    let _ = std::fs::remove_dir_all(&directory);
}

/// Checks that two runtimes can share a thread. Each call carries a `Policy`
/// with its own grant and store, so the runtimes can use different permissions.
#[gpui::test]
fn two_runtimes_share_a_thread_without_sharing_a_grant(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let _first = ShellRuntime::new_isolated().expect("the first runtime");
    let _second = ShellRuntime::new_isolated().expect("the second runtime");
}

/// Checks that filesystem access follows the active scope's policy. When the
/// scheduler restores a task's policy, capability checks must see its grants
/// for the duration of the call.
#[gpui::test]
fn a_scope_answers_with_the_policy_it_was_opened_under(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);

    crate::set_capabilities(Capabilities::new());
    let plugin = Rc::new(
        Policy::new().with_capabilities(Capabilities::new().read_roots([PathBuf::from("/tmp/p")])),
    );
    let runtime = ShellRuntime::new_isolated().expect("runtime");

    context.update(|window, cx| {
        assert!(
            !crate::scope::policy().capabilities().has_read_access(),
            "the default grants nothing"
        );

        // A plugin's top-level module code runs without a view.
        let (guard, _) = crate::scope::enter_with_runtime(
            &runtime,
            window,
            cx,
            crate::scope::ScopePhase::Task,
            None,
            plugin.clone(),
        );
        assert!(
            crate::scope::policy().capabilities().has_read_access(),
            "inside the scope the plugin's grant is what fs sees"
        );
        drop(guard);

        assert!(
            !crate::scope::policy().capabilities().has_read_access(),
            "and it does not outlive the call"
        );
    });
}

/// Keeps a read-only policy and a write-only policy alive together. Neither
/// should acquire the other's permissions.
#[gpui::test]
fn two_policies_hold_two_grants_at_once(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let reader = Rc::new(
        Policy::default()
            .with_capabilities(Capabilities::new().read_roots([PathBuf::from("/tmp/reader")])),
    );
    let writer = Rc::new(
        Policy::default()
            .with_capabilities(Capabilities::new().write_roots([PathBuf::from("/tmp/writer")])),
    );

    assert!(reader.capabilities().has_read_access());
    assert!(!reader.capabilities().has_write_access());
    assert!(writer.capabilities().has_write_access());
    assert!(!writer.capabilities().has_read_access());

    assert!(!Rc::ptr_eq(&reader, &writer));
}

/// Checks that `render` rejects new focus handles for the same reason it rejects
/// `InputState.new(...)`. A fresh handle on each render would lose track of
/// focus on the next rebuild.
#[gpui::test]
fn a_focus_handle_cannot_be_created_during_render(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";

export default class Late extends View {
  render(cx) {
    return div().track_focus(cx.focus_handle());
  }
}
"#;
    let view_type = runtime.load_source("late-focus", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("a focus handle created in render must be refused");

    let message = error.to_string();
    assert!(
        message.contains("cannot run during render"),
        "the error must name the phase: {message}"
    );
    assert!(
        message.contains("init()"),
        "and where the handle belongs instead: {message}"
    );
}

#[gpui::test]
fn an_existing_focus_handle_cannot_focus_during_render(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";

export default class LateFocus extends View {
  init(_props, cx) { this.focus = cx.focus_handle(); }
  render(cx) {
    this.focus.focus();
    return div();
  }
}
"#;
    let view_type = runtime
        .load_source("late-focus-mutation", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("focus mutation during render must be refused");

    assert!(
        error
            .to_string()
            .contains("cannot run during render or layout"),
        "the error must explain the phase boundary: {error}"
    );
}

/// Focuses the element that tracks the script's handle and reads the recorded
/// chord from the next frame. An `on_key_down` entry in the description alone
/// could hide a disconnected handler. Checking only the key could miss dropped
/// modifiers.
#[gpui::test]
fn a_script_hears_the_keys_typed_at_a_focused_element(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Keys extends View {
  init(_props, cx) {
    this.handle = cx.focus_handle();
    this.pressed = [];
    this.released = [];
  }

  render(_cx) {
    return v_flex()
      .w(200)
      .h(100)
      .child(
        div()
          .id("surface")
          .w(200)
          .h(60)
          .tab_index(1)
          .track_focus(this.handle)
          .on_key_down((event, cx) => {
            this.pressed.push(`${event.keystroke}/${event.key}/${event.is_held}`);
            cx.notify();
          })
          .on_key_up((event, cx) => {
            this.released.push(event.keystroke);
            cx.notify();
          }),
      )
      .child(div().child(`down=${this.pressed.join(" ")} up=${this.released.join(" ")}`));
  }
}
"#;
    let view_type = runtime.load_source("keys", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    // Make the view the window root. A detached draw would leave the element
    // off the focus path that GPUI uses to route key events.
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("root view")
        .read_with(&context, |root, _| root.0.clone());

    let handles = runtime.entities().focus_handles();
    assert_eq!(handles.len(), 1, "the script created one focus handle");
    context.update(|window, cx| handles[0].focus(window, cx));
    context.update(|window, cx| window.draw(cx).clear(cx));

    context.simulate_keystrokes("cmd-s escape");
    // `simulate_keystrokes` uses `Window::dispatch_keystroke` to send only a
    // `KeyDownEvent`. Send the release directly to exercise `on_key_up`.
    context.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("escape").expect("keystroke"),
    });
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("down=cmd-s/s/false escape/escape/false"),
        "each press must arrive as the whole chord, the bare key and the held flag: {tree}"
    );
    assert!(
        tree.contains("up=escape"),
        "a release must arrive on the same focus path as a press: {tree}"
    );
}

/// Sends modifier changes to the focused element without pressing another key.
#[gpui::test]
fn a_script_hears_modifier_changes_at_a_focused_element(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Modifiers extends View {
  init(_props, cx) {
    this.handle = cx.focus_handle();
    this.changes = [];
  }

  render(_cx) {
    return v_flex()
      .w(200)
      .h(100)
      .child(
        div()
          .id("surface")
          .w(200)
          .h(60)
          .tab_index(1)
          .track_focus(this.handle)
          .on_modifiers_changed((event, cx) => {
            this.changes.push([
              event.modifiers.shift,
              event.modifiers.control,
              event.modifiers.alt,
              event.modifiers.platform,
              event.modifiers.function,
              event.capslock.on,
            ].join("/"));
            cx.notify();
          }),
      )
      .child(div().child(this.changes.join(" ")));
  }
}
"#;
    let view_type = runtime.load_source("modifiers", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("root view")
        .read_with(&context, |root, _| root.0.clone());

    let handles = runtime.entities().focus_handles();
    assert_eq!(handles.len(), 1, "the script created one focus handle");
    context.update(|window, cx| handles[0].focus(window, cx));
    context.update(|window, cx| window.draw(cx).clear(cx));

    context.simulate_event(gpui::ModifiersChangedEvent {
        modifiers: gpui::Modifiers {
            control: true,
            function: true,
            ..Default::default()
        },
        capslock: gpui::Capslock { on: true },
    });
    context.simulate_event(gpui::ModifiersChangedEvent::default());
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("false/true/false/false/true/true false/false/false/false/false/false"),
        "modifier press and release must preserve GPUI's complete event payload: {tree}"
    );
}

/// Routes a chord through GPUI's keymap and the window's focus path. The
/// script adds the binding, sets the element's key context, and registers a
/// handler by action ID. The shell uses `ShellAction` to carry every script
/// action ID.
///
/// Send an unbound chord too. A handler that fired on every keystroke would
/// otherwise pass.
#[gpui::test]
fn a_script_binds_a_chord_and_the_action_reaches_its_handler(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Pane extends View {
  init(_props, cx) {
    this.handle = cx.focus_handle();
    this.log = [];
    cx.bind_keys([
      { keystroke: "cmd-s", action: "save", context: "Pane" },
      { keystroke: "ctrl-shift-k", action: "close", context: "Pane" },
    ]);
  }

  render(_cx) {
    return v_flex()
      .w(200)
      .h(100)
      .child(
        div()
          .id("pane")
          .w(200)
          .h(60)
          .key_context("Pane")
          .tab_index(1)
          .track_focus(this.handle)
          .on_action("save", (event, cx) => {
            this.log.push(event.action);
            cx.notify();
          })
          .on_action("close", (event, cx) => {
            this.log.push(event.action);
            cx.notify();
          }),
      )
      .child(div().child(`log=${this.log.join(" ")}`));
  }
}
"#;
    let view_type = runtime.load_source("actions", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("root view")
        .read_with(&context, |root, _| root.0.clone());

    let handles = runtime.entities().focus_handles();
    context.update(|window, cx| handles[0].focus(window, cx));
    context.update(|window, cx| window.draw(cx).clear(cx));

    // `cmd-q` is unbound and should reach neither handler.
    context.simulate_keystrokes("cmd-s cmd-q ctrl-shift-k");
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("log=save close"),
        "each bound chord must reach the handler registered for its action, \
         and an unbound one must reach none: {tree}"
    );
}

/// Presses the trigger of an open accordion item. Base passes the item's `open`
/// state through the header, so the script draws all five parts but sets the
/// state only once. The trigger requests the opposite state and should report
/// `false`.
#[gpui::test]
fn an_accordion_item_passes_its_open_state_down_to_its_trigger(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import {
  v_flex,
  Accordion,
  AccordionItem,
  AccordionHeader,
  AccordionPanel,
  AccordionTrigger,
} from "gpui-base";

export default class Faq extends View {
  init(_props, _cx) {
    this.open = "first";
    this.log = [];
  }

  item(key, title, body) {
    return AccordionItem.new()
      .open(this.open === key)
      .header(
        AccordionHeader.new(
          AccordionTrigger.new(`${key}-trigger`)
            .w(200)
            .h(40)
            .on_change((open, cx) => {
              this.log.push(`${key}:${open}`);
              cx.notify();
            })
            .child(title),
        ).aria_level(2),
      )
      .panel(AccordionPanel.new().keep_mounted(key === "second").child(body));
  }

  render(_cx) {
    return v_flex()
      .child(
        Accordion.new("faq")
          .child(this.item("first", "One", "answer-one"))
          .child(this.item("second", "Two", "answer-two")),
      )
      .child(div().child(`log=${this.log.join(" ")}`));
  }
}
"#;
    let view_type = runtime.load_source("accordion", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("root view")
        .read_with(&context, |root, _| root.0.clone());

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("Accordion \"faq\"") && tree.contains("AccordionTrigger \"first-trigger\""),
        "the root and each trigger must keep the ids they were built with: {tree}"
    );
    assert!(
        tree.contains("@header") && tree.contains("@panel"),
        "the header and panel must be recorded as slots, not as ordinary children: {tree}"
    );
    assert!(
        tree.contains(":aria_level[Number(2.0)]") && tree.contains(":keep_mounted"),
        "the announced heading level and the mounting policy must reach their parts: {tree}"
    );

    // Click the first item's 40 px trigger. That item starts open.
    context.simulate_click(point(px(20.), px(20.)), Modifiers::default());
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("log=first:false"),
        "pressing the trigger of an open item must ask for it to close, which it can only \
         know from the item's own state: {tree}"
    );
}

/// Checks that a date string selects a single day rather than starting a range.
/// Both can hold one date, but Base uses `Date::Single` for a single selection
/// and `Date::Range` for a pair with an unset end. Only the single selection is
/// complete.
#[gpui::test]
fn a_single_calendar_date_is_not_stored_as_an_open_range(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View } from "sitka-gpui";
import { v_flex, CalendarState } from "gpui-base";

export default class Picker extends View {
  init(_props, _cx) {
    this.calendar = CalendarState.new();
    this.calendar.set_value("2026-08-15");
  }
  render(_cx) {
    return v_flex().child(`value=${this.calendar.value()}`);
  }
}
"#;
    let view_type = runtime.load_source("single-date", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let view = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate");
    draw(&mut context, &view);

    let state = runtime
        .entities()
        .first_calendar()
        .expect("the script created a calendar state");
    let date = context.update(|_, cx| state.read(cx).date());
    assert!(
        matches!(date, gpui_base::Date::Single(Some(_))),
        "a plain string must select one day, not open a range: got {date:?}"
    );
    assert!(
        date.is_single(),
        "base has to agree it is a single date, because its own logic branches on that"
    );
}

/// Sends both complete and open ranges through `Date::Range`. JavaScript must
/// receive a pair even when the end date is unset.
#[gpui::test]
fn a_calendar_range_survives_the_round_trip_as_a_range(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View } from "sitka-gpui";
import { v_flex, CalendarState } from "gpui-base";

export default class Picker extends View {
  init(_props, _cx) {
    // One state, read twice. Two would make which one the Rust side inspects
    // depend on a hash order.
    this.calendar = CalendarState.new();
    this.calendar.set_value(["2026-08-03", "2026-08-09"]);
    this.read = this.calendar.value();
    this.calendar.set_value(["2026-08-03", null]);
    this.open = this.calendar.value();
  }
  render(_cx) {
    // Joined rather than JSON, because the debug tree escapes quotes and an
    // assertion full of backslashes says less than the value it checks.
    const show = (v) => (Array.isArray(v) ? `pair(${v.join("|")})` : `single(${v})`);
    return v_flex()
      .child(`value=${show(this.read)}`)
      .child(`open=${show(this.open)}`);
  }
}
"#;
    let view_type = runtime.load_source("range", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let view = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate");
    draw(&mut context, &view);

    let state = runtime
        .entities()
        .first_calendar()
        .expect("the script created a calendar state");
    let date = context.update(|_, cx| state.read(cx).date());
    // The last assignment left the range incomplete. Only the Rust variant
    // distinguishes it from a single selection with the same date.
    assert!(
        matches!(date, gpui_base::Date::Range(Some(_), None)),
        "a pair with an unset end must stay a range, not become a single date: got {date:?}"
    );
    assert!(
        !date.is_single(),
        "base branches on this, and a range mistaken for a single date takes the \
         wrong branch in every one of them"
    );

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("value=pair(2026-08-03|2026-08-09)"),
        "a range must read back as a pair, not as its start: {tree}"
    );
    assert!(
        tree.contains("open=pair(2026-08-03|)"),
        "a range whose end is not chosen yet must stay a pair, which is the whole \
         difference between it and a single date: {tree}"
    );
}

/// Checks that the prelude exposes the script APIs under their documented
/// names. A host binding can work in isolation but still be missing from the
/// prelude.
///
/// Call the window getters. For methods that change the window, check only
/// that they're functions to avoid side effects like toggling fullscreen.
#[gpui::test]
fn every_added_script_api_is_reachable_under_its_documented_name(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import {
  v_flex,
  Avatar,
  AvatarImage,
  AvatarFallback,
  Accordion,
  AccordionItem,
  AccordionHeader,
  AccordionPanel,
  AccordionTrigger,
  Pagination,
  pagination_items,
  CalendarState,
} from "gpui-base";

export default class Surface extends View {
  init(_props, cx) {
    this.missing = [];
    this.calendar = CalendarState.new();

    // `cx` members, and the one call that installs a keymap.
    for (const name of ["stop_propagation", "propagate", "bind_keys"]) {
      if (typeof cx[name] !== "function") this.missing.push(`cx.${name}`);
    }
    cx.bind_keys([{ keystroke: "ctrl-alt-y", action: "smoke" }]);

    // `window` members. The reads are called; the mutations are only probed,
    // because zooming a test window is not a breadth check.
    for (const name of [
      "rem_size", "line_height", "viewport_size", "bounds", "mouse_position",
      "appearance", "is_window_active", "is_fullscreen", "is_maximized",
      "set_rem_size", "refresh", "focus_next", "focus_prev",
      "activate_window", "minimize_window", "zoom_window", "toggle_fullscreen",
      "dispatch_action",
    ]) {
      if (typeof window[name] !== "function") this.missing.push(`window.${name}`);
    }
    for (const read of [
      "rem_size", "line_height", "viewport_size", "bounds", "mouse_position",
      "appearance", "is_window_active", "is_fullscreen", "is_maximized",
    ]) {
      if (window[read]() === undefined) this.missing.push(`window.${read}() answered nothing`);
    }

    // The calendar handle's own surface.
    for (const name of [
      "month_days", "year", "month", "today", "value", "set_value",
      "next_month", "prev_month", "on", "release",
    ]) {
      if (typeof this.calendar[name] !== "function") this.missing.push(`CalendarState.${name}`);
    }
    this.calendar.on("change", () => {});
  }

  render(_cx) {
    // Every new element method, on one element, plus every new constructor.
    const probe = div()
      .on_key_down(() => {})
      .on_key_up(() => {})
      .on_mouse_down("left", () => {})
      .on_mouse_up("right", () => {})
      .on_mouse_down_out(() => {})
      .on_scroll_wheel(() => {})
      .on_action("smoke", () => {})
      .key_context("Smoke")
      .aria_level(2)
      .keep_mounted(true);

    const avatar = Avatar.new()
      .image(AvatarImage.new("a.png"))
      .fallback(AvatarFallback.new().child("AB"));

    const accordion = Accordion.new("acc").child(
      AccordionItem.new()
        .open(true)
        .header(AccordionHeader.new(AccordionTrigger.new("t").on_change(() => {})))
        .panel(AccordionPanel.new().child("body")),
    );

    const pager = Pagination.new("pager").child(
      div().child(`items=${pagination_items(2, 9, 5).length}`),
    );

    return v_flex()
      .child(probe)
      .child(avatar)
      .child(accordion)
      .child(pager)
      .child(div().child(`grid=${this.calendar.month_days()[0].length > 0}`))
      .child(div().child(`missing=[${this.missing.join(", ")}]`));
  }
}
"#;
    let view_type = runtime.load_source("smoke", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("root view")
        .read_with(&context, |root, _| root.0.clone());

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("missing=[]"),
        "every documented name must be reachable under that name: {tree}"
    );
    assert!(
        tree.contains("items=5") && tree.contains("grid=true"),
        "the two calculations must answer something usable, not an empty list: {tree}"
    );
}

/// Checks the week boundaries in the calendar grid. August 2026 starts on a
/// Saturday and spans six weeks. The first week includes six days of July,
/// and the last extends into September. Calling `prev_month` should switch the
/// grid to July.
#[gpui::test]
fn a_calendar_state_answers_the_month_grid_and_moves_it(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex, CalendarState } from "gpui-base";

export default class Month extends View {
  init(_props, cx) {
    this.calendar = CalendarState.new();
    this.calendar.set_value("2026-08-15");
    // The state opens on today's month, so it is moved onto a known one: the
    // grid's shape is what is being asserted, and it has to be the same shape
    // whenever this test runs.
    while (this.calendar.year() > 2026 || (this.calendar.year() === 2026 && this.calendar.month() > 8)) {
      this.calendar.prev_month();
    }
    while (this.calendar.year() < 2026 || (this.calendar.year() === 2026 && this.calendar.month() < 8)) {
      this.calendar.next_month();
    }
    this.august = this.calendar.month_days()[0];
    this.calendar.prev_month();
    this.july = this.calendar.month_days()[0];
  }

  render(_cx) {
    return v_flex()
      .child(div().child(`weeks=${this.august.length}`))
      .child(div().child(`first=${this.august[0].join(",")}`))
      .child(div().child(`last=${this.august[this.august.length - 1].join(",")}`))
      .child(div().child(`moved=${this.july[1][0]}`))
      .child(div().child(`value=${this.calendar.value()}`));
  }
}
"#;
    let view_type = runtime.load_source("calendar", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let view = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate");
    draw(&mut context, &view);

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("weeks=6"),
        "August 2026 starts on a Saturday and needs six weeks: {tree}"
    );
    assert!(
        tree.contains(
            "first=2026-07-26,2026-07-27,2026-07-28,2026-07-29,2026-07-30,2026-07-31,2026-08-01"
        ),
        "the first week must lead with the previous month's days: {tree}"
    );
    assert!(
        tree.contains(
            "last=2026-08-30,2026-08-31,2026-09-01,2026-09-02,2026-09-03,2026-09-04,2026-09-05"
        ),
        "the last week must run into the next month: {tree}"
    );
    assert!(
        tree.contains("moved=2026-07-05"),
        "prev_month must answer a different grid, not the same one: {tree}"
    );
    assert!(
        tree.contains("value=2026-08-15"),
        "a single date must round-trip as a plain string: {tree}"
    );
}

/// Checks the page numbers and gaps from `pagination_items`. The root provides a
/// navigation landmark and the script supplies the buttons. Use enough pages
/// to need two ellipses and check the range of pages each represents.
#[gpui::test]
fn pagination_items_lay_out_the_pages_and_their_gaps(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex, Pagination, pagination_items } from "gpui-base";

const describe = (items) =>
  items.map((item) => (item.ellipsis ? `[${item.ellipsis[0]}-${item.ellipsis[1]}]` : item.page)).join(" ");

export default class Pager extends View {
  render(_cx) {
    return v_flex()
      .child(
        Pagination.new("results")
          .accessibility_label("Results")
          .child(div().child(`middle=${describe(pagination_items(10, 20, 7))}`)),
      )
      .child(div().child(`short=${describe(pagination_items(2, 4, 7))}`))
      .child(div().child(`single=${describe(pagination_items(1, 1, 7))}`));
  }
}
"#;
    let view_type = runtime.load_source("pagination", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let view = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate");
    draw(&mut context, &view);

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("middle=1 [2-7] 8 9 10 11 12 [13-19] 20"),
        "a current page in the middle of twenty must keep both ends, hold a window of \
         five around it, and collapse each broken run into a gap naming the pages it \
         covers: {tree}"
    );
    assert!(
        tree.contains("short=1 2 3 4"),
        "a total that fits needs no gaps at all: {tree}"
    );
    assert!(
        tree.contains("single="),
        "one page is not a control, and lays out nothing: {tree}"
    );
    assert!(
        tree.contains("Pagination \"results\""),
        "the root must carry the id it was built with: {tree}"
    );
}

/// Renders an `Avatar` with and without an image. Base chooses the image slot
/// if present and the fallback otherwise. The script supplies the size, shape,
/// and background.
#[gpui::test]
fn an_avatar_renders_its_image_or_its_fallback(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View } from "sitka-gpui";
import { v_flex, Avatar, AvatarImage, AvatarFallback } from "gpui-base";

export default class People extends View {
  render(_cx) {
    return v_flex()
      .child(
        Avatar.new()
          .w(40)
          .h(40)
          .rounded_full()
          .image(AvatarImage.new("avatars/ada.png").size_full())
          .fallback(AvatarFallback.new().child("AL")),
      )
      .child(
        Avatar.new()
          .w(40)
          .h(40)
          .child(AvatarFallback.new().child("GH")),
      )
      .child(Avatar.new().w(40).h(40).fallback(AvatarFallback.new().child("BB")));
  }
}
"#;
    let view_type = runtime.load_source("avatar", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let view = context
        .update(|window, cx| runtime.instantiate_view(&view_type, window, cx))
        .expect("instantiate");
    draw(&mut context, &view);

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("AvatarImage") && tree.contains("avatars/ada.png"),
        "the image slot must carry the path it was built with: {tree}"
    );
    assert!(
        tree.contains("\"AL\"") && tree.contains("\"BB\""),
        "both fallbacks must be described, whichever one base ends up drawing: {tree}"
    );
    assert!(
        tree.contains("\"GH\""),
        "a fallback passed as an ordinary child is still described: {tree}"
    );
}

/// Checks that an unhandled action reaches the outer element. All script
/// actions share one Rust type, so each element has one listener that matches
/// actions by ID. The listener must explicitly resume propagation when it
/// doesn't handle an ID.
#[gpui::test]
fn an_unclaimed_action_carries_on_to_an_outer_element(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Nested extends View {
  init(_props, cx) {
    this.handle = cx.focus_handle();
    this.log = [];
    cx.bind_keys([
      { keystroke: "ctrl-shift-i", action: "inner" },
      { keystroke: "ctrl-shift-o", action: "outer" },
    ]);
  }

  render(_cx) {
    return v_flex()
      .w(200)
      .h(120)
      .child(
        div()
          .id("outer")
          .w(200)
          .h(80)
          .on_action("outer", (event, cx) => {
            this.log.push(`outer:${event.action}`);
            cx.notify();
          })
          .child(
            div()
              .id("inner")
              .w(200)
              .h(40)
              .tab_index(1)
              .track_focus(this.handle)
              .on_action("inner", (event, cx) => {
                this.log.push(`inner:${event.action}`);
                cx.notify();
              }),
          ),
      )
      .child(div().child(`log=${this.log.join(" ")}`));
  }
}
"#;
    let view_type = runtime.load_source("action-bubble", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("root view")
        .read_with(&context, |root, _| root.0.clone());

    let handles = runtime.entities().focus_handles();
    context.update(|window, cx| handles[0].focus(window, cx));
    context.update(|window, cx| window.draw(cx).clear(cx));

    // Focus stays on the inner element. Only the outer element handles the
    // second action.
    context.simulate_keystrokes("ctrl-shift-i ctrl-shift-o");
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("log=inner:inner outer:outer"),
        "an action the inner element does not handle must reach the outer one: {tree}"
    );
}

/// Checks that `render` can read the window's actual measurements but can't
/// change the window mid-frame.
#[gpui::test]
fn the_window_answers_its_measurements_and_refuses_changes_during_render(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Metrics extends View {
  render(_cx) {
    const viewport = window.viewport_size();
    const rem = window.rem_size();
    let refused = "no";
    try {
      window.set_rem_size(20);
    } catch (_) {
      refused = "yes";
    }
    return v_flex().child(
      div().child(
        `viewport=${viewport.width}x${viewport.height} rem=${rem} ` +
          `appearance=${window.appearance()} refused=${refused}`,
      ),
    );
  }
}
"#;
    let view_type = runtime.load_source("metrics", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("root view")
        .read_with(&context, |root, _| root.0.clone());

    let expected = context.update(|window, _| window.viewport_size());
    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains(&format!(
            "viewport={}x{}",
            f32::from(expected.width),
            f32::from(expected.height)
        )),
        "the viewport a script reads must be the one the window has: {tree}"
    );
    assert!(
        tree.contains("rem=16"),
        "the rem size must be the window's own, not a placeholder: {tree}"
    );
    assert!(
        tree.contains("appearance=light"),
        "the appearance must reduce to one of the two a script can draw for: {tree}"
    );
    assert!(
        tree.contains("refused=yes"),
        "changing the window from inside render() must be refused: {tree}"
    );
}

/// Checks pointer presses and releases on the element and presses outside it.
/// GPUI delivers the first two as events that bubble from the hitbox. It
/// delivers outside presses during capture. A left press on the same element
/// must not trigger the right-button handler.
#[gpui::test]
fn a_script_hears_presses_releases_and_presses_outside(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Surface extends View {
  init(_props, _cx) {
    this.log = [];
  }

  render(_cx) {
    return v_flex()
      .w(300)
      .h(200)
      .child(
        div()
          .id("target")
          .w(100)
          .h(50)
          .on_mouse_down("left", (event, cx) => {
            this.log.push(`down:${event.button}:${event.click_count}`);
            cx.notify();
          })
          .on_mouse_down("right", (event, cx) => {
            this.log.push(`context:${event.button}`);
            cx.notify();
          })
          .on_mouse_up("left", (event, cx) => {
            this.log.push(`up:${event.button}`);
            cx.notify();
          })
          .on_mouse_down_out((_event, cx) => {
            this.log.push("outside");
            cx.notify();
          }),
      )
      .child(div().child(`log=${this.log.join(" ")}`));
  }
}
"#;
    let view_type = runtime.load_source("mouse", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("root view")
        .read_with(&context, |root, _| root.0.clone());

    // Press inside the 100 × 50 px box and then well outside it.
    let inside = point(px(20.), px(20.));
    let outside = point(px(250.), px(160.));
    context.simulate_mouse_move(inside, gpui::MouseButton::Left, Modifiers::default());
    context.simulate_mouse_down(inside, gpui::MouseButton::Left, Modifiers::default());
    context.simulate_mouse_up(inside, gpui::MouseButton::Left, Modifiers::default());
    context.simulate_mouse_move(outside, gpui::MouseButton::Left, Modifiers::default());
    context.simulate_mouse_down(outside, gpui::MouseButton::Left, Modifiers::default());
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("log=down:left:1 up:left outside"),
        "a press and release inside, then a press outside, and no right-button \
         handler firing for a left press: {tree}"
    );
}

/// Sends key and pointer events to Base controls. The description alone can't
/// show whether GPUI calls the script's handlers on the elements Base builds.
///
/// Key events follow the focus path. Both `Button` and `Checkbox` accept a focus
/// handle from the script. A `Tab` takes no such handle, but its hitbox can still
/// receive pointer events.
#[gpui::test]
fn input_reaches_a_base_control_not_only_a_plain_element(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex, Button, Checkbox, Tab } from "gpui-base";

export default class Toolbar extends View {
  init(_props, cx) {
    this.button = cx.focus_handle();
    this.check = cx.focus_handle();
    this.log = [];
  }

  render(_cx) {
    return v_flex()
      .child(
        Tab.new("first")
          .w(200)
          .h(40)
          // Right, not left: base's own `Tab` stops propagation on a left
          // press, so a left handler here would be testing that rather than
          // the wiring.
          .on_mouse_down("right", (event, cx) => {
            this.log.push(`tab:${event.button}`);
            cx.notify();
          })
          .child("One"),
      )
      .child(
        Button.new("save")
          .w(200)
          .h(40)
          .tab_index(1)
          .track_focus(this.button)
          .on_key_down((event, cx) => {
            this.log.push(`button:${event.keystroke}`);
            cx.notify();
          })
          .child("Save"),
      )
      .child(
        Checkbox.new("wrap")
          .w(200)
          .h(40)
          .tab_index(2)
          .track_focus(this.check)
          .on_key_down((event, cx) => {
            this.log.push(`checkbox:${event.keystroke}`);
            cx.notify();
          })
          .child("Wrap"),
      )
      .child(div().child(`log=${this.log.join(" ")}`));
  }
}
"#;
    let view_type = runtime.load_source("control-input", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("root view")
        .read_with(&context, |root, _| root.0.clone());

    let handles = runtime.entities().focus_handles();
    assert_eq!(handles.len(), 2, "the script created two focus handles");

    context.update(|window, cx| handles[0].focus(window, cx));
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.simulate_keystrokes("cmd-s");

    context.update(|window, cx| handles[1].focus(window, cx));
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.simulate_keystrokes("space");

    // The tab occupies the first 40 px of the window.
    context.simulate_mouse_move(
        point(px(20.), px(20.)),
        gpui::MouseButton::Right,
        Modifiers::default(),
    );
    context.simulate_mouse_down(
        point(px(20.), px(20.)),
        gpui::MouseButton::Right,
        Modifiers::default(),
    );
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("button:cmd-s"),
        "a key typed at a Button must reach the handler written on it: {tree}"
    );
    assert!(tree.contains("checkbox:space"), "and at a Checkbox: {tree}");
    assert!(
        tree.contains("tab:right"),
        "a press on a Tab must reach it even though a key never could, because a \
         pointer event travels the hitbox rather than the focus path: {tree}"
    );
}

/// Sends two keystrokes along the same focus path. By default both handlers
/// receive the first one. The inner handler calls `cx.stop_propagation()` on
/// the second to keep it from reaching the outer handler.
#[gpui::test]
fn stop_propagation_keeps_a_key_event_at_the_element_that_handled_it(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Nested extends View {
  init(_props, cx) {
    this.handle = cx.focus_handle();
    this.log = [];
  }

  render(_cx) {
    return v_flex()
      .w(200)
      .h(120)
      .child(
        div()
          .id("outer")
          .w(200)
          .h(60)
          .on_key_down((event, cx) => {
            this.log.push(`outer:${event.key}`);
            cx.notify();
          })
          .child(
            div()
              .id("inner")
              .w(200)
              .h(30)
              .tab_index(1)
              .track_focus(this.handle)
              .on_key_down((event, cx) => {
                this.log.push(`inner:${event.key}`);
                if (event.key === "b") {
                  cx.stop_propagation();
                }
                cx.notify();
              }),
          ),
      )
      .child(div().child(`log=${this.log.join(" ")}`));
  }
}
"#;
    let view_type = runtime.load_source("propagation", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("root view")
        .read_with(&context, |root, _| root.0.clone());

    let handles = runtime.entities().focus_handles();
    context.update(|window, cx| handles[0].focus(window, cx));
    context.update(|window, cx| window.draw(cx).clear(cx));

    context.simulate_keystrokes("a b");
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("log=inner:a outer:a inner:b"),
        "`a` must reach both handlers and `b` must stop at the inner one: {tree}"
    );
}

/// Follows the script's `tab_index` order with the `ShellRoot` Tab binding.
/// Compare the window's focus with the script's handles after each keystroke.
#[gpui::test]
fn the_tab_key_walks_the_focus_order_a_script_declared(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex, Button, Checkbox, Toggle } from "gpui-base";

export default class Form extends View {
  init(_props, cx) {
    this.handles = [
      cx.focus_handle(),
      cx.focus_handle(),
      cx.focus_handle(),
      cx.focus_handle(),
    ];
  }

  render(cx) {
    return v_flex()
      .w(300)
      .h(200)
      .child(
        Button.new("save")
          .w(200).h(40)
          .tab_index(1)
          .track_focus(this.handles[0])
          .child("Save"))
      .child(
        Checkbox.new("remember")
          .w(200).h(40)
          .tab_index(2)
          .track_focus(this.handles[1])
          .child("Remember"))
      .child(
        Toggle.new("bold")
          .w(200).h(40)
          .tab_index(3)
          .track_focus(this.handles[2])
          .child("Bold"))
      .child(
        div()
          .id("custom")
          .w(200).h(40)
          .tab_index(4)
          .track_focus(this.handles[3])
          .child("Custom"));
  }
}
"#;
    let view_type = runtime.load_source("tab-order", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let (_root, context) = cx.add_window_view(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        let view = cx.new(|_| ScriptView::new(runtime_for_view, object));
        crate::root::ShellRoot::new(view.into(), window, cx)
    });
    context.update(|window, cx| window.draw(cx).clear(cx));

    let handles = runtime.entities().focus_handles();
    assert_eq!(handles.len(), 4, "the script created four focus handles");

    // `ShellRoot` needs a focus path to dispatch Tab. Give the window initial
    // focus directly, then send keystrokes.
    assert_eq!(context.update(|window, cx| window.focused(cx)), None);
    context.update(|window, cx| window.focus_next(cx));

    // The script numbers a button, a checkbox, a toggle, and a plain element
    // in that order. The first three use Base's focus builders and the last
    // uses GPUI's.
    for (step, expected) in handles.iter().enumerate() {
        context.simulate_keystrokes("tab");
        assert_eq!(
            context.update(|window, cx| window.focused(cx)).as_ref(),
            Some(expected),
            "Tab {} must land on the handle the script declared there",
            step + 1
        );
    }

    context.simulate_keystrokes("shift-tab");
    assert_eq!(
        context.update(|window, cx| window.focused(cx)),
        Some(handles[2].clone()),
        "Shift-Tab must walk the same order backwards"
    );
}

/// Checks that `is_focused()` reports the focus that the script requested and
/// GPUI assigned. The script reads the result on the next render.
#[gpui::test]
fn a_tracked_handle_reports_the_focus_it_was_given(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex, Button } from "gpui-base";

export default class Panel extends View {
  init(_props, cx) { this.target = cx.focus_handle(); }

  render(cx) {
    return v_flex()
      .w(300)
      .h(120)
      .child(`focused: ${this.target.is_focused()}`)
      .child(
        div()
          .id("mover")
          .w(300).h(40)
          .on_click((_event, cx) => { this.target.focus(); cx.notify(); })
          .child("Move focus"))
      .child(
        Button.new("target")
          .w(200).h(40)
          .track_focus(this.target)
          .child("Target"));
  }
}
"#;
    let view_type = runtime.load_source("tracked-focus", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        ScriptView::new(runtime_for_view, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));

    let view = window.root(&mut context).expect("view");
    let described = |context: &mut VisualTestContext| {
        context.update(|_, cx| {
            view.read(cx)
                .snapshot()
                .map(crate::RenderSnapshot::debug_tree)
                .unwrap_or_default()
        })
    };
    assert!(
        described(&mut context).contains("text \"focused: false\""),
        "nothing has focus before the script asks for it"
    );

    // Click the nonfocusable element above the button. Only the script can
    // move focus to the button in response to this press.
    context.simulate_click(point(px(10.), px(30.)), Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));

    let handles = runtime.entities().focus_handles();
    assert_eq!(handles.len(), 1);
    assert_eq!(
        context.update(|window, cx| window.focused(cx)),
        Some(handles[0].clone()),
        "focus() must move the window's focus to the script's handle"
    );
    assert!(
        described(&mut context).contains("text \"focused: true\""),
        "and the next render must read it back: {}",
        described(&mut context)
    );
}

/// Checks that the description includes the role, selection state, and active
/// descendant.
#[gpui::test]
fn accessibility_semantics_reach_the_description(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Options extends View {
  init() { this.chosen = 1; }
  render(cx) {
    const names = ["Daily", "Weekly"];
    return v_flex()
      .role("list_box")
      .accessibility_label("Cadence")
      .children(
        names.map((name, index) =>
          div()
            .id(`cadence-${index}`)
            .role("list_box_option")
            .aria_selected(index === this.chosen)
            .when(index === this.chosen, (el) => el.aria_active_descendant())
            .child(name)));
  }
}
"#;
    let view_type = runtime.load_source("options", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let tree = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect("render");

    assert!(
        tree.contains(":role[Str(\"list_box\")]"),
        "the container's role must survive into the description: {tree}"
    );
    assert!(
        tree.contains(":aria_selected[Bool(true)]") && tree.contains(":aria_selected[Bool(false)]"),
        "each option says whether it is the chosen one: {tree}"
    );
    assert_eq!(
        tree.matches(":aria_active_descendant").count(),
        1,
        "exactly one option is the active descendant: {tree}"
    );

    // Draw the tree too. A `role` requires a stateful element, so the plain
    // container needs an identity.
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime, object)));
    draw(&mut context, &view);
}

/// Checks that `role` rejects an unknown name at the call site instead of
/// silently omitting the role from the accessibility tree.
#[gpui::test]
fn an_unknown_role_fails_where_it_was_written(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";

export default class Wrong extends View {
  render(cx) { return div().role("listbox"); }
}
"#;
    let view_type = runtime.load_source("wrong-role", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("a name that is not a role must fail at the script call site");

    assert!(
        error.to_string().contains("unknown accessibility role"),
        "got: {error}"
    );
}

/// A popover with a configurable initial `open` state. Its trigger starts 100 px
/// from the top of the window. The top-left anchor puts part of the content
/// below the trigger so a click there can only hit the content.
const POPOVER: &str = r#"
import { View, div } from "sitka-gpui";
import { v_flex, Popover } from "gpui-base";

export default class Menu extends View {
  init() { this.open = OPEN; this.hits = 0; }

  render(cx) {
    return v_flex()
      .w(400)
      .h(400)
      .child(div().w(400).h(100))
      .child(
        Popover.new("menu")
          .anchor("top_left")
          .open(this.open)
          .on_open_change((open, cx) => { this.open = open; cx.notify(); })
          .trigger(div().w(300).h(40).child("Open"))
          .content(
            div()
              .id("body")
              .w(200)
              .h(160)
              .on_click((_event, cx) => { this.hits += 1; cx.notify(); })
              .child(`Body: ${this.hits}`),
          ),
      );
  }
}
"#;

/// Returns a point inside the popover and below the trigger.
fn inside_the_surface() -> gpui::Point<gpui::Pixels> {
    point(px(100.), px(200.))
}

/// Returns a point inside the trigger.
fn on_the_trigger() -> gpui::Point<gpui::Pixels> {
    point(px(100.), px(120.))
}

/// Renders the popover, clicks where its content would appear, and returns the
/// resulting description.
fn popover_tree(cx: &mut TestAppContext, open: bool) -> String {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = POPOVER.replace("OPEN", if open { "true" } else { "false" });
    let view_type = runtime.load_source("menu.js", &source).expect("load");

    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        ScriptView::new(runtime_for_view, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    // The popup measures its trigger during paint and positions the surface
    // on the next frame.
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.simulate_click(inside_the_surface(), Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));

    let view = window.root(&mut context).expect("view");
    context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    })
}

/// Checks that the open popover accepts clicks on its content and records the
/// trigger and content as slots rather than children.
#[gpui::test]
fn an_open_popover_draws_its_content_where_it_can_be_clicked(cx: &mut TestAppContext) {
    let tree = popover_tree(cx, true);

    assert!(tree.contains("Popover \"menu\""), "missing popover: {tree}");
    assert!(
        tree.contains("@trigger") && tree.contains("@content"),
        "both slots must be described as slots: {tree}"
    );
    assert!(
        tree.contains("text \"Body: 1\""),
        "an open popover must draw its content, so the click must land: {tree}"
    );
}

#[gpui::test]
fn a_closed_popover_describes_its_content_without_drawing_it(cx: &mut TestAppContext) {
    let tree = popover_tree(cx, false);

    assert!(
        tree.contains(":open[Bool(false)]"),
        "the closed state must be described: {tree}"
    );
    // The trigger shows that the popover itself is on screen. Only drawing
    // the content depends on `open`.
    assert!(
        tree.contains("@content"),
        "a closed popover still describes its content: {tree}"
    );
    assert!(
        tree.contains("text \"Open\""),
        "the trigger is drawn either way: {tree}"
    );
    assert!(
        !tree.contains("text \"Body: 1\""),
        "a closed popover draws no content, so there is nothing there to click: {tree}"
    );
}

/// Checks that the script receives changes through `on_open_change` and passes
/// the new state back through `open`.
///
/// The description always includes the content. To check visibility, click
/// 60 px below the trigger before and after dismissing the popover. Only the
/// open popover should register the click.
#[gpui::test]
fn a_popover_reports_the_open_state_the_pointer_changed(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = POPOVER.replace("OPEN", "false");
    let view_type = runtime.load_source("menu.js", &source).expect("load");

    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        ScriptView::new(runtime_for_view, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = |context: &mut VisualTestContext| {
        let view = window.root(context).expect("view");
        context.update(|_, cx| {
            view.read(cx)
                .snapshot()
                .map(crate::RenderSnapshot::debug_tree)
                .unwrap_or_default()
        })
    };

    context.simulate_click(on_the_trigger(), Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));
    let opened = tree(&mut context);
    assert!(
        opened.contains(":open[Bool(true)]"),
        "pressing the trigger must report the new open state to the script: {opened}"
    );

    context.simulate_click(inside_the_surface(), Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));
    let clicked = tree(&mut context);
    assert!(
        clicked.contains("text \"Body: 1\""),
        "the content the script re-rendered must be on screen and clickable: {clicked}"
    );

    // Click below and to the right of the surface to dismiss it.
    context.simulate_click(point(px(300.), px(380.)), Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));
    let dismissed = tree(&mut context);
    assert!(
        dismissed.contains(":open[Bool(false)]"),
        "pressing outside must report the surface closed: {dismissed}"
    );

    context.simulate_click(inside_the_surface(), Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));
    let after = tree(&mut context);
    assert!(
        after.contains("text \"Body: 1\""),
        "a dismissed popover draws nothing, so the second click must not land: {after}"
    );
}

/// Passes an unknown corner name to `anchor`. The script should get an error
/// instead of a surface in the default corner.
#[gpui::test]
fn an_unknown_anchor_is_rejected_at_the_call_site(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { Popover } from "gpui-base";

export default class BadAnchor extends View {
  render(cx) { return Popover.new("menu").anchor("topLeft"); }
}
"#;
    let view_type = runtime.load_source("bad-anchor", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("an unknown anchor must fail at the script call site");

    let message = error.to_string();
    for name in crate::materialize::ANCHOR_NAMES {
        assert!(
            message.contains(name),
            "the error must list every legal corner, and `{name}` is missing: {message}"
        );
    }
}

/// Hovers over a `HoverCard` trigger until the script's content appears, then
/// moves the pointer away to check that the card closes.
#[gpui::test]
fn a_hover_card_opens_after_its_delay_and_closes_once_the_pointer_leaves(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex, HoverCard } from "gpui-base";

export default class Card extends View {
  init() { this.hits = 0; }

  render(cx) {
    return v_flex()
      .w(400)
      .h(400)
      .child(div().w(400).h(100))
      .child(
        HoverCard.new("card")
          .anchor("top_left")
          .open_delay(50)
          .close_delay(50)
          .trigger(div().w(300).h(40).child("Hover"))
          .content(
            div()
              .id("body")
              .w(200)
              .h(160)
              .on_click((_event, cx) => { this.hits += 1; cx.notify(); })
              .child(`Body: ${this.hits}`),
          ),
      );
  }
}
"#;
    let view_type = runtime.load_source("card.js", source).expect("load");

    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        ScriptView::new(runtime_for_view, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = |context: &mut VisualTestContext| {
        let view = window.root(context).expect("view");
        context.update(|_, cx| {
            view.read(cx)
                .snapshot()
                .map(crate::RenderSnapshot::debug_tree)
                .unwrap_or_default()
        })
    };
    let settle = |context: &mut VisualTestContext| {
        context
            .executor()
            .advance_clock(std::time::Duration::from_millis(60));
        context.run_until_parked();
        context.update(|window, cx| window.draw(cx).clear(cx));
        context.update(|window, cx| window.draw(cx).clear(cx));
    };

    context.simulate_mouse_move(on_the_trigger(), None, Modifiers::default());
    settle(&mut context);

    context.simulate_click(inside_the_surface(), Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));
    let opened = tree(&mut context);
    assert!(
        opened.contains("HoverCard \"card\""),
        "missing hover card: {opened}"
    );
    assert!(
        opened.contains("text \"Body: 1\""),
        "resting on the trigger must put the content on screen, where a click reaches it: \
         {opened}"
    );

    context.simulate_mouse_move(point(px(350.), px(380.)), None, Modifiers::default());
    settle(&mut context);

    context.simulate_click(inside_the_surface(), Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));
    let closed = tree(&mut context);
    assert!(
        closed.contains("text \"Body: 1\""),
        "the card closes once the pointer leaves, so the second click must not land: {closed}"
    );
}

/// A select with fixed click targets. A 60 px button focuses the select.
/// After a 40 px spacer, the 300 × 40 px trigger starts at y = 100.
/// The 200 × 160 px list uses the top-left anchor, so a click below the
/// trigger can reach the list without hitting the trigger.
const SELECT: &str = r#"
import { View, div } from "sitka-gpui";
import { v_flex, Select, Popup } from "gpui-base";

export default class Picker extends View {
  init(_props, cx) {
    this.trigger_focus = cx.focus_handle();
    this.list_focus = cx.focus_handle();
    this.open = false;
    this.chosen = "none";
    this.confirms = 0;
    this.dismisses = 0;
  }

  list() {
    return v_flex()
      .id("list")
      .w(200)
      .h(160)
      .track_focus(this.list_focus)
      .role("list_box")
      .child(
        div()
          .id("option-cn")
          .w(200)
          .h(120)
          .role("list_box_option")
          .aria_selected(this.chosen === "CN")
          .aria_active_descendant()
          .on_click((_event, cx) => { this.chosen = "CN"; cx.notify(); })
          .child("China"));
  }

  render(cx) {
    return v_flex()
      .w(400)
      .h(400)
      .child(
        div()
          .id("focus")
          .w(400)
          .h(60)
          .on_click((_event, cx) => { this.trigger_focus.focus(); cx.notify(); })
          .child("Focus"))
      .child(div().w(400).h(40))
      .child(
        Select.new("country")
          .accessibility_label("Country")
          .open(this.open)
          .track_focus(this.trigger_focus)
          .content_focus_handle(this.list_focus)
          .on_open_change((open, cx) => { this.open = open; cx.notify(); })
          .on_confirm((_event, cx) => { this.confirms += 1; cx.notify(); })
          .on_dismiss((_event, cx) => { this.dismisses += 1; cx.notify(); })
          .child(
            Popup.new(
              "country-popup",
              div()
                .id("trigger")
                .w(300)
                .h(40)
                .on_click((_event, cx) => { this.open = !this.open; cx.notify(); })
                .child("Choose"))
              .anchor("top_left")
              .when(this.open, (el) => el.content(this.list()))))
      .child(
        `open:${this.open} chosen:${this.chosen} confirm:${this.confirms} dismiss:${this.dismisses}`);
  }
}
"#;

/// Returns a point on the select's trigger.
fn on_the_select_trigger() -> gpui::Point<gpui::Pixels> {
    point(px(100.), px(120.))
}

/// Returns a point inside the open list but outside the trigger.
fn inside_the_list() -> gpui::Point<gpui::Pixels> {
    point(px(100.), px(200.))
}

/// Opens a window on [`SELECT`] and returns its context and script view.
fn select_harness(cx: &mut TestAppContext) -> (VisualTestContext, gpui::Entity<ScriptView>) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let view_type = runtime.load_source("picker.js", SELECT).expect("load");

    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        ScriptView::new(runtime_for_view, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    // The popup measures the trigger on one frame and positions the surface
    // on the next.
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window.root(&mut context).expect("view");
    (context, view)
}

fn described(context: &mut VisualTestContext, view: &gpui::Entity<ScriptView>) -> String {
    context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    })
}

/// Draws two frames so the popup can measure its trigger and then position
/// new content.
fn settle_popup(context: &mut VisualTestContext) {
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.update(|window, cx| window.draw(cx).clear(cx));
}

/// Opens a select with the pointer, dismisses it with Escape, and reopens it
/// with Down Arrow. A click 60 px below the trigger should reach the list only
/// while it's open.
///
/// Escape reports `on_dismiss` before `on_open_change` so the script can commit
/// a pending value. When the select reopens, the script stores the new state
/// and fills the popup's `content` slot on the next render.
#[gpui::test]
fn a_select_carries_its_open_state_both_ways_and_draws_its_list_in_a_popup(
    cx: &mut TestAppContext,
) {
    let (mut context, view) = select_harness(cx);

    let before = described(&mut context, &view);
    assert!(
        before.contains("Select \"country\"") && before.contains("Popup \"country-popup\""),
        "both roots must reach the description: {before}"
    );
    assert!(
        before.contains("open:false"),
        "a select starts shut: {before}"
    );

    // The script handles the trigger click and draws the list in the popup.
    context.simulate_click(on_the_select_trigger(), Modifiers::default());
    settle_popup(&mut context);
    let opened = described(&mut context, &view);
    assert!(
        opened.contains("open:true"),
        "pressing the trigger must open the select: {opened}"
    );
    assert!(
        opened.contains(":aria_active_descendant[]"),
        "the script marks its own highlighted option; the root cannot: {opened}"
    );

    context.simulate_click(inside_the_list(), Modifiers::default());
    settle_popup(&mut context);
    let chosen = described(&mut context, &view);
    assert!(
        chosen.contains("chosen:CN"),
        "an open select must draw its list where a click reaches it: {chosen}"
    );

    // Focus the select first. GPUI dispatches Escape along the focus path.
    context.simulate_click(point(px(10.), px(30.)), Modifiers::default());
    settle_popup(&mut context);
    context.simulate_keystrokes("escape");
    settle_popup(&mut context);
    let dismissed = described(&mut context, &view);
    assert!(
        dismissed.contains("dismiss:1"),
        "Escape must report the dismissal: {dismissed}"
    );
    assert!(
        dismissed.contains("open:false"),
        "and then the close, so the script can stop drawing the list: {dismissed}"
    );

    context.simulate_click(inside_the_list(), Modifiers::default());
    settle_popup(&mut context);
    let after = described(&mut context, &view);
    assert!(
        after.contains("open:false"),
        "a closed select draws no list, so the click in it opens nothing: {after}"
    );

    // The script passes the value from `on_open_change` back through `open`.
    context.simulate_keystrokes("down");
    settle_popup(&mut context);
    let reopened = described(&mut context, &view);
    assert!(
        reopened.contains("open:true"),
        "the down arrow must report the new open state back to the script: {reopened}"
    );
}

/// Exercises both uses of Enter in Base. Enter opens a closed select and
/// confirms the choice in an open one.
#[gpui::test]
fn enter_confirms_an_open_select_and_opens_a_shut_one(cx: &mut TestAppContext) {
    let (mut context, view) = select_harness(cx);

    context.simulate_click(point(px(10.), px(30.)), Modifiers::default());
    settle_popup(&mut context);

    context.simulate_keystrokes("enter");
    settle_popup(&mut context);
    let opened = described(&mut context, &view);
    assert!(
        opened.contains("open:true") && opened.contains("confirm:0"),
        "Enter on a shut select opens it and confirms nothing: {opened}"
    );

    context.simulate_keystrokes("enter");
    settle_popup(&mut context);
    let confirmed = described(&mut context, &view);
    assert!(
        confirmed.contains("confirm:1"),
        "Enter on an open select confirms, with no payload to carry: {confirmed}"
    );
}

/// Checks that `Popup` reports a missing trigger at the call site. Without a
/// trigger the popup has nowhere to anchor its content.
#[gpui::test]
fn a_popup_without_a_trigger_is_refused_at_the_call_site(cx: &mut TestAppContext) {
    let message = render_error(
        cx,
        "popup-trigger",
        r#"
import { div, View } from "sitka-gpui";
import { Popup } from "gpui-base";

export default class NoTrigger extends View {
  render(cx) { return Popup.new("menu"); }
}
"#,
    );
    assert!(
        message.contains("Popup.new(id, trigger)"),
        "the error must name the constructor: {message}"
    );
}

/// Checks that `Popup` rejects camel case just as `Popover` does. All anchored
/// surfaces share the same table of corner names.
#[gpui::test]
fn a_popup_with_an_unknown_anchor_is_refused_at_the_call_site(cx: &mut TestAppContext) {
    let message = render_error(
        cx,
        "popup-anchor",
        r#"
import { View, div } from "sitka-gpui";
import { Popup } from "gpui-base";

export default class BadAnchor extends View {
  render() { return Popup.new("menu", div()).anchor("bottomLeft"); }
}
"#,
    );
    for name in crate::materialize::ANCHOR_NAMES {
        assert!(
            message.contains(name),
            "the error must list every legal corner, and `{name}` is missing: {message}"
        );
    }
}

/// Checks that the error explains why `DatePicker::new` requires a focus handle.
/// Base takes it in the constructor and has no builder method to add it later.
#[gpui::test]
fn a_date_picker_without_a_focus_handle_says_why_it_needs_one(cx: &mut TestAppContext) {
    let message = render_error(
        cx,
        "date-picker-handle",
        r#"
import { div, View } from "sitka-gpui";
import { DatePicker } from "gpui-base";

export default class NoHandle extends View {
  render() { return DatePicker.new("due"); }
}
"#,
    );
    assert!(
        message.contains("DatePicker.new(id, focus_handle)"),
        "the error must name the constructor: {message}"
    );
    assert!(
        message.contains("cx.focus_handle()"),
        "and where a handle comes from: {message}"
    );
    assert!(
        message.contains("no builder to supply one later"),
        "and why it cannot simply be set afterwards: {message}"
    );
}

/// Moves focus to the date picker in tab order and checks that Enter and
/// Escape leave it there. The script owns the date and supplies the trigger's
/// focus handle and `open` state.
///
/// Base scopes its key bindings to key contexts, but its `DatePicker` sets none.
/// The picker in `crates/component` adds a `DatePicker` context and bindings.
/// The shell supplies neither, so Enter and Escape can't change the open state.
/// Update the `.d.ts` if the shell gains those bindings.
#[gpui::test]
fn a_date_picker_carries_focus_and_an_announced_open_state(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex, DatePicker } from "gpui-base";

export default class Due extends View {
  init(_props, cx) {
    this.focus = cx.focus_handle();
    this.open = false;
  }

  render(cx) {
    return v_flex()
      .w(400)
      .h(400)
      .child(
        DatePicker.new("due", this.focus)
          .open(this.open)
          .w(300)
          .h(40)
          .on_open_change((open, cx) => { this.open = open; cx.notify(); })
          .child(`open:${this.open}`));
  }
}
"#;
    let view_type = runtime.load_source("due.js", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let (_root, context) = cx.add_window_view(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        let view = cx.new(|_| ScriptView::new(runtime_for_view, object));
        crate::root::ShellRoot::new(view.into(), window, cx)
    });
    context.update(|window, cx| window.draw(cx).clear(cx));

    let handles = runtime.entities().focus_handles();
    assert_eq!(handles.len(), 1, "the script created one focus handle");

    // The handle passed to the constructor should be the picker's tab stop.
    context.update(|window, cx| window.focus_next(cx));
    assert_eq!(
        context.update(|window, cx| window.focused(cx)).as_ref(),
        Some(&handles[0]),
        "the constructor's handle must be the picker's tab stop"
    );

    // Neither key should move focus away from the picker.
    context.simulate_keystrokes("escape");
    context.simulate_keystrokes("enter");
    context.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(
        context.update(|window, cx| window.focused(cx)).as_ref(),
        Some(&handles[0]),
        "nothing takes the keyboard away from the picker either"
    );
}

/// Holds the pointer over a button until Base's half-second delay expires.
/// The `ShellRoot` overlay can show a tooltip after the render that described
/// it has finished.
///
/// `TooltipOverlay` doesn't expose its current content. Observe notifications
/// instead. Expect one when the tooltip appears and another when the grace
/// period expires after the pointer leaves.
#[gpui::test]
fn a_tooltip_reaches_the_window_overlay_after_the_pointer_rests(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex, Button } from "gpui-base";

export default class Toolbar extends View {
  render(cx) {
    return v_flex()
      .w(400)
      .h(400)
      .child(
        Button.new("save")
          .w(300)
          .h(40)
          .tooltip("Save the document")
          .child("Save"));
  }
}
"#;
    let view_type = runtime.load_source("toolbar.js", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let (root, context) = cx.add_window_view(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        let view = cx.new(|_| ScriptView::new(runtime_for_view, object));
        crate::root::ShellRoot::new(view.into(), window, cx)
    });
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = context.update(|_, cx| {
        root.read(cx)
            .content()
            .clone()
            .downcast::<ScriptView>()
            .ok()
            .expect("the root was given a script view")
            .read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains(r#":tooltip[Str("Save the document")]"#),
        "the label has to survive into the description: {tree}"
    );

    let overlay = context
        .update(|window, cx| crate::root::ShellRoot::tooltip_overlay(window, cx))
        .expect("a ShellRoot owns its window's tooltip layer");
    let shows = Rc::new(Cell::new(0usize));
    let counter = Rc::clone(&shows);
    let _subscription =
        context.update(|_, cx| cx.observe(&overlay, move |_, _| counter.set(counter.get() + 1)));

    // Moving across a toolbar shouldn't show a tooltip immediately.
    context.simulate_mouse_move(point(px(20.), px(20.)), None, Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(
        shows.get(),
        0,
        "a tooltip must not appear the instant it is hovered"
    );

    context
        .executor()
        .advance_clock(std::time::Duration::from_millis(600));
    context.run_until_parked();
    assert_eq!(
        shows.get(),
        1,
        "resting on the trigger must put the label up"
    );

    // Draw the overlay to exercise label placement and the entrance animation.
    context.update(|window, cx| window.draw(cx).clear(cx));

    context.simulate_mouse_move(point(px(20.), px(300.)), None, Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));
    context
        .executor()
        .advance_clock(std::time::Duration::from_millis(400));
    context.run_until_parked();
    assert_eq!(
        shows.get(),
        2,
        "leaving the trigger must take the label away again"
    );
}

/// Moves the pointer directly between two buttons. GPUI can report entry into
/// the right button before it reports leaving the left one. The late leave
/// must not cancel the new tooltip.
#[gpui::test]
fn a_tooltip_stays_up_after_the_pointer_moves_onto_the_next_button(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View } from "sitka-gpui";
import { h_flex, v_flex, Button } from "gpui-base";

export default class Toolbar extends View {
  render(cx) {
    return v_flex()
      .w(400)
      .h(400)
      .child(
        h_flex()
          .child(Button.new("edit").w(100).h(40).tooltip("Edit").child("Edit"))
          .child(Button.new("branch").w(100).h(40).tooltip("Branch").child("Branch")));
  }
}
"#;
    let view_type = runtime.load_source("toolbar.js", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let (_, context) = cx.add_window_view(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        let view = cx.new(|_| ScriptView::new(runtime_for_view, object));
        crate::root::ShellRoot::new(view.into(), window, cx)
    });
    context.update(|window, cx| window.draw(cx).clear(cx));

    let overlay = context
        .update(|window, cx| crate::root::ShellRoot::tooltip_overlay(window, cx))
        .expect("a ShellRoot owns its window's tooltip layer");
    let notified = Rc::new(Cell::new(0usize));
    let counter = Rc::clone(&notified);
    let _subscription =
        context.update(|_, cx| cx.observe(&overlay, move |_, _| counter.set(counter.get() + 1)));

    context.simulate_mouse_move(point(px(50.), px(20.)), None, Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));
    context
        .executor()
        .advance_clock(std::time::Duration::from_millis(600));
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(notified.get(), 1, "Edit's tooltip shows");

    context.simulate_mouse_move(point(px(150.), px(20.)), None, Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));
    context
        .executor()
        .advance_clock(std::time::Duration::from_millis(200));
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(notified.get(), 2, "Branch's tooltip replaces Edit's");

    context
        .executor()
        .advance_clock(std::time::Duration::from_secs(2));
    context.run_until_parked();
    assert_eq!(
        notified.get(),
        2,
        "and stays up while the pointer rests on Branch"
    );
}

/// Checks that `tooltip` rejects non-string arguments at the call site. The
/// error must explain that the binding doesn't support an element as content.
/// A function fails earlier during argument conversion, just as it does for
/// `id`, so it gets a different message.
#[gpui::test]
fn a_tooltip_that_is_not_a_string_is_refused_at_the_call_site(cx: &mut TestAppContext) {
    let message = render_error(
        cx,
        "label.js",
        r#"
import { div, View } from "sitka-gpui";
import { Button } from "gpui-base";

export default class Toolbar extends View {
  render() {
    return Button.new("save").tooltip(42).child("Save");
  }
}
"#,
    );
    assert!(
        message.contains("tooltip(text) expects a string"),
        "the message has to name the method and the type it wanted: {message}"
    );
    assert!(
        message.contains("not bound yet"),
        "and has to say that the element form is the thing that is missing: {message}"
    );

    let message = render_error(
        cx,
        "label.js",
        r#"
import { div, View } from "sitka-gpui";
import { Button } from "gpui-base";

export default class Toolbar extends View {
  render() {
    return Button.new("save").tooltip(() => "Save").child("Save");
  }
}
"#,
    );
    assert!(
        message.contains("`tooltip` does not take a function"),
        "a function is the mistake a script is most likely to make here: {message}"
    );
}

/// Renders `source` once and returns the error message.
fn render_error(cx: &mut TestAppContext, name: &str, source: &str) -> String {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let view_type = runtime.load_source(name, source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("the script must fail where the call was written")
        .to_string()
}
const RESIZABLE: &str = r#"
import { View, div } from "sitka-gpui";
import { h_resizable, resizable_panel } from "gpui-base";

export default class Workspace extends View {
  init() { this.sizes = []; }
  render(cx) {
    return h_resizable("workspace")
      .w(400)
      .h(200)
      .on_resize((sizes, cx) => { this.sizes = sizes.map((size) => Math.round(size)); cx.notify(); })
      .child(
        resizable_panel()
          .size(220)
          .size_range(120, 320)
          .child(div().size_full().child("Sidebar")))
      .child(resizable_panel().visible(true).child(`Editor ${this.sizes.join("/")}`));
  }
}
"#;

/// Drags a panel boundary and checks the widths reported to the script.
/// The group needs each panel's description. Converting a `ResizablePanel` to an
/// `AnyElement` first would lose `size`, `size_range`, and `visible`.
///
/// The window stores the widths under the group ID. The script can receive the
/// new widths in pixels without managing panel sizes itself.
#[gpui::test]
fn a_resizable_group_sizes_its_panels_and_reports_a_drag(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let view_type = runtime
        .load_source("workspace.js", RESIZABLE)
        .expect("load");

    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        ScriptView::new(runtime_for_view, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.update(|window, cx| window.draw(cx).clear(cx));

    let view = window.root(&mut context).expect("view");
    let tree = |context: &mut VisualTestContext| {
        context.update(|_, cx| {
            view.read(cx)
                .snapshot()
                .map(crate::RenderSnapshot::debug_tree)
                .unwrap_or_default()
        })
    };

    let described = tree(&mut context);
    assert!(
        described.contains("h_resizable \"workspace\""),
        "the axis is the constructor, so the dump has to name which one: {described}"
    );
    assert!(
        described.contains("resizable_panel :panel_size[Number(220.0)]"),
        "a panel's initial size is the panel's, not a width and a height: {described}"
    );
    assert!(
        described.contains(":size_range[Number(120.0), Number(320.0)]"),
        "both ends of the range must survive into the description: {described}"
    );
    assert!(
        described.contains(":panel_visible[Bool(true)]"),
        "visibility is a panel builder, so it must be described: {described}"
    );

    // The handle extends 4 px on either side of x = 220. Draw a frame after
    // each event because the group uses the previous frame's state to find
    // the panel being dragged.
    context.simulate_mouse_down(
        point(px(218.), px(100.)),
        gpui::MouseButton::Left,
        Modifiers::default(),
    );
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.simulate_mouse_move(
        point(px(240.), px(100.)),
        Some(gpui::MouseButton::Left),
        Modifiers::default(),
    );
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.simulate_mouse_move(
        point(px(300.), px(100.)),
        Some(gpui::MouseButton::Left),
        Modifiers::default(),
    );
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.simulate_mouse_up(
        point(px(300.), px(100.)),
        gpui::MouseButton::Left,
        Modifiers::default(),
    );
    context.update(|window, cx| window.draw(cx).clear(cx));

    let dragged = tree(&mut context);
    assert!(
        dragged.contains("text \"Editor 300/100\""),
        "the drag must reach the script as a plain array of pixel sizes: {dragged}"
    );
}

/// Checks that the script gets an error at the call site if it uses
/// `resizable_panel()` outside a group. Base reads the panel's size from the
/// group's state and panics without it.
#[gpui::test]
fn a_resizable_panel_outside_a_group_is_refused_at_the_call_site(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { resizable_panel } from "gpui-base";

export default class Loose extends View {
  render(cx) {
    return div().child(resizable_panel().child("Nowhere"));
  }
}
"#;
    let view_type = runtime.load_source("loose.js", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("a panel outside a group must fail at the script call site");

    assert!(
        error.to_string().contains("h_resizable"),
        "the error must name where a panel belongs: {error}"
    );
}

#[gpui::test]
fn a_resizable_panel_rejects_a_reversed_size_range(cx: &mut TestAppContext) {
    let message = render_error(
        cx,
        "reversed-panel-range.js",
        r#"
import { div, View } from "sitka-gpui";
import { h_resizable, resizable_panel } from "gpui-base";

export default class Workspace extends View {
  render() {
    return h_resizable("workspace")
      .child(resizable_panel().size_range(300, 100))
      .child(resizable_panel());
  }
}
"#,
    );
    assert!(
        message.contains("maximum") && message.contains("minimum"),
        "the range must be refused before a drag reaches Rust clamp: {message}"
    );
}

/// Builds a virtual list script with extra code in the item renderer. A fixed
/// height makes the visible range predictable. The view records the range
/// requested during prepaint so the test can read it after layout.
fn virtual_list_source(extra: &str) -> String {
    format!(
        r#"
import {{ div, View }} from "sitka-gpui";
import {{ v_flex, v_virtual_list }} from "gpui-base";

export default class Rows extends View {{
  init() {{
    this.range = [0, 0];
    this.clicked = -1;
    this.refused = "";
  }}

  render(cx) {{
    return v_flex()
      .w(300)
      .h(400)
      .child(
        v_flex()
          .h(200)
          .child(
            v_virtual_list("rows", 500, 20, (index) => String(index), (range) => {{
              this.range = [range.start, range.end];
              const items = [];
              for (let index = range.start; index < range.end; index++) {{
                const row = div().h(20).child(`row ${{index}}`);
                {extra}
                items.push(row);
              }}
              return items;
            }}).on_item_click((key, cx) => {{
              this.clicked = key;
              cx.notify();
            }}),
          ),
      )
      .child(`range ${{this.range[0]}}..${{this.range[1]}} clicked ${{this.clicked}} refused ${{this.refused}}`);
  }}
}}
"#
    )
}

#[gpui::test]
fn a_secondary_press_on_a_row_reports_its_key_and_the_press(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View, div } from "sitka-gpui";
import { v_flex, v_virtual_list } from "gpui-base";

export default class Rows extends View {
  init() {
    this.items = ["alpha", "beta", "gamma"];
    this.pressed = "none";
    this.clicked = "none";
  }
  render(cx) {
    return v_flex()
      .w(300)
      .h(200)
      .child(
        v_virtual_list(
          "rows",
          this.items.length,
          40,
          (index) => this.items[index],
          (range) => {
            const rows = [];
            for (let index = range.start; index < range.end; index++) {
              rows.push(div().h(40).child(this.items[index]));
            }
            return rows;
          },
        )
          .on_item_click((key, cx) => {
            this.clicked = key;
            cx.notify();
          })
          .on_item_secondary_click((key, event, cx) => {
            this.pressed = `${key} ${event.button} at ${Math.round(event.local_position.y)} of ${Math.round(event.bounds.height)}`;
            cx.notify();
          }),
      )
      .child(`pressed ${this.pressed} clicked ${this.clicked}`);
  }
}
"#;
    let view_type = runtime
        .load_source("pressed-list.js", source)
        .expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("view")
        .read_with(&context, |root, _| root.0.clone());

    // Press 10 px into the second row. It spans y = 40..80.
    context.simulate_mouse_move(
        point(px(150.), px(50.)),
        gpui::MouseButton::Right,
        Modifiers::default(),
    );
    context.simulate_mouse_down(
        point(px(150.), px(50.)),
        gpui::MouseButton::Right,
        Modifiers::default(),
    );
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    // A secondary press reports the row key and an offset within the row.
    // It shouldn't fire the click handler.
    assert!(
        tree.contains("pressed beta right at 10 of 40 clicked none"),
        "a right press must reach the list's secondary handler with the row it landed on:\n{tree}"
    );
}

/// Rebuilds the view to read what the item renderer recorded during layout.
/// Layout runs after the script has described the view and doesn't trigger a
/// new render on its own.
fn redraw_and_read(context: &mut VisualTestContext, view: &gpui::Entity<ScriptView>) -> String {
    context.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.invalidate();
            cx.notify();
        })
    });
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    })
}

/// Returns the last range requested from the item renderer.
fn reported_range(tree: &str) -> (usize, usize) {
    let text = tree
        .split("range ")
        .nth(1)
        .unwrap_or_else(|| panic!("no reported range in: {tree}"));
    let (start, rest) = text.split_once("..").expect("a start and an end");
    let end = rest
        .split(|character: char| !character.is_ascii_digit())
        .next()
        .expect("an end");
    (
        start.parse().expect("a start index"),
        end.parse().expect("an end index"),
    )
}

fn mount_virtual_list(
    cx: &mut TestAppContext,
    extra: &str,
) -> (
    Rc<ShellRuntime>,
    gpui::WindowHandle<RootedScriptView>,
    gpui::Entity<ScriptView>,
    VisualTestContext,
) {
    mount_list_source(cx, &virtual_list_source(extra))
}

fn scroll_by(context: &mut VisualTestContext, dy: f32) {
    context.simulate_event(gpui::ScrollWheelEvent {
        position: point(px(150.), px(100.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(dy))),
        ..Default::default()
    });
    context.update(|window, cx| window.draw(cx).clear(cx));
}

#[gpui::test]
fn a_virtual_list_describes_only_the_visible_window_and_follows_the_scroll(
    cx: &mut TestAppContext,
) {
    assert_the_visible_window_follows_the_scroll(cx, &virtual_list_source(""));
}

#[gpui::test]
fn a_virtual_lists_handlers_do_not_accumulate_while_it_is_scrolled(cx: &mut TestAppContext) {
    let (runtime, _window, view, mut context) = mount_virtual_list(cx, "");

    let settled = runtime.live_callbacks();
    assert!(
        settled > 0,
        "the list registers its renderer, key resolver and click handler"
    );

    // Scroll for 20 frames. Each frame measures one row and places the visible
    // range. Registering handlers during either pass would let the callback
    // count grow as the list scrolls.
    for step in 0..20 {
        scroll_by(&mut context, if step % 2 == 0 { -60. } else { 40. });
    }

    assert_eq!(
        runtime.live_callbacks(),
        settled,
        "scrolling must not register a single handler; rows are rebuilt every frame, so \
         anything registered from one would never be released"
    );

    // A successful rebuild keeps two generations of callbacks. Events can
    // still target the preceding frame until GPUI repaints. Older generations
    // must retire even as the script keeps rendering.
    for _ in 0..5 {
        redraw_and_read(&mut context, &view);
    }
    assert_eq!(
        runtime.live_callbacks(),
        settled * 2,
        "a rendered generation and the one it replaced, and nothing older"
    );
}

#[gpui::test]
fn a_row_cannot_register_a_handler_of_its_own(cx: &mut TestAppContext) {
    let (_runtime, _window, view, mut context) = mount_virtual_list(
        cx,
        "try { row.on_click(() => {}); } catch (error) { this.refused = String(error.message); }",
    );

    let tree = redraw_and_read(&mut context, &view);
    assert!(
        tree.contains("refused"),
        "the view reports what the row was told: {tree}"
    );
    let refused = tree
        .split("refused ")
        .nth(1)
        .unwrap_or_else(|| panic!("no refusal in: {tree}"));
    assert!(
        refused.contains("on_item_click"),
        "the refusal must name what to use instead: {refused}"
    );
}

/// Uses the enclosing render's `cx` in an item renderer. Helpers like
/// `label(text, cx)` and `surface(cx)` need that context even though GPUI calls
/// the renderer later during layout.
#[gpui::test]
fn an_item_renderer_may_use_the_cx_of_the_render_that_registered_it(cx: &mut TestAppContext) {
    let (_runtime, _window, view, mut context) = mount_virtual_list(
        cx,
        "try { row.text_color(cx.theme().colors.foreground); this.refused = \"none\"; } \
         catch (error) { this.refused = String(error.message); }",
    );

    let tree = redraw_and_read(&mut context, &view);
    assert!(
        tree.contains("refused none"),
        "the enclosing render's cx must still speak for a live call here: {tree}"
    );
}

/// Checks that the item renderer can use only the context of the render that
/// registered it. A replacement render invalidates the old `cx`.
#[gpui::test]
fn an_item_renderer_still_refuses_a_cx_from_an_earlier_render(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex, v_virtual_list } from "gpui-base";

export default class Rows extends View {
  init() {
    this.result = "not reached";
  }

  render(cx) {
    const previous = this.saved;
    this.saved = cx;
    return v_flex()
      .w(300)
      .h(400)
      .child(
        v_flex()
          .h(200)
          .child(
            v_virtual_list("rows", 500, 20, (index) => String(index), (range) => {
              const items = [];
              for (let index = range.start; index < range.end; index++) {
                items.push(div().h(20).child(`row ${index}`));
              }
              if (previous) {
                try {
                  previous.theme();
                  this.result = "accepted";
                } catch (error) {
                  this.result = "refused";
                }
              }
              return items;
            }),
          ),
      )
      .child(`result ${this.result}`);
  }
}
"#;
    let view_type = runtime.load_source("stale-rows.js", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("view")
        .read_with(&context, |root, _| root.0.clone());

    // The second pass tries the first pass's context. The third shows the
    // result of that attempt.
    redraw_and_read(&mut context, &view);
    let tree = redraw_and_read(&mut context, &view);
    assert!(
        tree.contains("result refused"),
        "only the render that registered the renderer is adopted: {tree}"
    );
}

#[gpui::test]
fn a_virtual_list_reports_which_row_was_clicked(cx: &mut TestAppContext) {
    assert_a_click_reports_the_row_key(cx, &virtual_list_source(""), 50.);
}

/// Delivers a queued click after the first handler reorders the collection.
/// The click must target the key from the previous snapshot, not the item
/// now at the same index.
#[gpui::test]
fn a_virtual_list_click_keeps_the_stable_item_key_across_reordering(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex, v_virtual_list } from "gpui-base";

export default class Rows extends View {
  init() {
    this.items = [{ key: "alpha" }, { key: "beta" }];
    this.clicked = [];
  }
  render(cx) {
    return v_flex()
      .w(300)
      .h(100)
      .child(
        v_virtual_list(
          "rows",
          this.items.length,
          40,
          (index) => this.items[index].key,
          (range) => {
            const rows = [];
            for (let index = range.start; index < range.end; index++) {
              rows.push(div().h(40).child(this.items[index].key));
            }
            return rows;
          },
        ).on_item_click((key, cx) => {
          this.clicked.push(key);
          this.items.reverse();
          cx.notify();
        }),
      )
      .child(`clicked ${this.clicked.join(",")}`);
  }
}
"#;
    let view_type = runtime.load_source("stable-list.js", source).expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        ScriptView::new(runtime_for_view, object)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window.root(&mut context).expect("view");

    let old_callback = context.update(|_, cx| {
        let snapshot = view.read(cx).snapshot().expect("initial snapshot");
        snapshot
            .arena()
            .node(snapshot.root())
            .expect("root")
            .children()
            .iter()
            .find_map(|child| {
                snapshot
                    .arena()
                    .node(*child)?
                    .ops()
                    .iter()
                    .find_map(|op| match op {
                        crate::spec::SpecOp::Callback("on_item_click", callback) => Some(*callback),
                        _ => None,
                    })
            })
            .expect("item click callback")
    });

    context.simulate_click(point(px(150.), px(20.)), Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));
    // Simulate a queued event with the key captured before the reorder.
    context.update(|window, cx| runtime.dispatch_item_key(old_callback, "alpha", window, cx));
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        tree.contains("clicked alpha,alpha"),
        "an old event must keep addressing the item that owned its hit box: {tree}"
    );
}

#[gpui::test]
fn item_sizes_are_taken_as_one_extent_or_one_per_item(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_flex, v_virtual_list, h_virtual_list } from "gpui-base";

export default class Both extends View {
  render(cx) {
    return v_flex()
      .child(v_virtual_list("uniform", 3, 20, (index) => String(index), () => []))
      .child(h_virtual_list("explicit", 3, [10, 20, 30], (index) => String(index), () => []));
  }
}
"#;
    let view_type = runtime.load_source("both.js", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");
    let tree = context.update(|window, cx| {
        runtime
            .render_to_spec(&object, None, window, cx)
            .expect("render")
    });

    // The list takes its item count separately. Both size arguments describe
    // three items here. Even a list of 100,000 uniform rows needs to pass only
    // one extent to Rust.
    assert!(
        tree.contains("v_virtual_list \"uniform\" \u{d7}3"),
        "a uniform extent must still size every item: {tree}"
    );
    assert!(
        tree.contains("h_virtual_list \"explicit\" \u{d7}3"),
        "an explicit list of extents must survive: {tree}"
    );
}

#[gpui::test]
fn item_sizes_that_disagree_with_the_item_count_are_refused(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_virtual_list } from "gpui-base";

export default class Mismatched extends View {
  render() {
    return v_virtual_list("rows", 3, [10, 20], (index) => String(index), () => []);
  }
}
"#;
    let view_type = runtime.load_source("mismatched.js", source).expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let error = context
        .update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
        .expect_err("two extents for three items must fail where it was written");
    assert!(
        error.to_string().contains("item sizes"),
        "the error must say which argument disagrees: {error}"
    );
}

#[gpui::test]
fn virtual_lists_share_one_bounded_host_allocation_budget_per_render(cx: &mut TestAppContext) {
    let message = render_error(
        cx,
        "oversized-lists.js",
        r#"
import { div, View } from "sitka-gpui";
import { v_flex, v_virtual_list } from "gpui-base";

export default class LargeLists extends View {
  render() {
    return v_flex()
      .child(v_virtual_list("first", 600000, 20, (index) => String(index), () => []))
      .child(v_virtual_list("second", 600000, 20, (index) => String(index), () => []));
  }
}
"#,
    );
    assert!(
        // All lazy lists in the render share this budget, including `list` and
        // `uniform_list`.
        message.contains("lists in one render"),
        "the error must identify the aggregate host allocation boundary: {message}"
    );
}

/// Changes a value captured by a dialog's content function. `open_dialog`
/// returns a depth rather than a view handle. The dialog must rebuild from
/// the script to show the new value.
#[gpui::test]
fn a_dialog_rebuilds_from_the_state_it_closes_over(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { View } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Probe extends View {
  init(_props, cx) {
    this.answer = "pending";
    cx.timer.after(5, () => {
      window.open_dialog(() => v_flex().child(`dialog:${this.answer}`), {});
    });
    cx.timer.after(30, () => {
      this.answer = "settled";
      window.refresh();
    });
  }
  render() {
    return v_flex().child(`view:${this.answer}`);
  }
}
"#;
    let view_type = runtime
        .load_source("dialog-rebuild.js", source)
        .expect("load");
    let runtime_for_view = Rc::clone(&runtime);
    let (root, context) = cx.add_window_view(move |window, cx| {
        let object = runtime_for_view
            .instantiate(&view_type, window, cx)
            .expect("instantiate");
        let view = cx.new(|_| ScriptView::new(runtime_for_view, object));
        crate::root::ShellRoot::new(view.into(), window, cx)
    });
    context
        .executor()
        .advance_clock(std::time::Duration::from_millis(10));
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let dialog = context
        .update(|_, cx| root.read(cx).topmost_dialog().cloned())
        .expect("the dialog the script opened")
        .downcast::<ScriptView>()
        .expect("a script dialog");
    let opened = context.update(|_, cx| {
        dialog
            .read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(opened.contains("dialog:pending"), "{opened}");

    // The timer changes the captured state and calls `window.refresh()` because
    // the script has no dialog handle to notify directly.
    context
        .executor()
        .advance_clock(std::time::Duration::from_millis(20));
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let refreshed = context.update(|_, cx| {
        dialog
            .read(cx)
            .snapshot()
            .map(crate::RenderSnapshot::debug_tree)
            .unwrap_or_default()
    });
    assert!(
        refreshed.contains("dialog:settled"),
        "the dialog must rebuild from the state it closes over:\n{refreshed}"
    );
}

#[gpui::test]
fn a_virtual_list_rejects_a_sparse_item_size_array_without_allocating_it(cx: &mut TestAppContext) {
    cx.update(|cx| crate::init(cx));
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let source = r#"
import { div, View } from "sitka-gpui";
import { v_virtual_list } from "gpui-base";

export default class SparseSizes extends View {
  render() {
    return v_virtual_list("rows", 2147483647, new Array(2147483647), (index) => String(index), () => []);
  }
}
"#;
    let view_type = runtime
        .load_source("sparse-sizes.js", source)
        .expect("load");
    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .expect("instantiate");

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        context.update(|window, cx| runtime.render_to_spec(&object, None, window, cx))
    }));
    let result = result.expect("a sparse array must not panic or abort the host");
    let error = result.expect_err("the sparse size array must be rejected");
    assert!(
        error.to_string().contains("item_sizes"),
        "the error must identify the oversized argument: {error}"
    );
}

/// Checks that retiring an application generation removes its native effects.
/// Each generation has its own keys, so a reload can't replace the old effects.
/// Waiting for the root view to close would accumulate one set per reload.
#[gpui::test]
fn retiring_an_application_generation_runs_its_app_effect_cleanups(cx: &mut TestAppContext) {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().unwrap();
    let directory = std::env::temp_dir().join(format!(
        "gpui-shell-app-effect-retire-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("main.js"),
        "export default class Effectful { render() { return \"effect\"; } }\n",
    )
    .unwrap();

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let view_type = context
        .update(|window, cx| {
            let (_scope, _) = crate::scope::enter_runtime(
                &runtime,
                window,
                cx,
                crate::scope::ScopePhase::Event,
                None,
            );
            runtime.load_app(&directory, "main.js")
        })
        .unwrap();
    let object = context
        .update(|window, cx| runtime.instantiate(&view_type, window, cx))
        .unwrap();
    let application = object.application_generation().unwrap();
    let runtime_for_view = runtime.clone();
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime_for_view, object)));

    let installs = Arc::new(AtomicUsize::new(0));
    let cleanups = Arc::new(AtomicUsize::new(0));
    let install_count = installs.clone();
    let cleanup_count = cleanups.clone();
    context
        .update(|window, cx| {
            runtime.schedule_component_app_effect(
                application.clone(),
                view.downgrade(),
                "menu-bar".to_owned(),
                "revision-1".to_owned(),
                window,
                cx,
                Box::new(move |_| {
                    install_count.fetch_add(1, Ordering::SeqCst);
                    Box::new(move |_: &mut gpui::App| {
                        cleanup_count.fetch_add(1, Ordering::SeqCst);
                    })
                }),
            )
        })
        .unwrap();
    context.run_until_parked();
    assert_eq!(
        installs.load(Ordering::SeqCst),
        1,
        "the effect must install"
    );
    assert_eq!(
        cleanups.load(Ordering::SeqCst),
        0,
        "an installed effect stays installed while its generation is live"
    );

    context.update(|_, cx| runtime.release_application_generation(&application, cx));

    assert_eq!(
        cleanups.load(Ordering::SeqCst),
        1,
        "retiring the generation must run the cleanup, not wait for the view"
    );
    let _ = std::fs::remove_dir_all(&directory);
}

// GPUI's lazy lists in JavaScript (`list` and `uniform_list`).

fn uniform_list_source() -> &'static str {
    r#"
import { div, View, uniform_list } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Rows extends View {
  init() {
    this.range = [0, 0];
    this.clicked = -1;
  }

  render(cx) {
    return v_flex()
      .w(300)
      .h(400)
      .child(
        v_flex()
          .h(200)
          .child(
            uniform_list("rows", 500, (index) => String(index), (range) => {
              this.range = [range.start, range.end];
              const items = [];
              for (let index = range.start; index < range.end; index++) {
                items.push(div().h(20).child(`row ${index}`));
              }
              return items;
            }).on_item_click((key, cx) => {
              this.clicked = key;
              cx.notify();
            }),
          ),
      )
      .child(`range ${this.range[0]}..${this.range[1]} clicked ${this.clicked}`);
  }
}
"#
}

/// Builds a list with alternating row heights. Measuring only the first row
/// would misplace later rows.
fn measured_list_source() -> &'static str {
    r#"
import { div, View, list } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Rows extends View {
  init() {
    this.lo = -1;
    this.hi = -1;
    this.shown = [-1, -1];
    this.clicked = -1;
  }

  render(cx) {
    // What the previous frame's layout asked for; the item renderer runs after
    // this render, from inside layout, so the report is always one frame old.
    this.shown = [this.lo, this.hi];
    this.lo = -1;
    this.hi = -1;
    return v_flex()
      .w(300)
      .h(400)
      .child(
        v_flex()
          .h(200)
          .child(
            list("rows", 500, (index) => String(index), (index) => {
              if (this.lo < 0 || index < this.lo) this.lo = index;
              if (index > this.hi) this.hi = index;
              return div().h(index % 2 === 0 ? 20 : 40).child(`row ${index}`);
            }).on_item_click((key, cx) => {
              this.clicked = key;
              cx.notify();
            }),
          ),
      )
      .child(`range ${this.shown[0]}..${this.shown[1] + 1} clicked ${this.clicked}`);
  }
}
"#
}

/// Scrolls a 200 px viewport that fits ten 20 px rows. Both `uniform_list`
/// and the virtual list should request a new range.
fn assert_the_visible_window_follows_the_scroll(cx: &mut TestAppContext, source: &str) {
    let (_runtime, _window, view, mut context) = mount_list_source(cx, source);

    let (start, end) = reported_range(&redraw_and_read(&mut context, &view));
    assert_eq!(start, 0, "an unscrolled list starts at its first item");
    assert!(
        (10..=13).contains(&end),
        "a 200px box of 20px rows shows about ten of five hundred, not {end}"
    );

    // Scroll down ten rows. The script should receive a new range starting
    // at row 10.
    scroll_by(&mut context, -200.);

    let (scrolled_start, scrolled_end) = reported_range(&redraw_and_read(&mut context, &view));
    assert_eq!(
        scrolled_start, 10,
        "200px of 20px rows is ten items; the window must start there"
    );
    assert!(
        scrolled_end > end,
        "the window must have moved down the collection: {scrolled_start}..{scrolled_end}"
    );
}

/// Clicks the third row and checks for its stable key, `2`. The caller supplies
/// a y coordinate that accounts for the row heights.
fn assert_a_click_reports_the_row_key(cx: &mut TestAppContext, source: &str, y: f32) {
    let (_runtime, _window, view, mut context) = mount_list_source(cx, source);

    context.simulate_click(point(px(150.), px(y)), Modifiers::default());
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = redraw_and_read(&mut context, &view);
    assert!(
        tree.contains("clicked 2"),
        "the click must arrive with the item's stable key: {tree}"
    );
}

/// Loads a script as the window's root view and draws it once. A temporary
/// element would disappear on the next frame, before the test could observe
/// the list across successive layout passes.
fn mount_list_source(
    cx: &mut TestAppContext,
    source: &str,
) -> (
    Rc<ShellRuntime>,
    gpui::WindowHandle<RootedScriptView>,
    gpui::Entity<ScriptView>,
    VisualTestContext,
) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let view_type = runtime.load_source("rows.js", source).expect("load");

    let runtime_for_view = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = runtime_for_view
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        RootedScriptView(view)
    });
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let view = window
        .root(&mut context)
        .expect("view")
        .read_with(&context, |root, _| root.0.clone());
    (runtime, window, view, context)
}

#[gpui::test]
fn a_uniform_list_describes_only_the_visible_window_and_follows_the_scroll(
    cx: &mut TestAppContext,
) {
    assert_the_visible_window_follows_the_scroll(cx, uniform_list_source());
}

#[gpui::test]
fn a_uniform_list_reports_which_row_was_clicked(cx: &mut TestAppContext) {
    assert_a_click_reports_the_row_key(cx, uniform_list_source(), 50.);
}

#[gpui::test]
fn a_list_measures_each_item_and_follows_the_scroll(cx: &mut TestAppContext) {
    let (_runtime, _window, view, mut context) = mount_list_source(cx, measured_list_source());

    let (start, end) = reported_range(&redraw_and_read(&mut context, &view));
    assert_eq!(start, 0, "an unscrolled list starts at its first item");
    // Seven alternating rows of 20 and 40 px fill the 200 px viewport. The
    // list measures a few more rows below it so it can scroll into them.
    assert!(
        (7..=13).contains(&end),
        "a 200px box of alternating 20px and 40px rows shows about seven plus the \
         overdraw band, not {end}"
    );

    scroll_by(&mut context, -200.);

    let (_, scrolled_end) = reported_range(&redraw_and_read(&mut context, &view));
    assert!(
        scrolled_end > end,
        "the window must have moved down the collection: ends at {scrolled_end}, was {end}"
    );
}

#[gpui::test]
fn a_list_reports_which_item_was_clicked(cx: &mut TestAppContext) {
    // The first three rows span 0..20, 20..60, and 60..80 px.
    assert_a_click_reports_the_row_key(cx, measured_list_source(), 70.);
}
