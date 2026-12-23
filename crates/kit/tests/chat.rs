//! People, files, and messages: what the pointer, the keyboard, and a screen reader get of them.

mod common;

use std::{cell::RefCell, rc::Rc};

use sitka_gpui::component::{
    attachment::{
        Attachment, AttachmentActions, AttachmentContent, AttachmentDescription, AttachmentGroup,
        AttachmentMedia, AttachmentStatus, AttachmentTitle,
    },
    avatar::{Avatar, AvatarGroup},
    button::Button,
    message_scroller::{MessageScroller, MessageScrollerState},
};
use sitka_gpui::test::TestWindowExt as _;
use sitka_gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, ElementId, Render, Role,
    TestAppContext, Window, div, prelude::*, px, size,
};

struct Scene(Box<dyn Fn(&mut Window, &mut App) -> AnyElement>);

impl Render for Scene {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child((self.0)(window, cx))
    }
}

fn open(
    cx: &mut TestAppContext,
    content: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
) -> AnyWindowHandle {
    cx.update(sitka_gpui::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    let (handle, _) = common::open_window(cx, Some(size(px(400.), px(300.))), |_, cx| {
        cx.new(|_| Scene(Box::new(content)))
    });
    draw(cx, handle.into());
    handle.into()
}

fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
}

fn act<R>(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    act: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    let result = cx
        .update_window(window, |_, window, cx| act(window, cx))
        .unwrap();
    draw(cx, window);
    result
}

#[sitka_gpui::test]
fn an_avatar_has_the_name_of_its_person(cx: &mut TestAppContext) {
    let window = open(cx, |_, _| {
        let named = |name: &'static str| Avatar::new().name(name);
        div()
            .child(named("Ada Lovelace").id("ada"))
            .child(named("Bo").accessibility_label("Bo, away").id("bo"))
            .child(Avatar::new().id("nobody"))
            .child(
                AvatarGroup::new()
                    .id("team")
                    .accessibility_label("Team")
                    .children(["Ada", "Bo", "Cy", "Di", "Eve"].map(named))
                    .ellipsis(),
            )
            .into_any_element()
    });
    act(cx, window, |window, _| {
        let told = |avatar: sitka_gpui::test::ElementSnapshot| {
            (avatar.role(), avatar.label().map(ToOwned::to_owned))
        };
        let image = |name: &str| (Some(Role::Image), Some(name.to_owned()));
        assert_eq!(told(window.find("ada")), image("Ada Lovelace"));
        assert_eq!(told(window.find("bo")), image("Bo, away"));
        assert_eq!(told(window.find("nobody")), (None, None));
        let team = window.within("team");
        assert_eq!(told(team.find(0usize)), image("Ada"));
        assert_eq!(told(team.find(2usize)), image("Cy"));
        assert_eq!(told(team.find("more")), image("2 more"));
    });
}

type Log = Rc<RefCell<Vec<&'static str>>>;

/// An attachment that notes what's done with it.
fn file(id: &'static str, status: AttachmentStatus, log: &Log) -> Attachment {
    let note = |what: &'static str| {
        let log = log.clone();
        move |_: &_, _: &mut Window, _: &mut App| log.borrow_mut().push(what)
    };
    Attachment::new()
        .id(id)
        .status(status)
        .media(AttachmentMedia::new())
        .content(
            AttachmentContent::new()
                .title(AttachmentTitle::new(id))
                .description(AttachmentDescription::new("PDF")),
        )
        .on_click(note("open"))
        .on_retry(note("retry"))
        .on_remove(note("remove"))
}

/// The part of the attachment `id` with the name `part`.
fn part(id: &'static str, part: &'static str) -> ElementId {
    (ElementId::from(id), part).into()
}

#[sitka_gpui::test]
fn each_part_of_an_attachment_is_a_button_of_its_own(cx: &mut TestAppContext) {
    let log = Log::default();
    let window =
        open(cx, {
            let log = log.clone();
            move |_, _| {
                let log = log.clone();
                div()
                    .p_4()
                    .child(file("notes.txt", AttachmentStatus::Failed, &log).actions(
                        AttachmentActions::new().child(Button::new("share").label("Share")),
                    ))
                    .into_any_element()
            }
        });
    let took = |log: &Log| log.borrow_mut().drain(..).collect::<Vec<_>>();
    let parts = ["retry-media", "retry", "remove"].map(|name| part("notes.txt", name));
    for (id, done) in parts.iter().zip(["retry", "retry", "remove"]) {
        act(cx, window, |window, cx| window.click(id.clone(), cx));
        assert_eq!(took(&log), [done]);
    }
    act(cx, window, |window, cx| window.click("share", cx));
    assert!(took(&log).is_empty());
    act(cx, window, |window, cx| {
        window.click_at("notes.txt", sitka_gpui::point(px(60.), px(10.)), cx)
    });
    assert_eq!(took(&log), ["open"]);

    // The two that try again are one stop. "Share" does nothing.
    for done in [&["open"][..], &["retry"], &[], &["remove"]] {
        act(cx, window, |window, cx| window.press("tab", cx));
        act(cx, window, |window, cx| window.press("enter", cx));
        assert_eq!(took(&log), done);
    }
}

#[sitka_gpui::test]
fn an_attachment_tells_its_name(cx: &mut TestAppContext) {
    let window = open(cx, |_, _| {
        let log = Log::default();
        let named = |id: &'static str, title: &'static str| {
            file(id, AttachmentStatus::Uploading, &log)
                .progress(42.)
                .content(AttachmentContent::new().title(AttachmentTitle::new(title)))
        };
        div()
            .child(named("a", "plan\u{202e}b.pdf"))
            .child(named("b", "photo.jpg").accessibility_label("Photo of a boat"))
            .into_any_element()
    });
    act(cx, window, |window, _| {
        for (id, name) in [("a", "plan\u{fffd}b.pdf"), ("b", "Photo of a boat")] {
            let open = window.find(id);
            assert_eq!(
                (open.role(), open.label()),
                (Some(Role::Button), Some(name))
            );
            let ring = window.find(part(id, "progress"));
            assert_eq!(ring.role(), Some(Role::ProgressIndicator));
            assert_eq!(ring.label(), Some(name));
        }
    });
}

#[sitka_gpui::test]
fn trying_again_leaves_the_focus_on_the_attachment(cx: &mut TestAppContext) {
    let failed = Rc::new(RefCell::new(true));
    let window = open(cx, {
        let failed = failed.clone();
        move |_, _| {
            let again = failed.clone();
            let status = if *failed.borrow() {
                AttachmentStatus::Failed
            } else {
                AttachmentStatus::Uploading
            };
            file("notes.txt", status, &Log::default())
                .on_retry(move |_, window, _| {
                    *again.borrow_mut() = false;
                    window.refresh();
                })
                .into_any_element()
        }
    });
    for _ in 0..2 {
        act(cx, window, |window, cx| window.press("tab", cx));
    }
    let focused = |window: &mut Window, id: ElementId| window.find(id).focused();
    act(cx, window, |window, cx| {
        assert_eq!(focused(window, part("notes.txt", "retry")), Some(true));
        window.press("enter", cx);
    });
    assert!(!*failed.borrow());
    act(cx, window, |window, _| {
        assert_eq!(focused(window, "notes.txt".into()), Some(true));
    });
}

#[sitka_gpui::test]
fn the_focus_goes_on_to_the_next_attachment_of_a_group(cx: &mut TestAppContext) {
    let names = Rc::new(RefCell::new(vec!["a.pdf", "b.pdf", "c.pdf"]));
    let window = open(cx, {
        let names = names.clone();
        move |_, _| {
            let files = names.borrow().clone().into_iter().map(|name| {
                let names = names.clone();
                file(name, AttachmentStatus::Complete, &Log::default()).on_remove(
                    move |_, window, _| {
                        names.borrow_mut().retain(|other| *other != name);
                        window.refresh();
                    },
                )
            });
            AttachmentGroup::new("files")
                .children(files)
                .into_any_element()
        }
    });
    for _ in 0..4 {
        act(cx, window, |window, cx| window.press("tab", cx));
    }
    for next in ["b.pdf", "c.pdf", "a.pdf"] {
        act(cx, window, |window, cx| {
            let remove = window.within("files").find(part(next, "remove"));
            assert_eq!(remove.focused(), Some(true), "{next}");
            window.press("enter", cx);
        });
    }
    assert!(names.borrow().is_empty());
}

/// Twenty messages of 60 px, each with a button.
fn talk(state: &sitka_gpui::Entity<MessageScrollerState>, log: &Log) -> MessageScroller {
    let log = log.clone();
    MessageScroller::new("talk", state.clone(), move |index, _, _| {
        let log = log.clone();
        div().h(px(28.)).child(
            Button::new("reply")
                .label("Reply")
                .on_click(move |_, _, _| log.borrow_mut().push("reply"))
                .tab_stop(index == 19),
        )
    })
    .accessibility_label("Talk with Ada")
}

#[sitka_gpui::test]
fn the_keys_scroll_a_conversation(cx: &mut TestAppContext) {
    let log = Log::default();
    let state = cx.new(|cx| MessageScrollerState::new(20, cx));
    let window = open(cx, {
        let (state, log) = (state.clone(), log.clone());
        move |_, _| talk(&state, &log).into_any_element()
    });
    /// The px above the view. Each message takes 28 px, with 32 px between two.
    fn top(state: &sitka_gpui::Entity<MessageScrollerState>, cx: &TestAppContext) -> f32 {
        let top = state.read_with(cx, |state, _| state.logical_scroll_top());
        top.item_ix as f32 * 60. + top.offset_in_item.as_f32()
    }
    let viewport = part("talk", "viewport");
    act(cx, window, |window, cx| {
        let view = window.within("talk").find(viewport.clone());
        assert_eq!(view.role(), Some(Role::Log));
        assert_eq!(view.label(), Some("Talk with Ada"));
        window.press("tab", cx);
    });
    act(cx, window, |window, _| {
        let view = window.within("talk").find(viewport.clone());
        assert_eq!(view.focused(), Some(true));
    });

    let end = top(&state, cx);
    let page = state.read_with(cx, |state, _| state.viewport_height().as_f32()) * 0.875;
    let mut at = end;
    for (key, by) in [
        ("up", -40.),
        ("pageup", -page),
        ("shift-space", -page),
        ("down", 40.),
        ("space", page),
        ("pagedown", page),
    ] {
        act(cx, window, |window, cx| window.press(key, cx));
        at = (at + by).min(end);
        let now = top(&state, cx);
        assert!((now - at).abs() < 1., "{key}: {now} instead of {at}");
    }
    act(cx, window, |window, cx| window.press("home", cx));
    assert_eq!(top(&state, cx), 0.);
    assert!(!state.read_with(cx, |state, _| state.is_following_tail()));
    act(cx, window, |window, cx| window.press("end", cx));
    assert!((top(&state, cx) - end).abs() < 1.);
    assert!(state.read_with(cx, |state, _| state.is_following_tail()));

    // Space presses the button in a message, and doesn't scroll.
    act(cx, window, |window, cx| window.press("tab", cx));
    act(cx, window, |window, cx| window.press("space", cx));
    assert_eq!(*log.borrow(), ["reply"]);
    assert!((top(&state, cx) - end).abs() < 1.);
}

#[sitka_gpui::test]
fn the_keys_go_on_in_the_conversation_after_a_jump_to_its_end(cx: &mut TestAppContext) {
    let state = cx.new(|cx| MessageScrollerState::new(20, cx));
    let window = open(cx, {
        let state = state.clone();
        move |_, _| talk(&state, &Log::default()).into_any_element()
    });
    act(cx, window, |window, cx| window.press("tab", cx));
    act(cx, window, |window, cx| window.press("home", cx));
    act(cx, window, |window, cx| window.press("tab", cx));
    act(cx, window, |window, _| {
        let jump = window.within("talk").find(part("talk", "jump-to-latest"));
        assert_eq!(jump.focused(), Some(true));
        assert_eq!(jump.label(), Some("Jump to latest"));
    });
    act(cx, window, |window, cx| window.press("enter", cx));
    assert!(state.read_with(cx, |state, _| state.is_following_tail()));
    act(cx, window, |window, _| {
        let view = window.within("talk").find(part("talk", "viewport"));
        assert_eq!(view.focused(), Some(true));
    });
}
