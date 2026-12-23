use crate::{common, platform};
use sitka_gpui::{
    App, AppContext, ClipboardItem, Context, Entity, IntoElement, Render, SharedString,
    Subscription, TestAppContext, Window, WindowHandle,
    base::Root,
    component::input::{Enter, Input, InputEvent, InputState, KeymapPlatform},
    div, point,
    prelude::*,
    px, size,
    test::TestWindowExt,
};
use std::ops::Range;

struct EditingForm {
    first: Entity<InputState>,
    second: Entity<InputState>,
    submissions: Vec<(SharedString, bool, bool)>,
    propagated_submissions: Vec<(bool, bool)>,
    _subscription: Subscription,
}

impl Render for EditingForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .on_action(cx.listener(|this, action: &Enter, _, _| {
                this.propagated_submissions
                    .push((action.secondary, action.shift));
            }))
            .size_full()
            .flex()
            .flex_col()
            .p_4()
            .gap_4()
            .child(
                Input::new(&self.first)
                    .id("editing-first")
                    .w_80()
                    .prefix(div().child("Name"))
                    .suffix(div().child("Required")),
            )
            .child(Input::new(&self.second).id("editing-second").w_80())
    }
}

fn editing_form(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<EditingForm>) {
    editing_form_on(KeymapPlatform::current(), cx)
}

/// The form, with the text keymaps of `platform`.
fn editing_form_on(
    platform: KeymapPlatform,
    cx: &mut TestAppContext,
) -> (WindowHandle<Root>, Entity<EditingForm>) {
    platform::init(platform, cx);
    common::open_window(cx, Some(size(px(640.), px(360.))), |window, cx| {
        cx.new(|cx| {
            let first = cx.new(|cx| InputState::new(window, cx));
            let second = cx.new(|cx| InputState::new(window, cx));
            let subscription = cx.subscribe(&first, |this: &mut EditingForm, input, event, cx| {
                if let InputEvent::PressEnter { secondary, shift } = event {
                    this.submissions
                        .push((input.read(cx).value(), *secondary, *shift));
                }
            });
            EditingForm {
                first,
                second,
                submissions: Vec::new(),
                propagated_submissions: Vec::new(),
                _subscription: subscription,
            }
        })
    })
}

fn assert_edit(
    input: &Entity<InputState>,
    value: &str,
    selection: Range<usize>,
    cursor: usize,
    cx: &App,
) {
    let input = input.read(cx);
    assert_eq!(input.value().as_ref(), value);
    assert_eq!(input.selected_range(), selection);
    assert_eq!(input.cursor(), cursor);
}

#[sitka_gpui::test]
fn shift_arrows_reverse_selection_and_typing_replaces_it(cx: &mut TestAppContext) {
    platform::each(cx, |keys, cx| {
        let (handle, form) = editing_form_on(keys.platform(), cx);
        cx.update_window(handle.into(), |_, window, cx| {
            let input = form.read(cx).first.clone();
            window.click("editing-first", cx);
            window.input("abcd", cx);
            window.press("shift-left", cx);
            window.press("shift-left", cx);
            assert_edit(&input, "abcd", 2..4, 2, cx);
            window.press("shift-right", cx);
            assert_edit(&input, "abcd", 3..4, 3, cx);
            window.input("X", cx);
            assert_edit(&input, "abcX", 4..4, 4, cx);
            assert_eq!(window.find("editing-first").value(), Some("abcX"));

            window.press(keys.line_start(), cx);
            window.press("shift-right", cx);
            window.press("shift-right", cx);
            assert_edit(&input, "abcX", 0..2, 2, cx);
            window.input("Y", cx);
            assert_edit(&input, "YcX", 1..1, 1, cx);
        })
        .unwrap();
    });
}

#[sitka_gpui::test]
fn home_end_and_shift_select_line_boundaries(cx: &mut TestAppContext) {
    platform::each(cx, |keys, cx| {
        let (handle, form) = editing_form_on(keys.platform(), cx);
        cx.update_window(handle.into(), |_, window, cx| {
            let input = form.read(cx).first.clone();
            window.click("editing-first", cx);
            window.input("alpha beta", cx);
            window.press(keys.line_start(), cx);
            assert_edit(&input, "alpha beta", 0..0, 0, cx);
            window.press("right", cx);
            window.press(&format!("shift-{}", keys.line_end()), cx);
            assert_edit(&input, "alpha beta", 1..10, 10, cx);
            window.input("!", cx);
            assert_edit(&input, "a!", 2..2, 2, cx);
            window.press(&format!("shift-{}", keys.line_start()), cx);
            assert_edit(&input, "a!", 0..2, 0, cx);
            window.press(keys.line_end(), cx);
            assert_edit(&input, "a!", 2..2, 2, cx);
            window.input("?", cx);
            assert_eq!(window.find("editing-first").value(), Some("a!?"));
        })
        .unwrap();
    });
}

#[sitka_gpui::test]
fn backspace_and_delete_remove_opposite_sides_and_stop_at_boundaries(cx: &mut TestAppContext) {
    platform::each(cx, |keys, cx| {
        let (handle, form) = editing_form_on(keys.platform(), cx);
        cx.update_window(handle.into(), |_, window, cx| {
            let input = form.read(cx).first.clone();
            window.click("editing-first", cx);
            window.input("abcd", cx);
            window.press("left", cx);
            window.press("left", cx);
            assert_edit(&input, "abcd", 2..2, 2, cx);
            window.press("backspace", cx);
            assert_edit(&input, "acd", 1..1, 1, cx);
            window.press("delete", cx);
            assert_edit(&input, "ad", 1..1, 1, cx);
            window.press(keys.line_start(), cx);
            window.press("backspace", cx);
            assert_edit(&input, "ad", 0..0, 0, cx);
            window.press(keys.line_end(), cx);
            window.press("delete", cx);
            assert_edit(&input, "ad", 2..2, 2, cx);
            window.press(&format!("shift-{}", keys.line_start()), cx);
            window.press("delete", cx);
            assert_edit(&input, "", 0..0, 0, cx);
            window.press("backspace", cx);
            window.press("delete", cx);
            assert_eq!(window.find("editing-first").value(), Some(""));
            window.input("abcd", cx);
            window.press("left", cx);
            window.press("shift-left", cx);
            window.press("shift-left", cx);
            assert_edit(&input, "abcd", 1..3, 1, cx);
            window.press("backspace", cx);
            assert_edit(&input, "ad", 1..1, 1, cx);
        })
        .unwrap();
    });
}

#[sitka_gpui::test]
fn copy_preserves_selection_and_pastes_only_selected_text_into_another_input(
    cx: &mut TestAppContext,
) {
    let (handle, form) = editing_form(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        let input = form.read(cx).first.clone();
        cx.write_to_clipboard(ClipboardItem::new_string("stale".into()));
        window.click("editing-first", cx);
        window.input("keep copy", cx);
        for _ in 0..4 {
            window.press("shift-left", cx);
        }
        window.press("secondary-c", cx);
        assert_edit(&input, "keep copy", 5..9, 5, cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("copy")
        );
        window.click("editing-second", cx);
        window.press("secondary-v", cx);
        assert_eq!(window.find("editing-second").value(), Some("copy"));
        assert_eq!(input.read(cx).value(), "keep copy");
        assert_eq!(form.read(cx).second.read(cx).value(), "copy");
    })
    .unwrap();
}

#[sitka_gpui::test]
fn cut_removes_selection_and_paste_replaces_destination_selection(cx: &mut TestAppContext) {
    let (handle, form) = editing_form(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        let input = form.read(cx).first.clone();
        window.click("editing-first", cx);
        window.input("keep cut", cx);
        for _ in 0..3 {
            window.press("shift-left", cx);
        }
        window.press("secondary-x", cx);
        assert_edit(&input, "keep ", 5..5, 5, cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("cut")
        );
        window.click("editing-second", cx);
        window.input("replace", cx);
        window.press("secondary-a", cx);
        window.press("secondary-v", cx);
        assert_edit(&form.read(cx).second, "cut", 3..3, 3, cx);
        assert_eq!(window.find("editing-first").value(), Some("keep "));
        assert_eq!(window.find("editing-second").value(), Some("cut"));
    })
    .unwrap();
}

#[sitka_gpui::test]
fn copy_and_cut_without_selection_preserve_clipboard_and_text(cx: &mut TestAppContext) {
    let (handle, form) = editing_form(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        let input = form.read(cx).first.clone();
        window.click("editing-first", cx);
        window.input("keep", cx);
        window.press("left", cx);
        cx.write_to_clipboard(ClipboardItem::new_string("saved 🦀".into()));
        for key in ["secondary-c", "secondary-x"] {
            window.press(key, cx);
            assert_edit(&input, "keep", 3..3, 3, cx);
            assert_eq!(window.find("editing-first").value(), Some("keep"));
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("saved 🦀")
            );
        }
        window.click("editing-second", cx);
        window.press("secondary-v", cx);
        assert_eq!(window.find("editing-second").value(), Some("saved 🦀"));
    })
    .unwrap();
}

#[sitka_gpui::test]
fn multiline_clipboard_normalization_preserves_surrounding_text(cx: &mut TestAppContext) {
    let (handle, form) = editing_form(cx);
    for payload in ["one\ntwo", "one\r\ntwo", "one\rtwo", "\none\r\ntwo\n"] {
        cx.update_window(handle.into(), |_, window, cx| {
            let input = form.read(cx).first.clone();
            window.click("editing-first", cx);
            window.press("secondary-a", cx);
            window.input("[old]", cx);
            window.press("left", cx);
            for _ in 0..3 {
                window.press("shift-left", cx);
            }
            assert_edit(&input, "[old]", 1..4, 1, cx);
            cx.write_to_clipboard(ClipboardItem::new_string(payload.into()));
            window.press("secondary-v", cx);
            assert_edit(&input, "[onetwo]", 7..7, 7, cx);
            assert_eq!(window.find("editing-first").value(), Some("[onetwo]"));
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().as_deref(),
                Some(payload)
            );
        })
        .unwrap();
    }
}

#[sitka_gpui::test]
fn double_click_selects_a_word_for_replacement(cx: &mut TestAppContext) {
    let (handle, form) = editing_form(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        let input = form.read(cx).second.clone();
        window.click("editing-second", cx);
        // A word wider than the field keeps the center over actual glyphs,
        // including after horizontal scrolling to the typing cursor.
        let word = "word".repeat(24);
        window.input(&word, cx);
        window.double_click("editing-second", cx);
        assert_eq!(input.read(cx).selected_range(), 0..96);
        assert_eq!(input.read(cx).selected_value().as_ref(), word.as_str());
        window.input("replacement", cx);
        assert_edit(&input, "replacement", 11..11, 11, cx);
        assert_eq!(window.find("editing-second").value(), Some("replacement"));
    })
    .unwrap();
}

#[sitka_gpui::test]
fn pointer_drag_selects_text_and_click_collapses_selection(cx: &mut TestAppContext) {
    let (handle, form) = editing_form(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        let input = form.read(cx).second.clone();
        window.click("editing-second", cx);
        window.input("drag me", cx);
        let text = input.read(cx).text_bounds().expect("rendered text bounds");
        let control = window.find("editing-second").bounds();
        let start = point(text.left(), text.center().y);
        let end = point(control.center().x, start.y);
        window.drag(start, end, cx);
        assert_eq!(input.read(cx).selected_range(), 0..7);
        assert_eq!(input.read(cx).selected_value(), "drag me");
        window.click("editing-second", cx);
        assert_edit(&input, "drag me", 7..7, 7, cx);
        window.drag(end, start, cx);
        assert_edit(&input, "drag me", 0..7, 0, cx);
        window.input("done", cx);
        assert_edit(&input, "done", 4..4, 4, cx);
        assert_eq!(window.find("editing-second").value(), Some("done"));
    })
    .unwrap();
}

#[sitka_gpui::test]
fn enter_reports_modifiers_without_inserting_newlines_or_replacing_selection(
    cx: &mut TestAppContext,
) {
    let (handle, form) = editing_form(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("editing-first", cx);
        window.input("submit", cx);
        window.press("shift-left", cx);
    })
    .unwrap();
    for (key, secondary, shift) in [
        ("enter", false, false),
        ("shift-enter", false, true),
        ("secondary-enter", true, false),
    ] {
        let previous_count = cx.update(|cx| form.read(cx).submissions.len());
        cx.update_window(handle.into(), |_, window, cx| {
            window.press(key, cx);
            assert_edit(&form.read(cx).first, "submit", 5..6, 5, cx);
            assert_eq!(window.find("editing-first").value(), Some("submit"));
        })
        .unwrap();
        cx.run_until_parked();
        common::update_content(handle, &form, cx, |view, _, _| {
            assert_eq!(view.submissions.len(), previous_count + 1);
            assert_eq!(view.propagated_submissions.len(), previous_count + 1);
            assert_eq!(
                view.propagated_submissions.last(),
                Some(&(secondary, shift))
            );
            assert_eq!(
                view.submissions.last(),
                Some(&(SharedString::from("submit"), secondary, shift))
            );
        })
        .unwrap();
    }
}

#[sitka_gpui::test]
fn tab_moves_between_inputs_with_passive_prefix_and_suffix(cx: &mut TestAppContext) {
    let (handle, form) = editing_form(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("editing-first", cx);
        window.input("first", cx);
        window.press("tab", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("editing-first").focused(), Some(false));
        assert_eq!(window.find("editing-second").focused(), Some(true));
        window.input("second", cx);
        window.press("shift-tab", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("editing-first").focused(), Some(true));
        assert_eq!(window.find("editing-second").focused(), Some(false));
        window.press(platform::Keys::host().line_end(), cx);
        window.input("!", cx);
        assert_eq!(window.find("editing-first").value(), Some("first!"));
        assert_eq!(window.find("editing-second").value(), Some("second"));
        assert_eq!(form.read(cx).first.read(cx).value(), "first!");
        assert_eq!(form.read(cx).second.read(cx).value(), "second");
    })
    .unwrap();
}

#[sitka_gpui::test]
fn word_navigation_and_selection_keep_the_original_anchor(cx: &mut TestAppContext) {
    platform::each(cx, |keys, cx| {
        let (handle, form) = editing_form_on(keys.platform(), cx);
        cx.update_window(handle.into(), |_, window, cx| {
            let input = form.read(cx).first.clone();
            window.click("editing-first", cx);
            window.input("alpha beta gamma", cx);
            window.press(&keys.word("left"), cx);
            assert_edit(&input, "alpha beta gamma", 11..11, 11, cx);
            window.press(&keys.word("left"), cx);
            assert_edit(&input, "alpha beta gamma", 6..6, 6, cx);
            window.press(&keys.word("shift-left"), cx);
            assert_edit(&input, "alpha beta gamma", 0..6, 0, cx);
            if keys.is_windows() {
                // Windows stops at the start of each word, so the caret comes
                // back to the anchor before it passes it, and a word takes the
                // space after it.
                window.press(&keys.word("shift-right"), cx);
                assert_edit(&input, "alpha beta gamma", 6..6, 6, cx);
                window.press(&keys.word("shift-right"), cx);
                assert_edit(&input, "alpha beta gamma", 6..11, 11, cx);
                window.input("B", cx);
                assert_edit(&input, "alpha Bgamma", 7..7, 7, cx);
                window.press(&keys.word("right"), cx);
                assert_edit(&input, "alpha Bgamma", 12..12, 12, cx);
                window.press(&keys.word("right"), cx);
                assert_edit(&input, "alpha Bgamma", 12..12, 12, cx);
            } else {
                // macOS and Linux stop at the end of each word going right.
                window.press(&keys.word("shift-right"), cx);
                assert_edit(&input, "alpha beta gamma", 5..6, 5, cx);
                window.press(&keys.word("shift-right"), cx);
                assert_edit(&input, "alpha beta gamma", 6..10, 10, cx);
                window.input("B", cx);
                assert_edit(&input, "alpha B gamma", 7..7, 7, cx);
                window.press(&keys.word("right"), cx);
                assert_edit(&input, "alpha B gamma", 13..13, 13, cx);
                window.press(&keys.word("right"), cx);
                assert_edit(&input, "alpha B gamma", 13..13, 13, cx);
            }
        })
        .unwrap();
    });
}

#[sitka_gpui::test]
fn word_deletion_respects_selection_and_empty_boundaries(cx: &mut TestAppContext) {
    platform::each(cx, |keys, cx| {
        let (handle, form) = editing_form_on(keys.platform(), cx);
        // Deleting a word forward on Windows takes the space after it too.
        let (word_deleted, selection_deleted) = if keys.is_windows() {
            ("beta ", "bta ")
        } else {
            (" beta ", " eta ")
        };
        cx.update_window(handle.into(), |_, window, cx| {
            let input = form.read(cx).first.clone();
            window.click("editing-first", cx);
            window.input("alpha beta gamma", cx);
            window.press(&keys.word("backspace"), cx);
            assert_edit(&input, "alpha beta ", 11..11, 11, cx);
            window.press(keys.line_start(), cx);
            window.press(&keys.word("backspace"), cx);
            assert_edit(&input, "alpha beta ", 0..0, 0, cx);
            window.press(&keys.word("delete"), cx);
            assert_edit(&input, word_deleted, 0..0, 0, cx);
            window.press("right", cx);
            window.press("shift-right", cx);
            window.press(&keys.word("delete"), cx);
            assert_edit(&input, selection_deleted, 1..1, 1, cx);
            window.press(&keys.primary("a"), cx);
            window.press(&keys.word("backspace"), cx);
            for key in [
                "left",
                "right",
                "shift-left",
                "shift-right",
                "backspace",
                "delete",
            ] {
                window.press(&keys.word(key), cx);
                assert_edit(&input, "", 0..0, 0, cx);
            }
            window.input("recovered", cx);
            assert_eq!(window.find("editing-first").value(), Some("recovered"));
        })
        .unwrap();
    });
}

#[sitka_gpui::test]
fn shift_home_and_end_cross_the_anchor_without_resetting_it(cx: &mut TestAppContext) {
    let (handle, form) = editing_form(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        let input = form.read(cx).first.clone();
        window.click("editing-first", cx);
        window.input("abcde", cx);
        window.press("left", cx);
        window.press("left", cx);
        for (key, range, cursor) in [
            ("shift-home", 0..3, 0),
            ("shift-end", 3..5, 5),
            ("shift-home", 0..3, 0),
            ("shift-right", 1..3, 1),
            ("shift-right", 2..3, 2),
            ("shift-right", 3..3, 3),
            ("shift-right", 3..4, 4),
        ] {
            window.press(key, cx);
            assert_edit(&input, "abcde", range, cursor, cx);
        }
        window.input("X", cx);
        assert_eq!(window.find("editing-first").value(), Some("abcXe"));
    })
    .unwrap();
}

#[sitka_gpui::test]
fn clipboard_normalization_preserves_tabs_and_unicode_graphemes(cx: &mut TestAppContext) {
    platform::each(cx, |keys, cx| {
        let (handle, form) = editing_form_on(keys.platform(), cx);
        cx.update_window(handle.into(), |_, window, cx| {
            let input = form.read(cx).first.clone();
            window.click("editing-first", cx);
            window.input("[]", cx);
            window.press("left", cx);
            let payload = "e\u{301}\r\n\t👩‍💻\r中\n";
            cx.write_to_clipboard(ClipboardItem::new_string(payload.into()));
            window.press(&keys.primary("v"), cx);
            let value = "[e\u{301}\t👩‍💻中]";
            let end = value.len() - 1;
            assert_edit(&input, value, end..end, end, cx);
            window.press("left", cx);
            // Arrow selection advances by Unicode scalar, so select the woman,
            // joiner, and laptop before replacing the complete pasted sequence.
            for _ in 0..3 {
                window.press("shift-left", cx);
            }
            assert_eq!(input.read(cx).selected_value(), "👩‍💻");
            window.input("X", cx);
            assert_eq!(
                window.find("editing-first").value(),
                Some("[e\u{301}\tX中]")
            );
            window.press(keys.line_start(), cx);
            window.press("right", cx);
            // The base letter and combining accent are two scalar steps.
            window.press("shift-right", cx);
            window.press("shift-right", cx);
            assert_eq!(input.read(cx).selected_value(), "e\u{301}");
            window.press("delete", cx);
            assert_eq!(window.find("editing-first").value(), Some("[\tX中]"));
        })
        .unwrap();
    });
}
