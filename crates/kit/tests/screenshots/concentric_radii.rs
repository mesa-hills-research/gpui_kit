//! Shapes nested in a rounded one follow its corners.
use super::*;
use sitka_gpui::{
    Axis, Pixels, Point,
    component::{
        WindowExt as _,
        accordion::Accordion,
        alert::Alert,
        attachment::{
            Attachment, AttachmentContent, AttachmentDescription, AttachmentMedia, AttachmentTitle,
        },
        calendar::{Calendar, CalendarState, Date},
        color_picker::{ColorPickerState, ColorSelect},
        command::{Command, CommandItem, CommandState},
        description_list::{DescriptionItem, DescriptionList},
        dialog::DialogFooter,
        input::{
            InlineToken, InlineTokenContext, InputGroup, InputGroupAddon, InputGroupAddonAlignment,
            InputGroupButton, InputGroupInput, InputToken,
        },
        notification::Notification,
        questionnaire::{
            QuestionnaireChoice, QuestionnaireChoiceDefinition, QuestionnaireChoices,
            QuestionnaireItemDefinition, QuestionnaireShortcutMode, QuestionnaireState,
        },
        select::{SearchableVec, Select, SelectState},
        table::{Column, DataTable, TableDelegate, TableState},
        time_field::{TimeField, TimeFieldState},
    },
};

struct SelectPopup {
    language: Entity<SelectState<SearchableVec<&'static str>>>,
}

impl Render for SelectPopup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx).child(Select::new(&self.language).id("language").w(px(220.)))
    }
}

/// The rows of an open Select sit inside its list padding, so the highlight follows the popup's
/// corners.
#[test]
fn select_rows_follow_the_popup_corner() {
    let mut app = app(ThemeMode::Light);
    let window = open(&mut app, (260., 190.), SCALE, |window, cx| SelectPopup {
        language: cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(vec!["Rust", "Go", "Zig"]),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        }),
    });
    act(&mut app, window, |window, cx| {
        window.within("language").click("input", cx);
    });
    app.run_until_parked();
    app.capture(window).unwrap();
    goldens().assert("select-popup", &app.capture(window).unwrap());
}

fn chip(size: sitka_gpui::component::Size, axis: Axis) -> Attachment {
    Attachment::new()
        .with_size(size)
        .axis(axis)
        .media(AttachmentMedia::new().child(sitka_gpui::component::Icon::new(IconName::File)))
        .content(
            AttachmentContent::new()
                .title(AttachmentTitle::new("report.pdf"))
                .description(AttachmentDescription::new("PDF")),
        )
}

struct AttachmentTiles;

impl Render for AttachmentTiles {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use sitka_gpui::component::Size;
        page(cx)
            .child(chip(Size::XSmall, Axis::Horizontal))
            .child(chip(Size::Small, Axis::Horizontal))
            .child(chip(Size::Medium, Axis::Horizontal))
            .child(chip(Size::Large, Axis::Horizontal))
            .child(chip(Size::Small, Axis::Vertical))
    }
}

/// The media tile of a chip takes the radius that keeps it concentric with the card, where the
/// card's padding leaves it inside the card's corner. Roomier sizes keep their own radius.
#[test]
fn attachment_media_follows_the_card_corner() {
    let mut app = app(ThemeMode::Light);
    let window = open(&mut app, (320., 460.), SCALE, |_, _| AttachmentTiles);
    goldens().assert("attachment-media", &app.capture(window).unwrap());
}

struct NotificationHost;

impl Render for NotificationHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        page(cx)
    }
}

/// The close button's hover fill follows the card's corner.
#[test]
fn notification_close_button_follows_the_card_corner() {
    let mut app = app(ThemeMode::Light);
    app.update(|cx| cx.set_reduce_motion(true));
    let window = open(&mut app, (480., 130.), SCALE, |_, _| NotificationHost);
    act(&mut app, window, |window, cx| {
        window.push_notification(
            Notification::new()
                .title("Saved")
                .message("The file was written.")
                .autohide(false),
            cx,
        );
    });
    app.run_until_parked();
    app.advance_clock(Duration::from_secs(1));
    app.capture(window).unwrap();
    act(&mut app, window, |window, cx| {
        let close = window.try_find("close").expect("the close button");
        let position = close.bounds().center();
        window.dispatch_event(
            sitka_gpui::MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Modifiers::default(),
            }
            .to_platform_input(),
            cx,
        );
    });
    app.run_until_parked();
    goldens().assert("notification-close", &app.capture(window).unwrap());
}

struct Rows;

impl TableDelegate for Rows {
    fn columns_count(&self, _: &App) -> usize {
        2
    }
    fn rows_count(&self, _: &App) -> usize {
        2
    }
    fn column(&self, ix: usize, _: &App) -> Column {
        Column::new(
            format!("column-{ix}"),
            if ix == 0 { "Name" } else { "Status" },
        )
        .width(px(140.))
    }
    fn render_td(
        &mut self,
        row: usize,
        col: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div().child(format!("{row}:{col}"))
    }
}

struct Fills {
    table: Entity<TableState<Rows>>,
}

impl Render for Fills {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = |layout: Axis| {
            DescriptionList::new()
                .bordered(true)
                .layout(layout)
                .columns(1)
                .children([
                    DescriptionItem::new("Name").value("Notes"),
                    DescriptionItem::new("Status").value("Saved"),
                ])
        };
        // The page color would hide a fill that pokes out, so the items take another.
        let muted = cx.theme().muted;
        page(cx)
            .child(
                div()
                    .h(px(76.))
                    .flex_none()
                    .child(DataTable::new(&self.table)),
            )
            .child(div().flex_none().child(list(Axis::Horizontal)))
            .child(div().flex_none().child(list(Axis::Vertical)))
            .child(
                div().h(px(84.)).flex_none().child(
                    Accordion::new("fills")
                        .bordered(true)
                        .item(|item| item.title("First").bg(muted))
                        .item(|item| item.title("Second").bg(muted)),
                ),
            )
    }
}

/// A fill at the corner of a bordered frame follows the frame's arc, with no square corner past
/// it.
#[test]
fn fills_at_a_frames_corners_follow_its_arc() {
    let mut app = app(ThemeMode::Light);
    let window = open(&mut app, (320., 420.), SCALE, |window, cx| Fills {
        table: cx.new(|cx| TableState::new(Rows, window, cx)),
    });
    goldens().assert("rounded-fills", &app.capture(window).unwrap());
}

struct Fields {
    amount: Entity<InputState>,
    token: Entity<InputState>,
    color: Entity<ColorPickerState>,
    time: Entity<TimeFieldState>,
    calendar: Entity<CalendarState>,
    questionnaire: Entity<QuestionnaireState>,
}

impl Render for Fields {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let button = InputGroupButton::new("send")
            .primary()
            .small()
            .label("Send");
        let token = |context: &InlineTokenContext, _: &mut Window, _: &mut App| {
            InputToken::new(context).into_any_element()
        };
        let choices = ["first", "second"].map(|choice| {
            QuestionnaireChoice::new(&self.questionnaire, "format", choice).into_any_element()
        });
        let fields = div()
            .flex()
            .flex_col()
            .gap_3()
            .w(px(250.))
            .child(
                Alert::new("saved", "The file was written.")
                    .title("Saved")
                    .on_close(|_, _, _| {}),
            )
            .child(
                InputGroup::new("amount")
                    .large()
                    .input(InputGroupInput::new(&self.amount))
                    .addon(
                        InputGroupAddon::new("action")
                            .align(InputGroupAddonAlignment::InlineEnd)
                            .child(button),
                    ),
            )
            .child(Input::new(&self.token).token(token))
            .child(ColorSelect::new(&self.color))
            .child(TimeField::new(&self.time))
            .child(QuestionnaireChoices::new(&self.questionnaire, "format").children(choices));
        page(cx)
            .flex_row()
            .items_start()
            .child(fields)
            .child(Calendar::new(&self.calendar))
    }
}

/// What's drawn in a field, an alert, or a calendar follows the corner of its frame, or has 3 px where
/// it's farther in.
#[test]
fn what_is_inside_a_frame_follows_its_corner() {
    for (mode, name) in [
        (ThemeMode::Light, "nested-corners"),
        (ThemeMode::Dark, "nested-corners-dark"),
    ] {
        let mut app = app(mode);
        app.update(|cx| cx.set_reduce_motion(true));
        let window = open(&mut app, (560., 400.), 2. * SCALE, |window, cx| Fields {
            amount: cx.new(|cx| InputState::new(window, cx).default_value("Notes")),
            token: cx.new(|cx| {
                let mut input = InputState::new(window, cx);
                let token = InlineToken::new("notes", "notes.md");
                input.replace_with_token(token, window, cx).unwrap();
                input
            }),
            color: cx.new(|cx| {
                ColorPickerState::new(window, cx).default_value(sitka_gpui::hsla(0.6, 0.7, 0.5, 1.))
            }),
            time: cx.new(|cx| TimeFieldState::new(window, cx)),
            calendar: cx.new(|cx| {
                let mut calendar = CalendarState::new(window, cx);
                let day = |day| chrono::NaiveDate::from_ymd_opt(2026, 9, day);
                calendar.set_date(Date::Range(day(8), day(17)), window, cx);
                calendar
            }),
            questionnaire: cx.new(|cx| {
                let choices = ["first", "second"]
                    .map(|choice| QuestionnaireChoiceDefinition::new(choice, choice));
                let item = QuestionnaireItemDefinition::new("format", "Format");
                QuestionnaireState::new(vec![item.with_choices(choices)], cx)
                    .unwrap()
                    .with_shortcuts(QuestionnaireShortcutMode::Letters)
            }),
        });
        goldens().assert(name, &app.capture(window).unwrap());
    }
}

fn hover(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    let moved = sitka_gpui::MouseMoveEvent {
        position,
        pressed_button: None,
        modifiers: Modifiers::default(),
    };
    window.dispatch_event(moved.to_platform_input(), cx);
}

/// A dialog's close button and a footer with a fill follow the dialog's corners.
#[test]
fn what_is_at_a_dialogs_corners_follows_them() {
    let mut app = app(ThemeMode::Light);
    app.update(|cx| cx.set_reduce_motion(true));
    let window = open(&mut app, (480., 260.), 2. * SCALE, |_, _| NotificationHost);
    act(&mut app, window, |window, cx| {
        window.open_dialog(cx, |dialog, _, cx| {
            let footer = DialogFooter::new()
                .bg(cx.theme().primary)
                .p_2()
                .child(Button::new("save").label("Save"));
            dialog
                .title("Unsaved changes")
                .w(px(300.))
                .margin_top(px(30.))
                .p_0()
                .child("Save them first?")
                .footer(footer)
        });
    });
    app.run_until_parked();
    app.advance_clock(Duration::from_secs(1));
    app.capture(window).unwrap();
    act(&mut app, window, |window, cx| {
        let close = window.find("close").bounds().center();
        hover(window, close, cx);
    });
    app.run_until_parked();
    goldens().assert("dialog-corners", &app.capture(window).unwrap());
}

/// A palette without a border of its own fills a dialog up to its corners, and its rows follow them.
#[test]
fn a_command_follows_the_corners_of_its_dialog() {
    let mut app = app(ThemeMode::Light);
    app.update(|cx| cx.set_reduce_motion(true));
    let window = open(&mut app, (360., 220.), 2. * SCALE, |_, _| NotificationHost);
    let mut palette = None;
    act(&mut app, window, |window, cx| {
        let state = cx.new(|cx| CommandState::new(window, cx));
        palette = Some(state.clone());
        window.open_dialog(cx, move |dialog, _, _| {
            let state = state.clone();
            dialog
                .close_button(false)
                .w(px(300.))
                .margin_top(px(24.))
                .p_0()
                .content(move |content, _, _| {
                    let items = ["New file", "Find in files", "Settings"];
                    content.child(
                        Command::new(&state)
                            .bordered(false)
                            .items(items.map(|label| CommandItem::new().label(label))),
                    )
                })
        });
    });
    app.run_until_parked();
    app.advance_clock(Duration::from_secs(1));
    app.capture(window).unwrap();
    act(&mut app, window, |window, cx| {
        // The last row is at the corner.
        let last = Some(IndexPath::new(2));
        palette
            .unwrap()
            .update(cx, |state, cx| state.set_selected_index(last, window, cx));
    });
    app.capture(window).unwrap();
    goldens().assert("command-in-dialog", &app.capture(window).unwrap());
}

/// A key opens the list, and nothing is chosen yet. The control shows the focus, and the list in its popup
/// doesn't.
#[test]
fn a_list_in_a_popup_shows_no_focus() {
    let mut app = app(ThemeMode::Light);
    app.update(|cx| cx.set_reduce_motion(true));
    let window = open(&mut app, (260., 190.), SCALE, |window, cx| SelectPopup {
        language: cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(vec!["Rust", "Go", "Zig"]),
                None,
                window,
                cx,
            )
        }),
    });
    app.capture(window).unwrap();
    for key in ["tab", "enter"] {
        act(&mut app, window, |window, cx| window.press(key, cx));
        app.run_until_parked();
        app.capture(window).unwrap();
    }
    goldens().assert("select-opened-by-key", &app.capture(window).unwrap());
}
