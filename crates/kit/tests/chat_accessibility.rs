//! What a screen reader gets of people, files, and messages. The tests read the tree that GPUI hands to the
//! system.

mod common;

use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};

use sitka_gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, Entity, IntoElement, Render, Role,
    TestAppContext, VisualTestContext, Window,
    accesskit::{Action, ActionRequest, Live, Node, NodeId, TreeId, TreeUpdate},
    component::{
        Icon, IconName, WindowExt as _,
        accordion::Accordion,
        attachment::{
            Attachment, AttachmentContent, AttachmentDescription, AttachmentMedia,
            AttachmentStatus, AttachmentTitle,
        },
        avatar::{Avatar, AvatarGroup},
        button::Button,
        clipboard::Clipboard,
        image_viewer::ImageViewerItem,
        marker::{Marker, MarkerContent},
        message_scroller::{MessageScroller, MessageScrollerState},
    },
    div,
    prelude::*,
    px, size,
    test::TestWindowExt as _,
};

struct Scene(Box<dyn Fn(&mut Window, &mut App) -> AnyElement>);

impl Render for Scene {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child((self.0)(window, cx))
    }
}

struct Page(VisualTestContext);

impl Page {
    fn open(
        cx: &mut TestAppContext,
        content: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        cx.update(sitka_gpui::init);
        cx.update(|cx| cx.set_reduce_motion(true));
        let (window, _) = common::open_window(cx, Some(size(px(400.), px(300.))), |_, cx| {
            cx.new(|_| Scene(Box::new(content)))
        });
        let window: AnyWindowHandle = window.into();
        let mut page = Self(VisualTestContext::from_window(window, cx));
        page.0.update(|window, _| window.simulate_a11y_activation());
        page.draw();
        page
    }

    fn draw(&mut self) {
        for _ in 0..3 {
            self.0.run_until_parked();
            self.0.update(|window, cx| window.render_frame(cx));
        }
    }

    fn press(&mut self, key: &str) {
        self.0.update(|window, cx| window.press(key, cx));
        self.draw();
    }

    fn wait(&mut self, millis: u64) {
        self.0
            .executor()
            .advance_clock(Duration::from_millis(millis));
        self.draw();
    }

    fn tree(&mut self) -> TreeUpdate {
        self.0.update(|window, _| window.a11y_tree()).unwrap()
    }

    /// The node that a screen reader reads.
    fn focused(&mut self) -> Node {
        let tree = self.tree();
        let focused = tree.nodes.into_iter().find(|(id, _)| *id == tree.focus);
        focused.unwrap().1
    }

    /// What a screen reader is told by itself.
    fn told(&mut self) -> Vec<String> {
        let nodes = self.tree().nodes.into_iter();
        nodes
            .filter(|(_, node)| node.live() == Some(Live::Polite))
            .map(|(_, node)| node.value().unwrap().to_owned())
            .collect()
    }

    /// The nodes that a screen reader finds, each on a line with its role, its name or its text, and its
    /// description. A node's children are indented.
    fn outline(&mut self) -> String {
        let tree = self.tree();
        let nodes: HashMap<NodeId, &Node> =
            tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
        let mut lines = String::new();
        outline(tree.tree.as_ref().unwrap().root, 0, &nodes, &mut lines);
        lines
    }
}

fn outline(id: NodeId, depth: usize, nodes: &HashMap<NodeId, &Node>, lines: &mut String) {
    for child in nodes[&id].children() {
        let node = nodes[child];
        *lines += &format!("{}{:?}", "  ".repeat(depth), node.role());
        if let Some(text) = node.label().or(node.value()) {
            *lines += &format!(" {text:?}");
        }
        if let Some(value) = node.numeric_value() {
            *lines += &format!(" {value}");
        }
        if let Some(description) = node.description() {
            *lines += &format!(" ({description})");
        }
        *lines += "\n";
        outline(*child, depth + 1, nodes, lines);
    }
}

type Messages = Rc<RefCell<Vec<String>>>;

fn conversation(count: usize, cx: &mut TestAppContext) -> (Messages, Entity<MessageScrollerState>) {
    let messages = (1..=count).map(|n| format!("Message {n}")).collect();
    let state = cx.new(|cx| MessageScrollerState::new(count, cx));
    (Rc::new(RefCell::new(messages)), state)
}

fn talk(messages: &Messages, state: &Entity<MessageScrollerState>) -> MessageScroller {
    let texts = messages.clone();
    MessageScroller::new("talk", state.clone(), |index, _, _| {
        // Some messages are taller than the view.
        let height = if index % 7 == 3 { 700. } else { 40. };
        div()
            .h(px(height))
            .child(Button::new("reply").label("Reply"))
    })
    .accessibility_label("Talk with Ada")
    .item_text(move |index, _| texts.borrow()[index].clone())
}

/// Only the messages near the view are drawn, and a screen reader reads all of them.
#[sitka_gpui::test]
fn a_long_conversation_is_read_message_by_message(cx: &mut TestAppContext) {
    let (messages, state) = conversation(100, cx);
    let mut page = Page::open(cx, move |_, _| talk(&messages, &state).into_any_element());
    page.press("tab");
    for n in (1..=100).rev() {
        let message = page.focused();
        assert_eq!(message.role(), Role::Article);
        assert_eq!(message.label(), Some(&*format!("Message {n}")));
        assert_eq!(message.position_in_set(), Some(n));
        assert_eq!(message.size_of_set(), Some(100));
        page.press("up");
    }
    assert_eq!(page.focused().label(), Some("Message 1"), "it stays there");
    for (key, n) in [
        ("down", 2),
        ("pagedown", 12),
        ("end", 100),
        ("home", 1),
        ("pageup", 1),
    ] {
        page.press(key);
        assert_eq!(
            page.focused().label(),
            Some(&*format!("Message {n}")),
            "{key}"
        );
    }
}

/// A screen reader with a cursor of its own asks for each message that it gets to. GPUI draws the rows next
/// to the ones in sight for it.
#[sitka_gpui::test]
#[ignore = "GPUI's list draws only the rows in sight"]
fn the_view_follows_the_cursor_of_a_screen_reader(cx: &mut TestAppContext) {
    let (messages, state) = conversation(100, cx);
    let mut page = Page::open(cx, move |_, _| talk(&messages, &state).into_any_element());
    for n in (1..100).rev() {
        let name = format!("Message {n}");
        let tree = page.tree();
        let (id, node) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.label() == Some(&name))
            .unwrap_or_else(|| panic!("{name} is drawn"));
        assert!(node.supports_action(Action::ScrollIntoView));
        let request = ActionRequest {
            action: Action::ScrollIntoView,
            target_tree: TreeId::ROOT,
            target_node: *id,
            data: None,
        };
        page.0
            .update(|window, cx| window.simulate_a11y_action(request, cx));
        page.draw();
    }
}

/// A message that comes in doesn't take away the one that's being read, and neither do older ones.
#[sitka_gpui::test]
fn the_message_being_read_stays_while_others_come(cx: &mut TestAppContext) {
    let (messages, state) = conversation(5, cx);
    let mut page = Page::open(cx, {
        let (messages, state) = (messages.clone(), state.clone());
        move |_, _| talk(&messages, &state).into_any_element()
    });
    page.press("tab");
    assert_eq!(page.focused().label(), Some("Message 5"));
    messages.borrow_mut().push("Well,".into());
    state.update(&mut page.0, |state, cx| state.append(1, cx));
    page.draw();
    assert_eq!(page.focused().label(), Some("Message 5"));
    // The name of a message stays while its text comes in, or it would be said again with every word.
    page.press("down");
    assert_eq!(page.focused().label(), Some("Well,"));
    *messages.borrow_mut().last_mut().unwrap() = "Well, yes".into();
    state.update(&mut page.0, |state, cx| state.remeasure_items(5..6, cx));
    page.draw();
    assert_eq!(page.focused().label(), Some("Well,"));
    page.press("up");
    page.press("down");
    assert_eq!(page.focused().label(), Some("Well, yes"));
    *messages.borrow_mut().last_mut().unwrap() = "Message 6".into();
    page.press("up");
    page.press("up");
    assert_eq!(page.focused().label(), Some("Message 4"));
    messages
        .borrow_mut()
        .extend((7..=41).map(|n| format!("Message {n}")));
    state.update(&mut page.0, |state, cx| state.append(35, cx));
    page.draw();
    assert_eq!(page.focused().label(), Some("Message 4"));
    messages
        .borrow_mut()
        .splice(0..0, (0..30).map(|n| format!("Older {n}")));
    state.update(&mut page.0, |state, cx| state.prepend(30, cx));
    page.draw();
    assert_eq!(page.focused().label(), Some("Message 4"));
}

#[sitka_gpui::test]
fn a_new_message_is_said_once_its_text_stands_still(cx: &mut TestAppContext) {
    let (messages, state) = conversation(30, cx);
    let mut page = Page::open(cx, {
        let (messages, state) = (messages.clone(), state.clone());
        move |_, _| talk(&messages, &state).into_any_element()
    });
    page.wait(3000);
    assert!(page.told().is_empty());

    // Older messages aren't news.
    messages.borrow_mut().insert(0, "Older".into());
    state.update(&mut page.0, |state, cx| state.prepend(1, cx));
    page.wait(1100);
    assert!(page.told().is_empty());

    let grow = |page: &mut Page, text: &str| {
        messages.borrow_mut().last_mut().unwrap().push_str(text);
        state.update(&mut page.0, |state, cx| {
            let last = state.item_count() - 1;
            state.remeasure_items(last..last + 1, cx)
        });
        page.draw();
    };
    messages.borrow_mut().push("Well,".into());
    state.update(&mut page.0, |state, cx| state.append(1, cx));
    page.draw();
    for _ in 0..4 {
        page.wait(600);
        assert!(page.told().is_empty(), "the text still comes in");
        grow(&mut page, " word");
    }
    page.wait(1100);
    assert_eq!(page.told(), ["Well, word word word word"]);
    page.wait(1100);
    assert!(page.told().is_empty(), "what was said is gone");
    grow(&mut page, " more");
    page.wait(1100);
    assert_eq!(page.told(), ["more"]);
    page.wait(1100);

    // A message that isn't the last one is finished.
    messages.borrow_mut().push("Thanks".into());
    state.update(&mut page.0, |state, cx| state.append(1, cx));
    page.wait(1100);
    assert_eq!(page.told(), ["Thanks"]);
    page.wait(3000);
    assert!(page.told().is_empty());
}

#[sitka_gpui::test]
fn files_and_people_are_read(cx: &mut TestAppContext) {
    let mut page = Page::open(cx, |_, _| {
        let file = |id: &'static str, status| {
            Attachment::new()
                .id(id)
                .status(status)
                .media(AttachmentMedia::new().child(Icon::new(IconName::File)))
                .content(
                    AttachmentContent::new()
                        .title(AttachmentTitle::new(format!("{id}.pdf")))
                        .description(AttachmentDescription::new("PDF")),
                )
                .progress(42.)
                .on_click(|_, _, _| {})
                .on_retry(|_, _, _| {})
                .on_remove(|_, _, _| {})
        };
        let people = ["Ada", "Bo", "Cy", "Di"].map(|name| Avatar::new().name(name));
        div()
            .child(file("notes", AttachmentStatus::Failed))
            .child(file("agenda", AttachmentStatus::Uploading))
            .child(
                AvatarGroup::new()
                    .id("people")
                    .accessibility_label("In this conversation")
                    .children(people)
                    .ellipsis(),
            )
            .into_any_element()
    });
    assert_eq!(
        page.outline(),
        r#"Button "notes.pdf"
Label "notes.pdf"
Label "PDF"
Button "Retry" (notes.pdf)
Button "Remove" (notes.pdf)
Button "agenda.pdf"
ProgressIndicator "agenda.pdf" 42
Label "agenda.pdf"
Label "PDF · 42%"
Button "Remove" (agenda.pdf)
Group "In this conversation"
  Image "Ada"
  Image "Bo"
  Image "Cy"
  Image "1 more"
"#
    );
}

/// A marker that reports something says it when it changes.
#[sitka_gpui::test]
fn a_status_is_said(cx: &mut TestAppContext) {
    let step = Rc::new(RefCell::new("Thinking"));
    let mut page = Page::open(cx, {
        let step = step.clone();
        move |_, _| {
            div()
                .child(Marker::new().child("Today"))
                .child(
                    Marker::new()
                        .id("step")
                        .role(Role::Status)
                        .loading(true)
                        .content(MarkerContent::new().text(*step.borrow()))
                        .child("for 4 s"),
                )
                .into_any_element()
        }
    });
    assert_eq!(page.told(), ["Thinking for 4 s"]);
    *step.borrow_mut() = "Reading";
    page.draw();
    assert_eq!(page.told(), ["Reading for 4 s"]);
}

#[sitka_gpui::test]
fn a_copy_is_said(cx: &mut TestAppContext) {
    let mut page = Page::open(cx, |_, _| {
        Clipboard::new("copy").value("Hello").into_any_element()
    });
    for _ in 0..2 {
        page.press("tab");
        assert!(page.told().is_empty());
        page.press("enter");
        assert_eq!(page.told(), ["Copied"]);
        page.wait(2000);
    }
}

#[sitka_gpui::test]
fn an_image_viewer_says_which_image_it_shows(cx: &mut TestAppContext) {
    let mut page = Page::open(cx, |_, _| div().into_any_element());
    page.0.update(|window, cx| {
        let items =
            ["harbor.png", "boat.png"].map(|name| ImageViewerItem::new(name).with_caption(name));
        window.open_image_viewer(items, 0, cx);
    });
    page.draw();
    assert_eq!(page.told(), ["harbor.png, Image 1 of 2"]);
    page.press("right");
    assert_eq!(page.told(), ["boat.png, Image 2 of 2"]);
}

/// A screen reader says that a dialog came up, and reads what it says.
#[sitka_gpui::test]
fn a_dialog_is_a_dialog(cx: &mut TestAppContext) {
    let mut page = Page::open(cx, |_, _| div().into_any_element());
    page.0.update(|window, cx| {
        window.open_alert_dialog(cx, |alert, _, _| {
            alert
                .title("Delete the folder?")
                .description("It has 12 files.")
        });
    });
    page.wait(1000);
    let outline = page.outline();
    let dialog = "AlertDialog \"Delete the folder?\"";
    assert!(outline.contains(dialog), "{outline}");
    assert!(
        outline.contains("  Label \"It has 12 files.\""),
        "{outline}"
    );
}

/// What a closed section hides isn't read.
#[sitka_gpui::test]
fn a_closed_section_is_silent(cx: &mut TestAppContext) {
    let mut page = Page::open(cx, |_, _| {
        Accordion::new("sections")
            .item(|item| item.title("Name").open(true).child("Ada"))
            .item(|item| item.title("Address").child("Main Street"))
            .into_any_element()
    });
    page.wait(1000);
    let outline = page.outline();
    assert!(outline.contains("\"Ada\""), "{outline}");
    assert!(!outline.contains("Main Street"), "{outline}");
}
