use gpui::App;
use gpui_base::behavior::{
    Behavior, ContextRows, DragToChoose, FillGaps, LoadingDelay, PointerSlack, Setting, TypeAhead,
};

/// What a list, or a component with a list in it, says about the details of its behavior.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ListBehavior {
    pub(crate) context_rows: Setting<ContextRows>,
    pub(crate) loading_delay: Setting<LoadingDelay>,
    pub(crate) fill_gaps: Setting<FillGaps>,
    pub(crate) pointer_slack: Setting<PointerSlack>,
    pub(crate) type_ahead: Setting<TypeAhead>,
    pub(crate) drag_to_choose: Setting<DragToChoose>,
}

impl ListBehavior {
    pub(crate) fn context_rows(&self, cx: &App) -> Option<ContextRows> {
        self.context_rows.resolve(Behavior::global(cx).context_rows)
    }

    pub(crate) fn fills_gaps(&self, cx: &App) -> bool {
        let application = Behavior::global(cx).fill_gaps;
        self.fill_gaps.resolve(application).is_some()
    }

    pub(crate) fn drags_to_choose(&self, cx: &App) -> bool {
        let application = Behavior::global(cx).drag_to_choose;
        self.drag_to_choose.resolve(application).is_some()
    }

    pub(crate) fn pointer_slack(&self, cx: &App) -> Option<PointerSlack> {
        self.pointer_slack
            .resolve(Behavior::global(cx).pointer_slack)
    }

    pub(crate) fn type_ahead(&self, cx: &App) -> Option<TypeAhead> {
        self.type_ahead.resolve(Behavior::global(cx).type_ahead)
    }

    pub(crate) fn loading_delay(&self, cx: &App) -> Option<LoadingDelay> {
        self.loading_delay
            .resolve(Behavior::global(cx).loading_delay)
    }
}
