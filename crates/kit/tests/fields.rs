//! Text and number fields, the controls in them, and the forms around them.

mod common;

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use common::scene::{act, draw, open};
use sitka_gpui::base::test_support::{ElementSnapshot, snapshots};
use sitka_gpui::component::{
    IndexPath,
    checkbox::Checkbox,
    color_picker::{ColorPickerState, ColorSelect},
    combobox::{Combobox, ComboboxState},
    date_picker::{DatePicker, DatePickerState},
    form::{Field, Form},
    input::{
        Editor, EditorState, Input, InputGroup, InputGroupAddon, InputState, NumberInput, OtpInput,
        OtpState, Paste, Textarea, TextareaState,
    },
    radio::RadioGroup,
    select::{SearchableVec, Select, SelectState},
    set_locale,
    slider::{Slider, SliderState},
    switch::Switch,
    time_field::{TimeField, TimeFieldState},
};
use sitka_gpui::test::TestWindowExt as _;
use sitka_gpui::{
    AnyWindowHandle, App, AppContext as _, ClipboardItem, Entity, Focusable as _, Role,
    TestAppContext, Window, div, prelude::*, px,
};

#[cfg(target_os = "macos")]
const SELECT_ALL: &str = "cmd-a";
#[cfg(not(target_os = "macos"))]
const SELECT_ALL: &str = "ctrl-a";

fn text(value: &str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).default_value(value.to_string()))
}

#[sitka_gpui::test]
fn the_buttons_in_a_field_have_names(cx: &mut TestAppContext) {
    let window = open(cx, |window, cx| {
        let (name, password) = (text("Ada", window, cx), text("secret", window, cx));
        password.update(cx, |state, cx| state.set_masked(true, window, cx));
        move |_, _| {
            div()
                .child(Input::new(&name).id("name").cleanable(true))
                .child(Input::new(&password).id("password").mask_toggle())
                .into_any_element()
        }
    });
    let label = |field: &'static str, button: &'static str, cx: &mut TestAppContext| {
        act(cx, window, |window, _| {
            window
                .within(field)
                .find(button)
                .label()
                .map(str::to_string)
        })
    };
    assert_eq!(label("name", "clean", cx).as_deref(), Some("Clear"));
    let toggle = label("password", "toggle-mask", cx);
    assert_eq!(toggle.as_deref(), Some("Show password"));
    act(cx, window, |window, cx| {
        window.within("password").click("toggle-mask", cx)
    });
    let toggle = label("password", "toggle-mask", cx);
    assert_eq!(toggle.as_deref(), Some("Hide password"));
}

#[sitka_gpui::test]
fn the_keyboard_can_show_a_password(cx: &mut TestAppContext) {
    let window = open(cx, |window, cx| {
        let password = text("secret", window, cx);
        password.update(cx, |state, cx| state.set_masked(true, window, cx));
        move |_, _| {
            Input::new(&password)
                .id("password")
                .mask_toggle()
                .into_any_element()
        }
    });
    for (key, label) in [("space", "Hide password"), ("enter", "Show password")] {
        act(cx, window, |window, cx| window.click("password", cx));
        act(cx, window, |window, cx| window.press("tab", cx));
        act(cx, window, |window, _| {
            let toggle = window.within("password").find("toggle-mask");
            assert_eq!(toggle.focused(), Some(true));
        });
        act(cx, window, |window, cx| window.press(key, cx));
        act(cx, window, |window, _| {
            let toggle = window.within("password").find("toggle-mask");
            assert_eq!(toggle.label(), Some(label), "{key}");
            assert_eq!(toggle.focused(), Some(true));
        });
    }
}

#[sitka_gpui::test]
fn a_number_field_takes_the_number_out_of_a_paste(cx: &mut TestAppContext) {
    let number = Rc::new(RefCell::new(None));
    let window = open(cx, |window, cx| {
        let state = text("7", window, cx);
        *number.borrow_mut() = Some(state.clone());
        move |_, _| NumberInput::new(&state).into_any_element()
    });
    let state = number.take().unwrap();
    act(cx, window, |window, cx| {
        state.update(cx, |state, cx| state.focus(window, cx))
    });
    let mut paste = |pasted: &str, keys: &[&str]| {
        cx.write_to_clipboard(ClipboardItem::new_string(pasted.into()));
        act(cx, window, |window, cx| {
            state.update(cx, |state, cx| state.set_value("7", window, cx));
            for key in keys {
                window.press(key, cx);
            }
            window.dispatch_action(Box::new(Paste), cx);
        });
        cx.read(|cx| state.read(cx).value().to_string())
    };
    for (pasted, expected) in [
        ("42", "42"),
        (" 42 ", "42"),
        ("42\n", "42"),
        ("$1,234.50", "1234.50"),
        ("1.234,50 €", "1234.50"),
        ("1,234", "1234"),
        ("−5", "-5"),
        ("+5", "+5"),
        ("1 234,5", "1234.5"),
        ("–3.50", "-3.50"),
        // Several numbers, and none.
        ("3 of 4", "7"),
        ("4\n2", "7"),
        ("12\t30", "7"),
        ("5 5", "7"),
        ("none", "7"),
    ] {
        assert_eq!(paste(pasted, &[SELECT_ALL]), expected, "{pasted}");
    }
    // It goes in at the caret, where a sign can't.
    assert_eq!(paste(" 5 ", &["end"]), "75");
    assert_eq!(paste("-5 kg", &["end"]), "7");

    set_locale("de");
    draw(cx, window);
    let german = {
        cx.write_to_clipboard(ClipboardItem::new_string("1,234".into()));
        act(cx, window, |window, cx| {
            window.press(SELECT_ALL, cx);
            window.dispatch_action(Box::new(Paste), cx);
        });
        cx.read(|cx| state.read(cx).value().to_string())
    };
    set_locale("en");
    assert_eq!(german, "1.234");
}

/// Puts elements in reading order, and one before what's in it.
fn sort(elements: &mut [ElementSnapshot]) {
    elements.sort_by_key(|element| {
        let bounds = element.bounds();
        let size = bounds.size;
        (bounds.top(), bounds.left(), -size.width, -size.height)
    });
}

/// The accessible elements with a name, as `role "name", description`.
fn named(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<String> {
    act(cx, window, |window, _| {
        let mut elements = snapshots(window);
        elements.retain(|element| element.visible() && element.role().is_some());
        sort(&mut elements);
        let described = |element: &ElementSnapshot| {
            let (role, name) = (element.role()?, element.label()?);
            let description = element.description();
            Some(match description {
                Some(description) => format!("{role:?} {name:?}, {description}"),
                None => format!("{role:?} {name:?}"),
            })
        };
        elements.iter().filter_map(described).collect()
    })
}

#[sitka_gpui::test]
fn a_label_names_its_control(cx: &mut TestAppContext) {
    let window = open(cx, |window, cx| {
        let (name, copies) = (text("Ada", window, cx), text("2", window, cx));
        let notes = cx.new(|cx| TextareaState::new(window, cx).placeholder("Anything else"));
        let code = cx.new(|cx| OtpState::new(4, window, cx));
        let plan = cx.new(|cx| {
            let plans = SearchableVec::new(vec!["Free", "Team"]);
            SelectState::new(plans, Some(IndexPath::new(0)), window, cx)
        });
        let team = cx.new(|cx| {
            let teams = SearchableVec::new(vec!["Design", "Sales"]);
            ComboboxState::new(teams, Vec::new(), window, cx)
        });
        let quality = cx.new(|_| SliderState::new());
        let price = cx.new(|_| SliderState::new().default_value((20., 40.)));
        let day = cx.new(|cx| DatePickerState::new(window, cx));
        let time = cx.new(|cx| TimeFieldState::new(window, cx));
        let color = cx.new(|cx| ColorPickerState::new(window, cx));
        move |_, _| {
            let field = |label: &'static str| Field::new().label(label);
            Form::new()
                .child(field("Name").child(Input::new(&name)))
                .child(field("Notes").child(Textarea::new(&notes).h(px(32.))))
                .child(field("Copies").child(NumberInput::new(&copies)))
                .child(field("Code").child(OtpInput::new(&code)))
                .child(field("Plan").child(Select::new(&plan)))
                .child(field("Team").child(Combobox::new(&team)))
                .child(field("News").child(Switch::new("news")))
                .child(field("Terms").child(Checkbox::new("terms")))
                .child(field("Size").child(RadioGroup::new("size").child("A4").child("A5")))
                .child(field("Quality").child(Slider::new(&quality)))
                .child(field("Price").child(Slider::new(&price)))
                .child(field("Day").child(DatePicker::new(&day)))
                .child(field("Time").child(TimeField::new(&time)))
                .child(field("Color").child(ColorSelect::new(&color)))
                .into_any_element()
        }
    });
    assert_eq!(
        named(cx, window),
        [
            "TextInput \"Name\"",
            "MultilineTextInput \"Notes\"",
            "SpinButton \"Copies\"",
            "Button \"Decrement\"",
            "Button \"Increment\"",
            "TextInput \"Code\"",
            "ComboBox \"Plan\"",
            "ComboBox \"Team\"",
            "Switch \"News\"",
            "CheckBox \"Terms\"",
            "RadioGroup \"Size\"",
            "RadioButton \"A4\"",
            "RadioButton \"A5\"",
            "Slider \"Quality\"",
            "Group \"Price\"",
            "Slider \"Price\"",
            "Slider \"Price\"",
            "ComboBox \"Day\"",
            "TimeInput \"Time\"",
            "Button \"Color\"",
        ]
    );
}

#[sitka_gpui::test]
fn a_name_of_its_own_comes_before_the_label(cx: &mut TestAppContext) {
    let window = open(cx, |window, cx| {
        let states = [(); 4].map(|_| text("", window, cx));
        states[1].update(cx, |state, cx| state.set_placeholder("Berlin", window, cx));
        move |_, _| {
            let [own, element, cost, tax] = &states;
            Form::new()
                .child(
                    Field::new()
                        .label("Address")
                        .child(Input::new(own).aria_label("Street and number")),
                )
                // Its text is unknown.
                .child(
                    Field::new()
                        .label_fn(|_, _| div().child("City"))
                        .child(Input::new(element)),
                )
                // What's beside the text isn't the field's control.
                .child(
                    Field::new().label("Cost").error("Too much").child(
                        Input::new(cost)
                            .prefix(Checkbox::new("net"))
                            .suffix(Switch::new("euro").accessibility_label("Euro")),
                    ),
                )
                .child(
                    Field::new().label("Tax").child(
                        InputGroup::new("tax")
                            .input(Input::new(tax))
                            .addon(InputGroupAddon::new("rate").child(Checkbox::new("reduced"))),
                    ),
                )
                .into_any_element()
        }
    });
    assert_eq!(
        named(cx, window),
        [
            "TextInput \"Street and number\"",
            "TextInput \"Berlin\"",
            "TextInput \"Cost\", Too much",
            "Switch \"Euro\"",
            "TextInput \"Tax\"",
        ]
    );
}

#[sitka_gpui::test]
fn an_error_takes_the_place_of_the_description(cx: &mut TestAppContext) {
    let is_wrong = Rc::new(Cell::new(false));
    let window = open(cx, |window, cx| {
        let email = text("ada", window, cx);
        let is_wrong = is_wrong.clone();
        move |_, _| {
            Form::new()
                .child(
                    Field::new()
                        .label("Email")
                        .description("For the receipt")
                        .when(is_wrong.get(), |this| {
                            this.error("Enter an address with an @.")
                        })
                        .child(Input::new(&email)),
                )
                .child(Field::new().label("Name").error("Enter a name."))
                .into_any_element()
        }
    });
    let error = |cx: &mut TestAppContext| {
        act(cx, window, |window, cx| {
            window.refresh();
            window.render_frame(cx);
            let mut elements = snapshots(window);
            elements.retain(|element| element.role() == Some(Role::Label));
            sort(&mut elements);
            let texts = elements
                .iter()
                .map(|error| error.value().map(str::to_string));
            texts.collect::<Vec<_>>()
        })
    };
    assert_eq!(named(cx, window), ["TextInput \"Email\", For the receipt"]);
    let name = Some("Enter a name.".to_string());
    assert_eq!(error(cx), std::slice::from_ref(&name));
    is_wrong.set(true);
    let email = Some("Enter an address with an @.".to_string());
    assert_eq!(error(cx), [email, name]);
    let email = "TextInput \"Email\", Enter an address with an @.";
    assert_eq!(named(cx, window), [email]);
}

/// The text inside a number field is part of it and not a field of its own.
#[sitka_gpui::test]
fn a_number_field_is_one_spin_button(cx: &mut TestAppContext) {
    let window = open(cx, |window, cx| {
        let copies = text("12", window, cx);
        move |_, _| {
            NumberInput::new(&copies)
                .aria_label("Copies")
                .into_any_element()
        }
    });
    act(cx, window, |window, cx| window.press("tab", cx));
    let elements = act(cx, window, |window, _| {
        let mut elements = snapshots(window);
        elements.retain(|element| element.role().is_some());
        sort(&mut elements);
        let seen = elements.iter().map(|element| {
            let name = element.label().map(str::to_string);
            (
                element.role().unwrap(),
                name,
                element.focused() == Some(true),
            )
        });
        seen.collect::<Vec<_>>()
    });
    let name = |name: &str| Some(name.to_string());
    assert_eq!(
        elements,
        [
            (Role::SpinButton, name("Copies"), true),
            (Role::Button, name("Decrement"), false),
            (Role::Button, name("Increment"), false),
        ]
    );
}

#[sitka_gpui::test]
fn the_find_panel_goes_by_the_rules_of_a_field(cx: &mut TestAppContext) {
    let editor = Rc::new(RefCell::new(None));
    let window = open(cx, |window, cx| {
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .default_value("let a = b;")
                .searchable(true)
        });
        state.focus_handle(cx).focus(window, cx);
        *editor.borrow_mut() = Some(state.clone());
        move |_, _| Editor::new(&state).h(px(200.)).into_any_element()
    });
    let editor = editor.take().unwrap();
    act(cx, window, |window, cx| {
        editor.update(cx, |state, cx| state.open_search(true, cx));
        window.refresh();
    });
    act(cx, window, |window, cx| window.input("a", cx));
    let query =
        |cx: &mut TestAppContext| cx.read(|cx| editor.read(cx).search_session().query.to_string());
    assert_eq!(query(cx), "a");
    // To the replacement and back, where Tab selects what's to find.
    for key in ["tab", "tab"] {
        act(cx, window, |window, cx| window.press(key, cx));
    }
    act(cx, window, |window, cx| window.input("b", cx));
    assert_eq!(query(cx), "b");
    let names = named(cx, window);
    let buttons = names.iter().filter(|name| name.starts_with("Button"));
    assert_eq!(
        buttons.collect::<Vec<_>>(),
        [
            "Button \"Show replace\"",
            "Button \"Previous match\"",
            "Button \"Next match\"",
            "Button \"Close\"",
            "Button \"Match case\"",
            "Button \"Replace\"",
            "Button \"Replace All\"",
        ]
    );
}
