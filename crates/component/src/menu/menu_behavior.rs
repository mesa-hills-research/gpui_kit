use gpui::App;
use gpui_base::behavior::{
    Behavior, ContextRows, DragToChoose, FillGaps, PointerSlack, Setting, SubmenuCone, TypeAhead,
};

use super::menu_highlight::Cone;

/// What a menu says about the details of its behavior.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct MenuBehavior {
    pub(super) submenu_cone: Setting<SubmenuCone>,
    pub(super) context_rows: Setting<ContextRows>,
    pub(super) fill_gaps: Setting<FillGaps>,
    pub(super) pointer_slack: Setting<PointerSlack>,
    pub(super) type_ahead: Setting<TypeAhead>,
    pub(super) drag_to_choose: Setting<DragToChoose>,
}

impl MenuBehavior {
    /// These settings, with `other`'s for what they leave open.
    pub(super) fn or(self, other: Self) -> Self {
        Self {
            submenu_cone: self.submenu_cone.or(other.submenu_cone),
            context_rows: self.context_rows.or(other.context_rows),
            fill_gaps: self.fill_gaps.or(other.fill_gaps),
            pointer_slack: self.pointer_slack.or(other.pointer_slack),
            type_ahead: self.type_ahead.or(other.type_ahead),
            drag_to_choose: self.drag_to_choose.or(other.drag_to_choose),
        }
    }

    pub(super) fn cone(&self, cx: &App) -> Option<Cone> {
        let (stop_delay, reach) = self
            .submenu_cone
            .resolve(Behavior::global(cx).submenu_cone)?
            .numbers();
        Some(Cone {
            stop_delay: stop_delay.as_secs_f64() * 1000.,
            reach: reach.into(),
        })
    }

    pub(super) fn fills_gaps(&self, cx: &App) -> bool {
        let application = Behavior::global(cx).fill_gaps;
        self.fill_gaps.resolve(application).is_some()
    }

    pub(super) fn drags_to_choose(&self, cx: &App) -> bool {
        let application = Behavior::global(cx).drag_to_choose;
        self.drag_to_choose.resolve(application).is_some()
    }

    pub(super) fn pointer_slack(&self, cx: &App) -> Option<PointerSlack> {
        self.pointer_slack
            .resolve(Behavior::global(cx).pointer_slack)
    }

    pub(super) fn type_ahead(&self, cx: &App) -> Option<TypeAhead> {
        self.type_ahead.resolve(Behavior::global(cx).type_ahead)
    }

    pub(super) fn context_rows(&self, cx: &App) -> Option<ContextRows> {
        self.context_rows.resolve(Behavior::global(cx).context_rows)
    }
}
