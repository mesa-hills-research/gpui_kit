//! Tests for how much of a view stays the same between renders.
//!
//! The template cache proposed in §20.7 of `docs/gpui-shell.md` reuses a view's
//! structure. If only values change, the runtime can fill slots instead of
//! running the builder again. These tests measure how often the structure
//! repeats and how much work remains when it does:
//!
//! ```text
//! does the shape repeat?   ── StructureFingerprint, counted by RuntimeMetrics
//! how much would it save?  ── the slot census below
//! ```
//!
//! The census prints the counts instead of asserting them. They depend on the
//! synthetic panel and can change without a regression in the runtime.

use std::ops::Deref;

use crate::{
    ScriptView, ShellRuntime,
    spec::{Component, SpecOp},
};
use gpui::{AppContext as _, Entity, IntoElement as _, TestAppContext, VisualTestContext};

const ENTRY: &str = "structure.js";

/// A view that changes only a value on each render.
const VALUES_ONLY: &str = r#"
import { View } from "sitka-gpui";
import { v_flex, h_flex } from "gpui-base";

export default class Quote extends View {
  init() {
    this.tick = 0;
  }

  render() {
    this.tick += 1;
    return v_flex()
      .gap(4)
      .child(h_flex().gap(6).child("AAPL").child(`${230 + this.tick}.42`))
      .child(h_flex().gap(6).child("MSFT").child(`${410 + this.tick}.08`));
  }
}
"#;

/// The same view with a handler per row. Each render assigns a new `CallbackId`
/// to each handler. The IDs expire with the snapshot generation. Including them
/// in the fingerprint would make the structure look different on every render.
const VALUES_ONLY_WITH_HANDLERS: &str = r#"
import { View } from "sitka-gpui";
import { v_flex, h_flex, Button } from "gpui-base";

export default class Quote extends View {
  init() {
    this.tick = 0;
  }

  render() {
    this.tick += 1;
    return v_flex()
      .gap(4)
      .child(Button.new("aapl").on_click(() => this.tick).child(`${230 + this.tick}.42`))
      .child(Button.new("msft").on_click(() => this.tick).child(`${410 + this.tick}.08`));
  }
}
"#;

/// A view that alternates between two shapes.
const ALTERNATING_BRANCH: &str = r#"
import { View } from "sitka-gpui";
import { v_flex, h_flex } from "gpui-base";

export default class Branch extends View {
  init() {
    this.tick = 0;
  }

  render() {
    this.tick += 1;
    if (this.tick % 2 === 0) {
      return v_flex().gap(4).child("loading");
    }
    return v_flex().gap(4).child(h_flex().child("content"));
  }
}
"#;

/// A view that grows by one row per render.
const GROWING_LIST: &str = r#"
import { View } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Growing extends View {
  init() {
    this.rows = 0;
  }

  render() {
    this.rows += 1;
    const children = [];
    for (let row = 0; row < this.rows; row += 1) {
      children.push(`row ${row}`);
    }
    return v_flex().gap(4).children(children);
  }
}
"#;

/// A watchlist for the slot census in §20.7. Each row has one handler, and
/// only prices change.
const WATCHLIST: &str = r#"
import { View, div } from "sitka-gpui";
import { v_flex, h_flex, Button } from "gpui-base";

export default class Watchlist extends View {
  init() {
    this.tick = 0;
    this.rows = 40;
  }

  row(index) {
    const price = (100 + index + this.tick / 100).toFixed(2);
    return h_flex()
      .gap(6)
      .py(2)
      .px(6)
      .rounded(4)
      .bg(`#f8f8f8`)
      .child(div().w(80).text_sm().text_color(`#111111`).child(`SYM${index}`))
      .child(div().w(80).text_sm().text_color(`#111111`).child(price))
      .child(div().w(60).text_sm().text_color(`#6b7280`).child("+1.42%"))
      .child(Button.new(`trade-${index}`).px(8).py(2).on_click(() => index).child("Trade"));
  }

  render() {
    this.tick += 1;
    const rows = [];
    for (let index = 0; index < this.rows; index += 1) {
      rows.push(this.row(index));
    }
    return v_flex().size_full().p(12).gap(4).bg(`#ffffff`).children(rows);
  }
}
"#;

/// The same panel as [`WATCHLIST`] without the click handlers. Comparing rebuild
/// times estimates the cost of creating 40 closures and registering 40 callbacks.
const WATCHLIST_WITHOUT_HANDLERS: &str = r#"
import { View, div } from "sitka-gpui";
import { v_flex, h_flex, Button } from "gpui-base";

export default class Watchlist extends View {
  init() {
    this.tick = 0;
    this.rows = 40;
  }

  row(index) {
    const price = (100 + index + this.tick / 100).toFixed(2);
    return h_flex()
      .gap(6)
      .py(2)
      .px(6)
      .rounded(4)
      .bg(`#f8f8f8`)
      .child(div().w(80).text_sm().text_color(`#111111`).child(`SYM${index}`))
      .child(div().w(80).text_sm().text_color(`#111111`).child(price))
      .child(div().w(60).text_sm().text_color(`#6b7280`).child("+1.42%"))
      .child(Button.new(`trade-${index}`).px(8).py(2).child("Trade"));
  }

  render() {
    this.tick += 1;
    const rows = [];
    for (let index = 0; index < this.rows; index += 1) {
      rows.push(this.row(index));
    }
    return v_flex().size_full().p(12).gap(4).bg(`#ffffff`).children(rows);
  }
}
"#;

#[gpui::test]
fn a_value_only_change_repeats_the_structure(cx: &mut TestAppContext) {
    let (runtime, mut context, view) = script_view(cx, VALUES_ONLY);

    render_once(&mut context, &view);
    let first = runtime.metrics().read();
    assert_eq!(
        (first.structure_repeats(), first.structure_changes()),
        (0, 0),
        "a first build has no predecessor and is not a data point either way"
    );
    assert_eq!(
        first.structure_repeat_rate(),
        None,
        "and a rate over no comparisons is absent rather than zero"
    );

    invalidate(&mut context, &view);
    invalidate(&mut context, &view);

    let reading = runtime.metrics().read();
    assert_eq!(
        (reading.structure_repeats(), reading.structure_changes()),
        (2, 0),
        "only the numbers moved, so both rebuilds described the shape they replaced"
    );
    assert_eq!(reading.structure_repeat_rate(), Some(1.0));
}

#[gpui::test]
fn a_fresh_handler_is_not_a_change_of_structure(cx: &mut TestAppContext) {
    let (runtime, mut context, view) = script_view(cx, VALUES_ONLY_WITH_HANDLERS);

    render_once(&mut context, &view);
    invalidate(&mut context, &view);

    let reading = runtime.metrics().read();
    assert_eq!(
        (reading.structure_repeats(), reading.structure_changes()),
        (1, 0),
        "every render mints new CallbackIds; counting them as shape would make \
         every description containing a handler look new"
    );
}

#[gpui::test]
fn taking_the_other_branch_changes_the_structure(cx: &mut TestAppContext) {
    let (runtime, mut context, view) = script_view(cx, ALTERNATING_BRANCH);

    render_once(&mut context, &view);
    invalidate(&mut context, &view);
    invalidate(&mut context, &view);

    let reading = runtime.metrics().read();
    assert_eq!(
        (reading.structure_repeats(), reading.structure_changes()),
        (0, 2),
        "the two branches describe different trees"
    );
    assert_eq!(reading.structure_repeat_rate(), Some(0.0));
}

#[gpui::test]
fn a_row_appearing_changes_the_structure(cx: &mut TestAppContext) {
    let (runtime, mut context, view) = script_view(cx, GROWING_LIST);

    render_once(&mut context, &view);
    invalidate(&mut context, &view);

    let reading = runtime.metrics().read();
    assert_eq!(
        (reading.structure_repeats(), reading.structure_changes()),
        (0, 1),
        "one more child is one more node and one more attachment"
    );
}

/// Counts changes between two renders of the 40-row watchlist (§20.7, step 2).
/// Compare the changed positions with the total number of nodes and operations.
/// The handler count shows how many of those positions need fresh callbacks.
#[gpui::test]
fn the_slot_census_of_a_repeating_panel(cx: &mut TestAppContext) {
    let (runtime, mut context, object) = script_object(cx, WATCHLIST);

    let (before, after) = context.update(|window, cx| {
        let mut build = || {
            runtime
                .build_snapshot(&object, None, crate::policy::default(), window, cx)
                .expect("render")
        };
        // The first build initializes module state. Compare the next two.
        build();
        let before = census(&build());
        let after = census(&build());
        (before, after)
    });

    assert_eq!(
        before.structure, after.structure,
        "the watchlist's shape must repeat, or the census below is measuring \
         something other than the case a template serves"
    );

    let diff = before.diff(&after);
    let total_ops: usize = after.nodes.iter().map(|node| node.1.len()).sum();

    println!(
        "\n[E] slot census — 40-row watchlist, prices moving, shape repeating\
         \n    nodes                    {}\
         \n    recorded ops             {total_ops}\
         \n    components that differ   {} ({:.1}% of nodes)\
         \n    value ops that differ    {} ({:.1}% of ops)\
         \n    handler ops              {} ({:.1}% of ops) — always differ, never fillable\
         \n    slot ceiling             {} of {} positions ({:.1}%)",
        after.nodes.len(),
        diff.components,
        percent(diff.components, after.nodes.len()),
        diff.value_ops,
        percent(diff.value_ops, total_ops),
        diff.handler_ops,
        percent(diff.handler_ops, total_ops),
        diff.components + diff.value_ops + diff.handler_ops,
        after.nodes.len() + total_ops,
        percent(
            diff.components + diff.value_ops + diff.handler_ops,
            after.nodes.len() + total_ops
        ),
    );
}

fn percent(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        return 0.0;
    }
    part as f64 * 100.0 / whole as f64
}

/// An owned copy of a description. Two copies can be compared after the
/// snapshot borrows end.
struct Census {
    structure: crate::spec::StructureFingerprint,
    root: crate::spec::SpecId,
    nodes: Vec<(Option<Component>, Vec<SpecOp>)>,
    children: Vec<Vec<crate::spec::SpecId>>,
}

/// Counts of differing positions in two descriptions with the same structure.
struct Diff {
    components: usize,
    value_ops: usize,
    handler_ops: usize,
}

impl Census {
    fn diff(&self, other: &Self) -> Diff {
        let mut diff = Diff {
            components: 0,
            value_ops: 0,
            handler_ops: 0,
        };

        for (mine, theirs) in self.nodes.iter().zip(&other.nodes) {
            if mine.0 != theirs.0 {
                diff.components += 1;
            }
            for (left, right) in mine.1.iter().zip(&theirs.1) {
                // Each render assigns new callback IDs. Count them separately so
                // they don't inflate the number of changed values.
                if matches!(right, SpecOp::Callback(..) | SpecOp::ActionCallback(..)) {
                    diff.handler_ops += 1;
                } else if left != right {
                    diff.value_ops += 1;
                }
            }
        }

        diff
    }
}

fn census(snapshot: &crate::RenderSnapshot) -> Census {
    let arena = snapshot.arena();
    Census {
        structure: snapshot.structure(),
        root: snapshot.root(),
        nodes: (0..arena.len() as u32)
            .map(|id| {
                let node = arena.node(id).expect("node");
                (node.component().cloned(), node.ops().to_vec())
            })
            .collect(),
        children: (0..arena.len() as u32)
            .map(|id| arena.node(id).expect("node").children().to_vec())
            .collect(),
    }
}

struct Empty;

impl gpui::Render for Empty {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div()
    }
}

pub(super) fn script_view(
    cx: &mut TestAppContext,
    source: &str,
) -> (
    std::rc::Rc<ShellRuntime>,
    VisualTestContext,
    Entity<ScriptView>,
) {
    let (runtime, mut context, object) = script_object(cx, source);
    let view = context.update(|_, cx| cx.new(|_| ScriptView::new(runtime.clone(), object)));
    (runtime, context, view)
}

pub(super) fn script_object(
    cx: &mut TestAppContext,
    source: &str,
) -> (
    std::rc::Rc<ShellRuntime>,
    VisualTestContext,
    crate::engine::ViewObject,
) {
    cx.update(|cx| crate::init(cx));

    let runtime = ShellRuntime::new_isolated().expect("runtime");
    cx.update(|cx| runtime.set_global(cx));

    let view_type = runtime.load_source(ENTRY, source).expect("load");

    let window = cx.add_window(|_, _| Empty);
    let mut context = VisualTestContext::from_window(*window.deref(), cx);
    let object = context.update(|window, cx| {
        runtime
            .instantiate(&view_type, window, cx)
            .expect("instantiate")
    });

    (runtime, context, object)
}

pub(super) fn render_once(context: &mut VisualTestContext, view: &Entity<ScriptView>) {
    let view = view.clone();
    context.draw(
        gpui::Point::default(),
        gpui::size(gpui::px(400.), gpui::px(300.)),
        move |_, _| view.into_any_element(),
    );
}

/// Marks the view dirty as a script's `cx.notify()` would. Drawing the next
/// frame runs the script again.
pub(super) fn invalidate(context: &mut VisualTestContext, view: &Entity<ScriptView>) {
    context.update(|_, cx| view.update(cx, |view, _| view.invalidate()));
    render_once(context, view);
}

/// Compares the cost of rebuilding the 40-row watchlist with the cost of
/// rebuilding a single row (§20.4). If each row has its own retained view,
/// a price change need only invalidate that row.
#[gpui::test]
fn one_row_against_the_panel_that_holds_it(cx: &mut TestAppContext) {
    const ITERATIONS: usize = 50;
    const ROUNDS: usize = 7;

    let panel = time_source(cx, WATCHLIST, ITERATIONS, ROUNDS);
    let row = time_source(cx, ONE_ROW, ITERATIONS, ROUNDS);

    println!(
        "\n[J] the invalidation boundary — 40-row watchlist\
         \n    the whole panel (361 nodes)   {:.3} ms\
         \n    one row (9 nodes)             {:.3} ms\
         \n    ratio                         {:.0}x",
        panel.as_secs_f64() * 1000.0,
        row.as_secs_f64() * 1000.0,
        panel.as_secs_f64() / row.as_secs_f64().max(f64::MIN_POSITIVE),
    );

    assert!(
        row < panel,
        "describing one row must cost less than describing forty: {row:?} against {panel:?}"
    );
}

/// One row of [`WATCHLIST`] in its own view.
const ONE_ROW: &str = r#"
import { View, div } from "sitka-gpui";
import { h_flex, Button } from "gpui-base";

export default class Row extends View {
  init() { this.tick = 0; }

  render() {
    this.tick += 1;
    const price = (100 + this.tick / 100).toFixed(2);
    return h_flex()
      .gap(6)
      .py(2)
      .px(6)
      .rounded(4)
      .bg(`#f8f8f8`)
      .child(div().w(80).text_sm().text_color(`#111111`).child("SYM0"))
      .child(div().w(80).text_sm().text_color(`#111111`).child(price))
      .child(div().w(60).text_sm().text_color(`#6b7280`).child("+1.42%"))
      .child(Button.new("trade-0").px(8).py(2).on_click(() => 0).child("Trade"));
  }
}
"#;

fn time_source(
    cx: &mut TestAppContext,
    source: &str,
    iterations: usize,
    rounds: usize,
) -> std::time::Duration {
    let (runtime, mut context, object) = script_object(cx, source);
    context.update(|window, cx| {
        let mut build = || {
            runtime
                .build_snapshot(&object, None, crate::policy::default(), window, cx)
                .expect("render")
        };
        build();

        let mut best = std::time::Duration::MAX;
        for _ in 0..rounds {
            let started = std::time::Instant::now();
            for _ in 0..iterations {
                build();
            }
            best = best.min(started.elapsed() / iterations as u32);
        }
        best
    })
}

/// Estimates the minimum cost of filling a template (§20.7, level 2). Reusing
/// an arena alone would still leave the JavaScript interpreter running builder
/// calls like `div().flex().gap(4)`.
///
/// Replay a recorded description in a fresh arena with `push`, `push_op`, and
/// `attach`. This copies the recorded values without running JavaScript,
/// crossing the bridge, or converting `Bridged` values.
///
/// The timing excludes template and variant selection. It also omits the cost
/// of creating fresh handlers. They account for half the positions that change
/// in this watchlist, so we estimate their cost separately.
#[gpui::test]
fn the_fill_path_against_the_rebuild_it_would_replace(cx: &mut TestAppContext) {
    const ITERATIONS: usize = 50;
    const ROUNDS: usize = 7;

    let (runtime, mut context, object) = script_object(cx, WATCHLIST);

    let (rebuild, fill, nodes, ops) = context.update(|window, cx| {
        let mut build = || {
            runtime
                .build_snapshot(&object, None, crate::policy::default(), window, cx)
                .expect("render")
        };

        build();
        let template = census(&build());
        let ops: usize = template.nodes.iter().map(|node| node.1.len()).sum();

        // Use the fastest batch to reduce the effect of other work on the machine.
        let mut rebuild = std::time::Duration::MAX;
        for _ in 0..ROUNDS {
            let started = std::time::Instant::now();
            for _ in 0..ITERATIONS {
                build();
            }
            rebuild = rebuild.min(started.elapsed() / ITERATIONS as u32);
        }

        let mut fill = std::time::Duration::MAX;
        for _ in 0..ROUNDS {
            let started = std::time::Instant::now();
            for _ in 0..ITERATIONS {
                std::hint::black_box(replay(&template));
            }
            fill = fill.min(started.elapsed() / ITERATIONS as u32);
        }

        (rebuild, fill, template.nodes.len(), ops)
    });

    // Removing `.on_click(...)` isolates the cost of creating and registering
    // handlers. A template still needs fresh ones on every render.
    let (bare_runtime, mut bare_context, bare) = script_object(cx, WATCHLIST_WITHOUT_HANDLERS);
    let handlerless = bare_context.update(|window, cx| {
        let runtime = &bare_runtime;
        let mut build = || {
            runtime
                .build_snapshot(&bare, None, crate::policy::default(), window, cx)
                .expect("render")
        };
        build();
        let mut best = std::time::Duration::MAX;
        for _ in 0..ROUNDS {
            let started = std::time::Instant::now();
            for _ in 0..ITERATIONS {
                build();
            }
            best = best.min(started.elapsed() / ITERATIONS as u32);
        }
        best
    });

    let handlers = rebuild.saturating_sub(handlerless);
    let realistic = fill + handlers;

    println!(
        "\n[G] fill against rebuild — 40-row watchlist, {nodes} nodes, {ops} recorded ops\
         \n    rebuild (script → snapshot)        {:.3} ms\
         \n    fill    (replay + slots)           {:.3} ms   {:.1}x\
         \n    rebuild without the 40 handlers    {:.3} ms\
         \n    ...so handlers cost               {:.3} ms, and a template still pays them\
         \n    fill + handlers                    {:.3} ms   {:.1}x",
        rebuild.as_secs_f64() * 1000.0,
        fill.as_secs_f64() * 1000.0,
        rebuild.as_secs_f64() / fill.as_secs_f64().max(f64::MIN_POSITIVE),
        handlerless.as_secs_f64() * 1000.0,
        handlers.as_secs_f64() * 1000.0,
        realistic.as_secs_f64() * 1000.0,
        rebuild.as_secs_f64() / realistic.as_secs_f64().max(f64::MIN_POSITIVE),
    );

    // Debug builds slow the two paths by different amounts. Compare only their
    // order here and use the printed release timings for the size of the gap.
    assert!(
        fill < rebuild,
        "replaying a description in Rust should not cost more than describing it \
         through the bridge: fill {fill:?} against rebuild {rebuild:?}"
    );
}

/// Replays a description in a fresh arena. Create all nodes and record their
/// operations before attaching them. The arena rejects new operations on an
/// attached node to prevent scripts from reusing elements.
fn replay(template: &Census) -> crate::spec::SpecArena {
    let mut arena = crate::spec::SpecArena::new();

    for (component, _) in &template.nodes {
        let component = component.clone().expect("a described node");
        arena.push(component);
    }

    for (id, (_, ops)) in template.nodes.iter().enumerate() {
        for op in ops {
            arena.push_op(id as u32, op.clone()).expect("op");
        }
    }

    // An attached node can't accept more children either. Use a postorder
    // traversal to finish each parent before attaching it to its own parent,
    // just as the builder does.
    attach_below(&mut arena, template, template.root);

    arena
}

fn attach_below(arena: &mut crate::spec::SpecArena, template: &Census, parent: u32) {
    for child in &template.children[parent as usize] {
        attach_below(arena, template, *child);
    }
    for child in &template.children[parent as usize] {
        arena.attach(parent, *child).expect("attach");
    }
}
