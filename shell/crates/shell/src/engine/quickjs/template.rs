//! A snapshot avoids rebuilding an unchanged view (§8.4). Even a small change
//! like a price update can otherwise repeat every builder call in the view. A
//! template records the structure once and fills the variable parts on each
//! call (`docs/gpui-shell.md` §20.7):
//!
//! ```text
//! first call   body(sentinel, sentinel, …)  ──▶  structure  +  slot list
//! every call   graft the structure, write the slots          (no script runs)
//! ```
//!
//! # Finding slots
//!
//! Run the body once with a sentinel object for each parameter. Its position
//! in the recorded description becomes a slot. This requires neither a
//! compiler (§5.3) nor an engine-specific call site key (§6.5).
//! [`SlotSite`](crate::spec::SlotSite) allows three kinds of slots:
//!
//! ```text
//! .child(price)        ──▶  the string a Text node carries
//! .bg(color)           ──▶  one argument of a recorded style
//! .on_click(select)    ──▶  the CallbackId of a recorded handler
//! ```
//!
//! # Template restrictions
//!
//! * Pass arguments through unchanged. An expression like `` `${price}` ``
//!   would turn a sentinel into a constant during discovery. The prelude
//!   rejects conversion to a primitive on first use.
//! * Pass handlers as arguments. A closure defined inside the body would
//!   capture values from the first call. The runtime rejects inline handlers
//!   at definition.
//! * Use separate templates for branches like loading and content. The body
//!   runs only once, so a conditional would keep its first result.
//! * Do not mount retained entities. A template can appear multiple times in
//!   the tree, but GPUI cannot mount one entity in multiple positions.
//!
//! Each handler slot still needs a new closure and callback registration per
//! call. On a panel with a button in every row, handlers account for about a
//! third of the cost of filling the template (§20.7).

use rquickjs::{Coerced, Ctx, Exception, Function, Persistent, Result as JsResult, Value};
use smallvec::SmallVec;

use super::{CallbackEntry, ShellRuntime};
use crate::{
    runtime::ApplicationGeneration,
    scope,
    spec::{CallbackId, Component, Slot, SlotSite, SlotValue, SpecArena, SpecId, SpecOp, Template},
    style,
    value::Bridged,
};

/// The property that identifies a template sentinel.
pub(super) const SENTINEL: &str = "__slot";

/// The placeholder for an unfilled handler slot. The callback arena never
/// issues this id. [`ShellRuntime::end_template`] can therefore find inline
/// handlers in one pass even if the first real callback id is zero.
const UNFILLED: CallbackId = CallbackId::MAX;

/// The template under construction and the description it interrupted.
pub(super) struct Discovery {
    arity: usize,
    slots: Vec<Slot>,
    /// The interrupted render's arena. A fresh arena gives the template
    /// consecutive ids starting at zero, so copying it into a description
    /// takes one addition per id.
    saved: SpecArena,
}

impl ShellRuntime {
    /// Starts recording a template body. Reject nested definitions and calls
    /// because the inner slots cannot carry the outer sentinels.
    pub(super) fn begin_template(&self, ctx: &Ctx<'_>, arity: usize) -> JsResult<()> {
        if self.discovery.borrow().is_some() {
            return Err(Exception::throw_type(
                ctx,
                "a template body cannot define or call another template. Build the \
                 inner structure inline, or call the inner template where the outer \
                 one is called",
            ));
        }

        let saved = std::mem::take(&mut *self.arena.borrow_mut());
        *self.discovery.borrow_mut() = Some(Discovery {
            arity,
            slots: Vec::new(),
            saved,
        });
        Ok(())
    }

    /// Restores the interrupted description after the body throws.
    pub(super) fn abort_template(&self) {
        if let Some(discovery) = self.discovery.borrow_mut().take() {
            *self.arena.borrow_mut() = discovery.saved;
        }
    }

    /// Finishes the template body and returns the ID stored by its closure.
    pub(super) fn end_template(&self, ctx: &Ctx<'_>, root: Option<SpecId>) -> JsResult<u32> {
        let Some(discovery) = self.discovery.borrow_mut().take() else {
            return Err(Exception::throw_type(ctx, "no template is being defined"));
        };

        // Restore the interrupted render before validating the template so the
        // render can continue if validation fails.
        let recorded = std::mem::replace(&mut *self.arena.borrow_mut(), discovery.saved);

        let root = root
            .filter(|root| (*root as usize) < recorded.len())
            .ok_or_else(|| {
                Exception::throw_type(
                    ctx,
                    "a template body must return one element built inside it",
                )
            })?;

        if recorded.mounts_an_entity() {
            return Err(Exception::throw_type(
                ctx,
                "a template cannot mount a nested view or a dock area: it is grafted \
                 once per call, and GPUI mounts one entity at one place. Put the entity \
                 where the template is called",
            ));
        }

        if let Some(method) = inline_handler(&recorded, &discovery.slots) {
            return Err(Exception::throw_type(
                ctx,
                &format!(
                    "`{method}` inside a template body registers one handler for the life \
                     of the template, which would capture this first call's values forever. \
                     Take the handler as a parameter and pass it in"
                ),
            ));
        }

        if let Some(argument) = unused_argument(discovery.arity, &discovery.slots) {
            return Err(Exception::throw_type(
                ctx,
                &format!(
                    "template argument {argument} is never used in the body. A parameter \
                     that reaches no builder call fills nothing, which is usually a value \
                     that was formatted or compared instead of passed through"
                ),
            ));
        }

        let mut templates = self.templates.borrow_mut();
        templates.push(Some(std::rc::Rc::new(Template::new(
            recorded,
            root,
            discovery.slots,
            discovery.arity,
            scope::current_application_generation(),
        ))));
        Ok((templates.len() - 1) as u32)
    }

    /// Copies the template into the current description and fills its slots.
    /// Only arguments cross from JavaScript. The builder methods do not run
    /// again.
    pub(super) fn instantiate_template<'js>(
        &self,
        ctx: &Ctx<'js>,
        id: u32,
        arguments: Vec<Value<'js>>,
    ) -> JsResult<SpecId> {
        if self.discovery.borrow().is_some() {
            return Err(Exception::throw_type(
                ctx,
                "a template body cannot call another template. Call it where the outer \
                 template is called",
            ));
        }

        let template = self
            .templates
            .borrow()
            .get(id as usize)
            .cloned()
            .flatten()
            .ok_or_else(|| {
                Exception::throw_type(
                    ctx,
                    "this template belongs to an application that has been unloaded",
                )
            })?;

        if arguments.len() != template.arity() {
            return Err(Exception::throw_type(
                ctx,
                &format!(
                    "this template takes {} argument(s) and was given {}",
                    template.arity(),
                    arguments.len()
                ),
            ));
        }

        // Every value is converted and checked before the graft, so a bad
        // argument leaves the description it was being added to untouched
        // rather than half-grown.
        let mut values = Vec::with_capacity(template.slots().len());
        for slot in template.slots() {
            let argument = &arguments[slot.argument() as usize];
            values.push(self.slot_value(ctx, &template, slot, argument)?);
        }

        let root = self.arena.borrow_mut().graft(&template);
        let base = root - template.root();

        let mut arena = self.arena.borrow_mut();
        for (slot, value) in template.slots().iter().zip(values) {
            arena
                .write_slot(base, slot, value)
                .map_err(|error| Exception::throw_type(ctx, &error.to_string()))?;
        }

        Ok(root)
    }

    /// Validates and converts an argument for its slot.
    fn slot_value<'js>(
        &self,
        ctx: &Ctx<'js>,
        template: &Template,
        slot: &Slot,
        argument: &Value<'js>,
    ) -> JsResult<SlotValue> {
        match slot.site() {
            SlotSite::Text => Ok(SlotValue::Text(text_of(ctx, argument)?)),
            SlotSite::Argument {
                op,
                argument: index,
            } => {
                let value = super::bridge(ctx, argument)?;
                // Run the ordinary style check now that the argument has a
                // value. Report any error at the call site rather than on the
                // next frame.
                if let Some(SpecOp::ParamStyle(name, existing)) = template
                    .arena()
                    .node(slot.node())
                    .map(crate::spec::SpecNode::ops)
                    .and_then(|ops| ops.get(op as usize))
                {
                    let mut checked: SmallVec<[Bridged; 2]> = existing.clone();
                    if let Some(place) = checked.get_mut(index as usize) {
                        *place = value.clone();
                    }
                    style::apply_param(name, &checked, Default::default())
                        .map_err(|error| Exception::throw_type(ctx, error.message()))?;
                }
                Ok(SlotValue::Value(value))
            }
            SlotSite::Handler { .. } => {
                let handler = argument.as_function().ok_or_else(|| {
                    Exception::throw_type(
                        ctx,
                        "this template argument fills a handler and must be a function",
                    )
                })?;
                Ok(SlotValue::Handler(
                    self.register_handler(Persistent::save(ctx, handler.clone())),
                ))
            }
        }
    }

    /// Records the text node a `.child(argument)` inside a body describes.
    pub(super) fn text_slot(&self, ctx: &Ctx<'_>, argument: u16) -> JsResult<SpecId> {
        self.require_discovery(ctx)?;
        let node = self.arena.borrow_mut().push(Component::Text(String::new()));
        self.note_slot(ctx, Slot::new(node, SlotSite::Text, argument))?;
        Ok(node)
    }

    /// Records a sentinel passed to a behavior method. Only handlers can fill
    /// these slots. Reject other uses at the call site rather than freezing
    /// the first value into the template.
    pub(super) fn apply_slot(
        &self,
        ctx: &Ctx<'_>,
        id: SpecId,
        method: &str,
        position: usize,
        argument: u16,
    ) -> JsResult<()> {
        self.require_discovery(ctx)?;

        let Some(name) = super::callback_op_name(method).filter(|_| position == 0) else {
            return Err(Exception::throw_type(
                ctx,
                &format!(
                    "`{method}` cannot take a template argument: a template fills text \
                     children, style arguments and handlers. Compute the value where the \
                     template is called and pass the result"
                ),
            ));
        };

        self.push_op_checked(ctx, self.push_op(id, SpecOp::Callback(name, UNFILLED)))?;
        let op = self.last_op_index(ctx, id)?;
        self.note_slot(ctx, Slot::new(id, SlotSite::Handler { op }, argument))
    }

    /// Notes that the operation just pushed onto `id` carries a slot.
    pub(super) fn record_slot_at_last_op(
        &self,
        ctx: &Ctx<'_>,
        id: SpecId,
        argument_in_op: u8,
        argument: u16,
    ) -> JsResult<()> {
        self.require_discovery(ctx)?;
        let op = self.last_op_index(ctx, id)?;
        self.note_slot(
            ctx,
            Slot::new(
                id,
                SlotSite::Argument {
                    op,
                    argument: argument_in_op,
                },
                argument,
            ),
        )
    }

    /// Registers a script function and returns its callback id. The current
    /// view and snapshot generation own the callback, so it retires with the
    /// description.
    fn register_handler(&self, handler: Persistent<Function<'static>>) -> CallbackId {
        self.callbacks.borrow_mut().push(CallbackEntry {
            value: handler,
            view: scope::current_view().map(|view| view.downgrade()),
            application: scope::current_application_generation(),
            registered_in: scope::current_generation(),
        })
    }

    /// Releases the application's template arenas. Leave a `None` entry for
    /// each retired id because a closure in another loaded module may still
    /// hold the index. Using it must report an error rather than return
    /// another template.
    pub(super) fn retire_templates(&self, application: &std::rc::Rc<ApplicationGeneration>) {
        let mut templates = self.templates.borrow_mut();
        for slot in templates.iter_mut() {
            if slot
                .as_ref()
                .is_some_and(|template| template.belongs_to(application))
            {
                *slot = None;
            }
        }
    }

    /// How many templates are holding memory. Read by this module's tests.
    #[cfg(test)]
    fn live_template_count(&self) -> usize {
        self.templates.borrow().iter().flatten().count()
    }

    fn require_discovery(&self, ctx: &Ctx<'_>) -> JsResult<()> {
        if self.discovery.borrow().is_some() {
            return Ok(());
        }
        Err(Exception::throw_type(
            ctx,
            "a template argument escaped the body that declared it. It can be passed to a \
             builder call inside the template, and nowhere else",
        ))
    }

    fn last_op_index(&self, ctx: &Ctx<'_>, id: SpecId) -> JsResult<u16> {
        let count = self
            .arena
            .borrow()
            .node(id)
            .map(|node| node.ops().len())
            .filter(|count| *count > 0)
            .ok_or_else(|| Exception::throw_type(ctx, "no operation to attach a slot to"))?;
        u16::try_from(count - 1).map_err(|_| {
            Exception::throw_type(
                ctx,
                "one element recorded more operations than a template can address",
            )
        })
    }

    fn note_slot(&self, ctx: &Ctx<'_>, slot: Slot) -> JsResult<()> {
        match self.discovery.borrow_mut().as_mut() {
            Some(discovery) => {
                discovery.slots.push(slot);
                Ok(())
            }
            None => Err(Exception::throw_type(ctx, "no template is being defined")),
        }
    }
}

/// Finds the first inline handler, if any. A handler supplied through a slot
/// has both an [`UNFILLED`] id and a matching slot record.
fn inline_handler(arena: &SpecArena, slots: &[Slot]) -> Option<&'static str> {
    let filled = |node: SpecId, op: u16| {
        slots
            .iter()
            .any(|slot| slot.node() == node && slot.site() == SlotSite::Handler { op })
    };

    for id in 0..arena.len() as SpecId {
        let Some(node) = arena.node(id) else { continue };
        for (index, op) in node.ops().iter().enumerate() {
            let index = index as u16;
            match op {
                SpecOp::Callback(name, callback) => {
                    if *callback != UNFILLED || !filled(id, index) {
                        return Some(name);
                    }
                }
                // An action's name is the script's own and is not a slot, so a
                // template can never hold one.
                SpecOp::ActionCallback(..) => return Some("on_action"),
                _ => {}
            }
        }
    }

    None
}

/// Returns the index of the first parameter unused by any builder call.
fn unused_argument(arity: usize, slots: &[Slot]) -> Option<usize> {
    (0..arity).find(|argument| {
        !slots
            .iter()
            .any(|slot| slot.argument() as usize == *argument)
    })
}

/// Converts a text slot using the same three types as `.child(value)`.
/// Validate before coercion to reject objects and functions. Then use the
/// equivalent of `.child(String(value))` so numbers look the same with and
/// without templates.
fn text_of<'js>(ctx: &Ctx<'js>, value: &Value<'js>) -> JsResult<String> {
    if matches!(super::bridge(ctx, value)?, Bridged::Nil) {
        return Err(Exception::throw_type(
            ctx,
            "this template argument fills a text child and must be a string, a number \
             or a boolean",
        ));
    }
    Ok(value.clone().get::<Coerced<String>>()?.0)
}

#[cfg(test)]
mod tests {
    use std::{ops::Deref, rc::Rc};

    use gpui::{TestAppContext, VisualTestContext};

    use crate::{ShellRuntime, runtime::ApplicationGeneration};

    /// Templates can outlive a render. A reload evaluates the module and
    /// defines its templates again, so release the old ones with the
    /// application's callbacks and tasks.
    #[gpui::test]
    fn releasing_an_application_drops_the_templates_it_defined(cx: &mut TestAppContext) {
        struct Host;

        impl gpui::Render for Host {
            fn render(
                &mut self,
                _: &mut gpui::Window,
                _: &mut gpui::Context<Self>,
            ) -> impl gpui::IntoElement {
                gpui::div()
            }
        }

        const SOURCE: &str = r#"
import { View, div } from "sitka-gpui";
const template = globalThis.__template;
const Row = template((value) => div().child(value));
export default class Board extends View {
  render() { return div().child(Row("one")).child(Row("two")); }
}
"#;

        cx.update(|cx| crate::init(cx));
        let runtime = ShellRuntime::new_isolated().expect("runtime");
        cx.update(|cx| runtime.set_global(cx));

        let application = ApplicationGeneration::new(41);
        let mut view_type = runtime.load_source("templates.js", SOURCE).expect("load");
        view_type.application = Some(Rc::clone(&application));

        let window = cx.add_window(|_, _| Host);
        let mut context = VisualTestContext::from_window(*window.deref(), cx);
        let object = context.update(|window, cx| {
            runtime
                .instantiate(&view_type, window, cx)
                .expect("instantiate")
        });

        context.update(|window, cx| {
            runtime
                .build_snapshot(&object, None, crate::policy::default(), window, cx)
                .expect("render");
        });
        assert_eq!(
            runtime.live_template_count(),
            1,
            "the render should have defined the row template"
        );

        context.update(|_, _| runtime.release_application_generation_without_context(&application));
        assert_eq!(
            runtime.live_template_count(),
            0,
            "releasing the application must free what its templates were holding"
        );
    }
}
