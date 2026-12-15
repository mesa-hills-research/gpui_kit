//! Composable questionnaire controls.
//!
//! [`gpui_base::questionnaire`] manages answers and validation. It also handles
//! navigation, focus, and shortcuts. This module draws the controls. Import both
//! through `gpui_component::questionnaire::*`.

mod components;

pub use components::*;
pub use gpui_base::questionnaire::{
    QuestionnaireAnswer, QuestionnaireAnswerChange, QuestionnaireAnswers,
    QuestionnaireChoiceDefinition, QuestionnaireChoiceState, QuestionnaireEvent,
    QuestionnaireInputDefinition, QuestionnaireItemDefinition, QuestionnaireItemState,
    QuestionnaireItemStatus, QuestionnaireNavigationState, QuestionnaireProgressState,
    QuestionnaireSchemaError, QuestionnaireShortcutMode, QuestionnaireState,
    QuestionnaireSubmission, QuestionnaireSubmissionItem, QuestionnaireValidationContext,
    QuestionnaireValidationError, QuestionnaireValidator,
};

pub(crate) fn init(_: &mut gpui::App) {}
