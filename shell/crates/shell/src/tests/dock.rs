//! End-to-end tests for the dock binding.
//!
//! A dock retains other views. GPUI draws its chrome during layout and handles
//! commands during event dispatch, so the tests run scripts in a window.
//!
//! To check the layout, read the output of `panels()` in the script's render
//! description. Inspecting `DockArea` directly could miss a broken binding.

use std::{ops::Deref as _, rc::Rc};

use gpui::{
    Context, IntoElement, Modifiers, ParentElement as _, Render, Styled as _, TestAppContext,
    VisualTestContext, Window, div, point, px, size,
};

use crate::{RenderSnapshot, ScriptView, ShellRuntime};

/// A window root that draws one script view at full size.
struct Host(gpui::Entity<ScriptView>);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

/// Loads an application and draws it in a window.
fn run(cx: &mut TestAppContext, source: &str) -> (gpui::Entity<ScriptView>, gpui::AnyWindowHandle) {
    let (_runtime, view, window) = run_with_runtime(cx, source);
    (view, window)
}

/// Also returns the runtime so tests can read its metrics.
fn run_with_runtime(
    cx: &mut TestAppContext,
    source: &str,
) -> (
    Rc<ShellRuntime>,
    gpui::Entity<ScriptView>,
    gpui::AnyWindowHandle,
) {
    cx.update(crate::init);
    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));
    let view_type = runtime.load_source("dock.js", source).expect("load");

    let builder = Rc::clone(&runtime);
    let window = cx.add_window(move |window, cx| {
        let view = builder
            .instantiate_view(&view_type, window, cx)
            .expect("instantiate");
        Host(view)
    });
    let view = cx.update(|cx| window.root(cx).expect("root").read(cx).0.clone());
    (runtime, view, window.into())
}

/// Returns the script's most recent render description.
fn described(context: &mut VisualTestContext, view: &gpui::Entity<ScriptView>) -> String {
    context.update(|_, cx| {
        view.read(cx)
            .snapshot()
            .map(RenderSnapshot::debug_tree)
            .unwrap_or_default()
    })
}

/// Two panels in one group. The tab bar reflects the group's state.
const WORKSPACE: &str = r#"
import { View, div } from "sitka-gpui";
import { v_flex, h_flex, DockArea, dock_area } from "gpui-base";

class Inbox extends View {
  init(props) { this.label = props?.label ?? "?"; }
  serialize() { return { label: this.label }; }
  deserialize(data) { this.label = data.label; }
  render() { return div().child("panel:" + this.label); }
}

export default class Workspace extends View {
  init(_props, cx) {
    DockArea.register_panel("inbox", Inbox);
    this.dock = DockArea.new("workspace");
    this.dock.add_panel(cx.new(Inbox, { label: "one" }), { name: "inbox" });
    this.dock.add_panel(cx.new(Inbox, { label: "two" }), { name: "inbox" });
    this.dock.on("layout_changed", (cx) => cx.notify());
  }

  report() {
    return this.dock
      .panels()
      .map((panel) => panel.name + "@" + panel.index + (panel.active ? "*" : ""))
      .join(",");
  }

  render() {
    return v_flex()
      .size_full()
      .child(div().h(10).child("panels: " + this.report()))
      .child(
        dock_area(this.dock)
          .flex_1()
          .tab_bar((group) =>
            h_flex()
              .h(30)
              .children(
                group.tabs.map((tab) =>
                  div()
                    .id("tab-" + tab.id)
                    .w(80)
                    .h(30)
                    .select_tab(group, tab.index)
                    .child(tab.active ? "*" : "-"),
                ),
              ),
          ),
      );
  }
}
"#;

/// Checks that the dock occupies one node with a chrome handler and that
/// `panels()` lists both panels.
#[gpui::test]
fn a_script_dock_holds_the_panels_it_was_given(cx: &mut TestAppContext) {
    let (view, window) = run(cx, WORKSPACE);
    let mut context = VisualTestContext::from_window(window, cx);
    context.simulate_resize(size(px(800.), px(600.)));
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.run_until_parked();

    let tree = described(&mut context, &view);
    assert!(
        tree.contains("dock_area"),
        "the area is one described node: {tree}"
    );
    assert!(
        tree.contains(":tab_bar(fn)"),
        "the chrome handler is recorded on it: {tree}"
    );
    assert!(
        tree.contains("panels: shell:app/inbox@0,shell:app/inbox@1*"),
        "two panels in one group, the last added displayed, both namespaced: {tree}"
    );
}

/// Checks that a tab click sends a command to Base. The chrome must be able to
/// select a tab without registering a script callback during layout.
#[gpui::test]
fn clicking_a_tab_the_chrome_drew_selects_it(cx: &mut TestAppContext) {
    let (runtime, view, window) = run_with_runtime(cx, WORKSPACE);
    let mut context = VisualTestContext::from_window(window, cx);
    context.simulate_resize(size(px(800.), px(600.)));
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));
    let before_change = runtime.read_metrics().frame_script_calls();

    // Adding a panel selects it, so the second tab starts active. The first
    // 80 px of the bar below the 10 px report line belong to the first tab.
    let before = described(&mut context, &view);
    assert!(
        before.contains("panels: shell:app/inbox@0,shell:app/inbox@1*"),
        "the second tab starts displayed: {before}"
    );

    context.simulate_click(point(px(40.), px(20.)), Modifiers::default());
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = described(&mut context, &view);
    assert!(
        runtime.read_metrics().frame_script_calls() > before_change,
        "changing the active tab invalidates the cached tab-bar payload"
    );
    assert!(
        tree.contains("panels: shell:app/inbox@0*,shell:app/inbox@1"),
        "the clicked tab became the displayed one: {tree}"
    );
}

#[gpui::test]
fn unchanged_dock_chrome_does_not_reenter_quickjs(cx: &mut TestAppContext) {
    let (runtime, _view, window) = run_with_runtime(cx, WORKSPACE);
    let mut context = VisualTestContext::from_window(window, cx);
    context.simulate_resize(size(px(800.), px(600.)));
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));
    let after_first = runtime.read_metrics().frame_script_calls();
    assert!(
        after_first > 0,
        "the first chrome description must run its handler"
    );

    for _ in 0..5 {
        context.update(|window, cx| window.draw(cx).clear(cx));
    }
    assert_eq!(
        runtime.read_metrics().frame_script_calls(),
        after_first,
        "unchanged dock chrome must replay its cached spec without entering QuickJS"
    );
}

/// Checks that the cache distinguishes an empty description from an error.
/// A chrome handler can return `null` to draw nothing. Only a handler that
/// throws needs another call on the next frame.
#[gpui::test]
fn a_null_chrome_description_is_cached_rather_than_retried(cx: &mut TestAppContext) {
    const SOURCE: &str = r#"
import { View, div } from "sitka-gpui";
import { DockArea, dock_area } from "gpui-base";

class Inbox extends View {
  render() { return div().child("panel"); }
}

export default class Workspace extends View {
  init(_props, cx) {
    this.dock = DockArea.new("workspace");
    this.dock.add_panel(cx.new(Inbox), { name: "inbox" });
  }

  render() { return dock_area(this.dock).size_full().tab_bar(() => null); }
}
"#;
    let (runtime, _view, window) = run_with_runtime(cx, SOURCE);
    let mut context = VisualTestContext::from_window(window, cx);
    context.simulate_resize(size(px(800.), px(600.)));
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));
    let after_first = runtime.read_metrics().frame_script_calls();
    assert!(
        after_first > 0,
        "the handler that answers null must be consulted once"
    );

    context.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(
        runtime.read_metrics().frame_script_calls(),
        after_first,
        "a successful null is an empty cached description, not an error to retry"
    );
}

/// Checks that constructors share the store's retained entity limit. Once
/// focus handles fill the store, every constructor that calls `push` must
/// raise the same `RangeError`, including `DockArea.new`.
#[gpui::test]
fn a_dock_area_obeys_the_retained_entity_limit(cx: &mut TestAppContext) {
    const SOURCE: &str = r#"
import { View, div } from "sitka-gpui";
import { DockArea } from "gpui-base";

export default class Probe extends View {
  init(_props, cx) {
    this.handles = [];
    this.thrown = "nothing";
    try {
      for (;;) this.handles.push(cx.focus_handle());
    } catch (error) {
      this.filled = error.constructor.name;
    }
    try {
      DockArea.new("overflow");
    } catch (error) {
      this.thrown = error.constructor.name + ":" + error.message;
    }
  }

  render() { return div().child("filled:" + this.filled + " thrown:" + this.thrown); }
}
"#;
    let (view, window) = run(cx, SOURCE);
    let mut context = VisualTestContext::from_window(window, cx);
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = described(&mut context, &view);
    assert!(
        tree.contains("filled:RangeError"),
        "filling the store has to refuse rather than grow: {tree}"
    );
    assert!(
        tree.contains("thrown:RangeError") && tree.contains("retained entity limit"),
        "a full store refuses DockArea.new with the same error: {tree}"
    );
}

/// Checks that the script can restore a panel from a saved layout. The layout
/// stores the panel's name, position, and `serialize()` result. On load, the
/// registry creates a new instance and passes that result to `deserialize(data)`.
#[gpui::test]
fn a_layout_round_trips_through_the_registry(cx: &mut TestAppContext) {
    const SOURCE: &str = r#"
import { View, div } from "sitka-gpui";
import { v_flex, DockArea, dock_area } from "gpui-base";

// What `deserialize` was handed, in the order it arrived. Module scope, because
// a rebuilt panel is not the instance that saved it and the two have nothing
// else in common.
const restored = [];

class Inbox extends View {
  init(props) { this.label = props?.label ?? "?"; }
  serialize() { return { label: this.label }; }
  deserialize(data) {
    this.label = data.label;
    restored.push(data.label);
  }
  render() { return div().child("panel:" + this.label); }
}

export default class Workspace extends View {
  init(_props, cx) {
    DockArea.register_panel("inbox", Inbox);
    this.dock = DockArea.new("workspace");
    this.dock.add_panel(cx.new(Inbox, { label: "saved" }), { name: "inbox" });
    this.saved = "";
    this.reloaded = false;
    // Every edit is applied once the call that made it has returned, so the
    // layout is read here rather than beside the `add_panel` above — and the
    // reload is guarded, because loading one is itself an edit.
    this.trouble = "";
    this.dock.on("layout_changed", (cx) => {
      try {
        if (!this.saved) this.saved = JSON.stringify(this.dock.dump());
        if (!this.reloaded) {
          this.reloaded = true;
          this.dock.load(JSON.parse(this.saved));
        }
      } catch (error) {
        this.trouble = String(error);
      }
      cx.notify();
    });
  }

  render() {
    return v_flex()
      .size_full()
      .child(div().h(10).child("saved: " + this.saved))
      .child(div().h(10).child("count: " + this.dock.panels().length))
      .child(div().h(10).child("restored: " + restored.join(",")))
      .child(div().h(10).child("trouble: " + this.trouble))
      .child(dock_area(this.dock).flex_1());
  }
}
"#;
    let (view, window) = run(cx, SOURCE);
    let mut context = VisualTestContext::from_window(window, cx);
    context.simulate_resize(size(px(800.), px(600.)));
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let tree = described(&mut context, &view);
    assert!(
        tree.contains("shell:app/inbox"),
        "the panel is filed under its namespaced name: {tree}"
    );
    assert!(
        tree.contains("label"),
        "the panel's own serialize() payload rode along: {tree}"
    );
    assert!(
        tree.contains("count: 1"),
        "the reload replaced the panel rather than adding a second: {tree}"
    );
    assert!(
        tree.contains("restored: saved"),
        "the rebuilt panel was handed exactly what serialize() wrote: {tree}"
    );
    // An empty `restored` alone wouldn't explain a load failure. Include the
    // exception in the report.
    assert!(
        tree.contains(r#"text "trouble: ""#),
        "the round trip raised nothing: {tree}"
    );
}

/// Checks that unregistered panels can dock. The registry can't restore them
/// after a restart.
#[gpui::test]
fn a_panel_with_no_registered_class_still_docks(cx: &mut TestAppContext) {
    const SOURCE: &str = r#"
import { View, div } from "sitka-gpui";
import { v_flex, DockArea, dock_area } from "gpui-base";

class Scratch extends View {
  render() { return div().child("scratch"); }
}

export default class Workspace extends View {
  init(_props, cx) {
    this.dock = DockArea.new("workspace");
    this.dock.add_panel(cx.new(Scratch), { name: "scratch", placement: "bottom", size: 120 });
  }

  render() {
    return v_flex()
      .size_full()
      .child(div().h(10).child("bottom: " + this.dock.has_dock("bottom") + " open: " + this.dock.is_dock_open("bottom")))
      .child(dock_area(this.dock).flex_1());
  }
}
"#;
    let (view, window) = run(cx, SOURCE);
    let mut context = VisualTestContext::from_window(window, cx);
    context.simulate_resize(size(px(800.), px(600.)));
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.run_until_parked();

    let tree = described(&mut context, &view);
    assert!(
        tree.contains("bottom: true open: true"),
        "a panel placed in a dock creates it, open: {tree}"
    );
}

/// Checks that the dock chrome can draw around the content it receives. Only
/// the dock hook receives an element, and `dock_content()` places it.
#[gpui::test]
fn a_dock_chrome_places_the_content_it_was_given(cx: &mut TestAppContext) {
    const SOURCE: &str = r#"
import { View, div } from "sitka-gpui";
import { v_flex, DockArea, dock_area, dock_content } from "gpui-base";

class Scratch extends View {
  render() { return div().child("scratch"); }
}

export default class Workspace extends View {
  init(_props, cx) {
    this.dock = DockArea.new("workspace");
    this.dock.add_panel(cx.new(Scratch), { name: "scratch", placement: "left", size: 200 });
    this.dock.on("layout_changed", (cx) => cx.notify());
  }

  render() {
    return v_flex()
      .size_full()
      .child(div().h(10).child("size: " + Math.round(this.dock.dock_size("left")) + " open: " + this.dock.is_dock_open("left")))
      .child(
        dock_area(this.dock)
          .flex_1()
          .dock((dock) =>
            v_flex()
              .size_full()
              .child(div().id("collapse").h(20).toggle_dock(dock).child("v"))
              .child(dock_content().flex_1()),
          ),
      );
  }
}
"#;
    let (view, window) = run(cx, SOURCE);
    let mut context = VisualTestContext::from_window(window, cx);
    context.simulate_resize(size(px(800.), px(600.)));
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.run_until_parked();

    let tree = described(&mut context, &view);
    assert!(
        tree.contains("size: 200 open: true"),
        "the dock kept the size it was given: {tree}"
    );
    assert!(
        tree.contains(":dock(fn)"),
        "the dock chrome handler is recorded: {tree}"
    );

    // This frame reuses the cached description. Resolve the command against
    // this frame's contexts even though an earlier frame recorded the element.
    context.update(|window, cx| window.draw(cx).clear(cx));

    // The collapse control is at the top of the left dock.
    context.simulate_click(point(px(60.), px(20.)), Modifiers::default());
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));

    let closed = described(&mut context, &view);
    assert!(
        closed.contains("open: false"),
        "a command replayed from the cached chrome has to reach base: {closed}"
    );
}

/// Checks that a script can't change the layout during render.
#[gpui::test]
fn changing_the_layout_from_render_is_refused(cx: &mut TestAppContext) {
    const SOURCE: &str = r#"
import { View, div } from "sitka-gpui";
import { DockArea, dock_area } from "gpui-base";

export default class Workspace extends View {
  init() { this.dock = DockArea.new("workspace"); }
  render() {
    this.dock.set_locked(true);
    return dock_area(this.dock).size_full();
  }
}
"#;
    let (view, window) = run(cx, SOURCE);
    let mut context = VisualTestContext::from_window(window, cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    context.run_until_parked();

    let failure = context.update(|_, cx| view.read(cx).build_error().map(str::to_owned));
    assert!(
        failure.is_some_and(|message| message.contains("cannot be called while one is being")),
        "a layout change from render is refused where it was written"
    );
    let _ = view.deref();
}

/// Checks that the host rejects invalid arguments before narrowing them to
/// values that could look like valid layout edits.
#[gpui::test]
fn dock_arguments_are_validated_before_narrowing(cx: &mut TestAppContext) {
    const SOURCE: &str = r#"
import { View, div } from "sitka-gpui";
import { DockArea } from "gpui-base";

class Panel extends View { render() { return div(); } }

export default class Probe extends View {
  init(_props, cx) {
    this.refused = [];
    const reject = (name, body) => {
      try { body(); } catch (error) { this.refused.push(name + ":" + error.name); }
    };

    reject("version", () => DockArea.new("bad", { version: 1.5 }));
    this.dock = DockArea.new("good", { version: 0 });
    reject("panel-id", () => this.dock.remove_panel(1.5));
    reject("size", () => this.dock.set_dock_size("left", Number.NaN));
    reject("panel-size", () => this.dock.add_panel(cx.new(Panel), { name: "bad-size", size: -1 }));
    reject("bounds-x", () => this.dock.add_panel(cx.new(Panel), {
      name: "bad-x", bounds: { x: Number.POSITIVE_INFINITY, y: 0, width: 10, height: 10 },
    }));
    reject("bounds-width", () => this.dock.add_panel(cx.new(Panel), {
      name: "bad-width", bounds: { x: 0, y: 0, width: -1, height: 10 },
    }));
    reject("name", () => this.dock.add_panel(cx.new(Panel), { name: "" }));
    reject("class", () => DockArea.register_panel("bad-class", function NotAView() {}));
  }

  render() { return div().child("refused:" + this.refused.join(",")); }
}
"#;

    let (view, window) = run(cx, SOURCE);
    let mut context = VisualTestContext::from_window(window, cx);
    context.update(|window, cx| window.draw(cx).clear(cx));
    let tree = described(&mut context, &view);
    for expected in [
        "version:TypeError",
        "panel-id:TypeError",
        "size:TypeError",
        "panel-size:RangeError",
        "bounds-x:TypeError",
        "bounds-width:RangeError",
        "name:TypeError",
        "class:TypeError",
    ] {
        assert!(
            tree.contains(expected),
            "{expected} was not refused: {tree}"
        );
    }
}

#[gpui::test]
fn programmatic_dock_size_change_reaches_persistence_subscriber(cx: &mut TestAppContext) {
    const SOURCE: &str = r#"
import { View, div } from "sitka-gpui";
import { DockArea } from "gpui-base";

class Panel extends View { render() { return div(); } }

export default class Probe extends View {
  init(_props, cx) {
    this.events = 0;
    this.changed = false;
    this.dock = DockArea.new("events");
    this.dock.on("layout_changed", (cx) => {
      this.events += 1;
      if (!this.changed) {
        this.changed = true;
        this.dock.set_dock_size("left", 333);
      }
      cx.notify();
    });
    this.dock.add_panel(cx.new(Panel), { name: "panel", placement: "left", size: 200 });
  }

  render() {
    return div().child("events:" + this.events + " size:" + this.dock.dock_size("left"));
  }
}
"#;

    let (view, window) = run(cx, SOURCE);
    let mut context = VisualTestContext::from_window(window, cx);
    context.run_until_parked();
    context.update(|window, cx| window.draw(cx).clear(cx));
    let tree = described(&mut context, &view);
    assert!(
        tree.contains("events:2 size:333"),
        "the size edit must emit the event persistence listens to: {tree}"
    );
}
