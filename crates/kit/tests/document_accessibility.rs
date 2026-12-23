//! What a screen reader gets of a document. The tests read the tree that GPUI hands to the system.

mod common;

use std::collections::HashMap;

use sitka_gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, IntoElement, Render, Role,
    TestAppContext, VisualTestContext, Window,
    accesskit::{Action, ActionRequest, Node, NodeId, TreeId},
    component::{
        button::Button,
        text::{
            MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView, TextViewState,
            markdown_ast,
        },
    },
    div,
    prelude::*,
    px, size,
};

struct Document {
    text: Entity<TextViewState>,
    scrolls: bool,
}

impl Render for Document {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text = TextView::new(&self.text)
            .plugin(Mentions)
            .scrollable(self.scrolls);
        div().size_full().p_4().child(text)
    }
}

/// Draws `mention:ada` links in a way of its own, and `button:ada` ones as a button.
struct Mentions;

impl MarkdownPlugin for Mentions {
    fn name(&self) -> &str {
        "mention"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        _: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Link(link) = node else {
            return None;
        };
        let (kind, name) = link.url.split_once(':')?;
        matches!(kind, "mention" | "button").then(|| {
            MarkdownNode::new("mention", kind == "button")
                .text(format!("@{name}"))
                .accessibility_label(format!("Mention of {name}"))
        })
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, _: &mut App) -> impl IntoElement {
        let is_button = node.data::<bool>() == Some(&true);
        div()
            .id("mention")
            .when(is_button, |this| this.role(Role::Button).aria_label("Open"))
            .child(node.as_text().to_string())
    }
}

struct Page {
    document: Entity<Document>,
    cx: VisualTestContext,
}

impl Page {
    fn open(
        state: impl FnOnce(&mut Context<TextViewState>) -> TextViewState,
        cx: &mut TestAppContext,
    ) -> Self {
        cx.update(sitka_gpui::init);
        let (window, document) =
            common::open_window(cx, Some(size(px(400.), px(300.))), |_, cx| {
                cx.new(|cx| Document {
                    text: cx.new(state),
                    scrolls: false,
                })
            });
        let window: AnyWindowHandle = window.into();
        let mut cx = VisualTestContext::from_window(window, cx);
        cx.update(|window, _| window.simulate_a11y_activation());
        let mut page = Self { document, cx };
        page.draw();
        page
    }

    fn markdown(text: &str, cx: &mut TestAppContext) -> Self {
        Self::open(|cx| TextViewState::markdown(text, cx), cx)
    }

    fn draw(&mut self) {
        draw(&mut self.cx);
    }

    fn tree(&mut self) -> String {
        tree(&mut self.cx)
    }

    fn click(&mut self, label: &str) {
        let update = self.cx.update(|window, _| window.a11y_tree()).unwrap();
        let (id, _) = update
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::Link && node.label() == Some(label))
            .unwrap_or_else(|| panic!("no link {label}"));
        self.act(*id, Action::Click);
    }

    fn act(&mut self, id: NodeId, action: Action) {
        let request = ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: None,
        };
        self.cx
            .update(|window, cx| window.simulate_a11y_action(request, cx));
        self.draw();
    }
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx)
        });
    }
}

/// The nodes that a screen reader finds, each on a line with its role, its name or its text in quotes, and
/// what else it tells. A node's children are indented.
fn tree(cx: &mut VisualTestContext) -> String {
    let update = cx.update(|window, _| window.a11y_tree()).unwrap();
    let nodes: HashMap<NodeId, &Node> = update.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let root = update.tree.as_ref().unwrap().root;
    let mut lines = String::new();
    write_children(root, 0, &nodes, &mut lines);
    lines
}

fn write_children(id: NodeId, depth: usize, nodes: &HashMap<NodeId, &Node>, lines: &mut String) {
    for child in nodes[&id].children() {
        let node = nodes[child];
        // Screen readers pass over these and get their children.
        if node.role() == Role::GenericContainer {
            write_children(*child, depth, nodes, lines);
            continue;
        }
        *lines += &"  ".repeat(depth);
        *lines += &format!("{:?}", node.role());
        if let Some(text) = node.label().or(node.value()) {
            *lines += &format!(" {text:?}");
        }
        if let Some(level) = node.level() {
            *lines += &format!(" {level}");
        }
        if let (Some(position), Some(count)) = (node.position_in_set(), node.size_of_set()) {
            *lines += &format!(" {position}/{count}");
        }
        if let Some(toggled) = node.toggled() {
            *lines += &format!(" {toggled:?}");
        }
        if let Some(url) = node.url() {
            *lines += &format!(" to {url}");
        }
        if let Some(description) = node.description() {
            *lines += &format!(" ({description})");
        }
        *lines += "\n";
        write_children(*child, depth + 1, nodes, lines);
    }
}

#[sitka_gpui::test]
fn a_document_is_read_in_its_order(cx: &mut TestAppContext) {
    let mut page = Page::markdown(
        "# Notes for *2.0*\n\n\
         Read the [whole **list**](https://example.com/list) and <https://example.com>.\n\n\
         > Quoted\n\n\
         3. Three\n4. Four\n   - Nested\n\n\
         - [x] Done\n- [ ] Open\n\n\
         ```rust\nlet x = 1;\n```\n\n\
         | Name | Size |\n| - | - |\n| a | [1](https://example.com/1) |",
        cx,
    );
    assert_eq!(
        page.tree(),
        r#"Heading "Notes for 2.0" 1
Paragraph
  Label "Read the "
  Link "whole list" to https://example.com/list (example.com/list)
  Label " and "
  Link "https://example.com" to https://example.com
  Label "."
Blockquote
  Label "Quoted"
List
  ListItem 1/2
    Label "3."
    Label "Three"
  ListItem 2/2
    Label "4."
    Label "Four"
    List
      ListItem 1/1
        Label "Nested"
List
  ListItem 1/2
    CheckBox True
    Label "Done"
  ListItem 2/2
    CheckBox False
    Label "Open"
Code
  Label "let x = 1;"
Table
  Row
    ColumnHeader
      Label "Name"
    ColumnHeader
      Label "Size"
  Row
    Cell
      Label "a"
    Cell
      Paragraph
        Link "1" to https://example.com/1 (example.com/1)
"#
    );
}

/// Code and images break a paragraph into pieces on the screen, and it's still one paragraph.
#[sitka_gpui::test]
fn a_paragraph_in_pieces_is_read_as_one(cx: &mut TestAppContext) {
    let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
    let mut page = Page::markdown(
        &format!(
            "Run `make` in [the `src` folder](https://example.com/src), ![a chart]({png}) and \
             [![logo]({png})](https://example.com/) or ![Photo](https://example.com/photo.png)"
        ),
        cx,
    );
    assert_eq!(
        page.tree(),
        r#"Paragraph
  Label "Run make in "
  Link "the src folder" to https://example.com/src (example.com/src)
  Label ", "
  Image "a chart"
  Label " and "
  Link "logo" to https://example.com/ (example.com)
  Label " or "
  Link "Photo" to https://example.com/photo.png (example.com/photo.png)
"#
    );
}

/// A plugin's object is read where it stands. It has its name, unless it tells about itself.
#[sitka_gpui::test]
fn a_plugin_object_is_read_in_its_place(cx: &mut TestAppContext) {
    let mut page = Page::markdown(
        "Ask [a](mention:ada) or [b](button:bo), then **[c](mention:cy)**",
        cx,
    );
    assert_eq!(
        page.tree(),
        r#"Paragraph
  Label "Ask "
  Label "Mention of ada"
  Label " or "
  Button "Open"
  Label ", then "
  Label "Mention of cy"
"#
    );
    let mut page = Page::markdown("# Release by [a](mention:ada) today", cx);
    assert!(
        page.tree()
            .starts_with(r#"Heading "Release by Mention of ada today" 1"#)
    );
}

/// An image splits the link around it, and each part has its own text.
#[sitka_gpui::test]
fn a_link_around_an_image_is_read_once(cx: &mut TestAppContext) {
    let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
    let mut page = Page::markdown(
        &format!("[New ![picture]({png}) notes](https://example.com/n) and ![]({png} \"Sales\")"),
        cx,
    );
    assert_eq!(
        page.tree(),
        r#"Paragraph
  Link "New " to https://example.com/n (example.com/n)
  Link "picture" to https://example.com/n (example.com/n)
  Link " notes" to https://example.com/n (example.com/n)
  Label " and "
  Image "Sales"
"#
    );
}

/// Only the blocks in view are drawn, so a screen reader scrolls to the others.
#[sitka_gpui::test]
fn a_screen_reader_scrolls_a_long_document(cx: &mut TestAppContext) {
    let text: String = (0..200).map(|n| format!("Paragraph {n}\n\n")).collect();
    let mut page = Page::markdown(&text, cx);
    page.document
        .update(&mut page.cx, |document, _| document.scrolls = true);
    page.draw();
    let scroll = |page: &mut Page, action: Option<Action>| {
        let update = page.cx.update(|window, _| window.a11y_tree()).unwrap();
        let view = |(_, node): &&(NodeId, Node)| node.role() == Role::ScrollView;
        let (id, node) = update.nodes.iter().find(view).unwrap();
        let offset = (node.scroll_y().unwrap(), node.scroll_y_max().unwrap());
        if let Some(action) = action {
            assert!(node.supports_action(action));
            page.act(*id, action);
        }
        offset
    };
    assert!(page.tree().contains("Paragraph 0"));
    let (top, max) = scroll(&mut page, Some(Action::ScrollDown));
    assert!(top == 0. && max > 1_000., "{top} {max}");
    assert!(!page.tree().contains("\"Paragraph 0\""));
    let (down, _) = scroll(&mut page, Some(Action::ScrollUp));
    assert!(down > 200. && down < 300., "{down}");
    assert_eq!(scroll(&mut page, None).0, 0.);
    assert!(page.tree().contains("Paragraph 0"));
}

/// The HTML parser knows no positions in the source, which tell the parts of a Markdown document apart.
#[sitka_gpui::test]
fn an_html_document_is_read_too(cx: &mut TestAppContext) {
    let html = "<h2>Notes</h2><p>One</p><p>Two <a href=\"https://example.com/\">more</a></p>\
                <blockquote><p>Three</p><p>Four</p></blockquote><ul><li><p>Five</p><p>Six</p></li></ul>";
    let mut page = Page::open(|cx| TextViewState::html(html, cx), cx);
    assert_eq!(
        page.tree(),
        r#"Heading "Notes" 2
Label "One"
Paragraph
  Label "Two "
  Link "more" to https://example.com/ (example.com)
Blockquote
  Label "Three"
  Label "Four"
List
  ListItem 1/1
    Label "Five"
    Label "Six"
"#
    );
}

#[sitka_gpui::test]
fn a_screen_reader_opens_a_link(cx: &mut TestAppContext) {
    let mut page = Page::markdown(
        "[Notes](https://example.com/notes), `code` and [a file](file:///tmp/notes.txt)",
        cx,
    );
    page.click("a file");
    assert_eq!(page.cx.opened_url(), None);
    page.click("Notes");
    assert_eq!(
        page.cx.opened_url().as_deref(),
        Some("https://example.com/notes")
    );
}

/// The nodes keep their identity while a reply is written, so a screen reader doesn't lose its place.
#[sitka_gpui::test]
fn a_growing_document_keeps_its_nodes(cx: &mut TestAppContext) {
    let mut page = Page::markdown("First [link](https://example.com/1).\n\nSecond", cx);
    let ids = |page: &mut Page| {
        let update = page.cx.update(|window, _| window.a11y_tree()).unwrap();
        let mut ids: Vec<_> = update.nodes.iter().map(|(id, _)| *id).collect();
        ids.sort_by_key(|id| id.0);
        ids
    };
    let before = ids(&mut page);
    let text = page
        .document
        .read_with(&page.cx, |document, _| document.text.clone());
    text.update(&mut page.cx, |text, cx| text.push_str(" one\n\nThird", cx));
    page.draw();
    let after = ids(&mut page);
    assert!(
        before.iter().all(|id| after.contains(id)),
        "{before:?} {after:?}"
    );
    assert_eq!(after.len(), before.len() + 1);
}

/// A link's bounds are those of its text, on every line that it takes.
#[sitka_gpui::test]
fn a_link_says_where_it_is(cx: &mut TestAppContext) {
    for markdown in [
        "A [link](https://example.com/) here",
        "A [link](https://example.com/) `here`",
    ] {
        let mut page = Page::markdown(markdown, cx);
        let update = page.cx.update(|window, _| window.a11y_tree()).unwrap();
        let bounds = |role| {
            let node = update.nodes.iter().find(|(_, node)| node.role() == role);
            node.unwrap().1.bounds().unwrap()
        };
        let (link, paragraph) = (bounds(Role::Link), bounds(Role::Paragraph));
        assert!(
            paragraph.x0 + 5. < link.x0 && link.x1 < paragraph.x1 - 5.,
            "{link:?} {paragraph:?}"
        );
        assert!(
            link.x1 - link.x0 > 10. && link.y1 - link.y0 > 10.,
            "{link:?}"
        );
        assert!(
            paragraph.y0 <= link.y0 && link.y1 <= paragraph.y1 + 1.,
            "{link:?} {paragraph:?}"
        );
    }
}

struct Plain;

impl Render for Plain {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .child("12 files")
            .child(Button::new("save").label("Save"))
            .child(div().aria_reads_text(false).child("Drawing"))
    }
}

/// An application's own text is read where it stands, and the name of a button once.
#[sitka_gpui::test]
fn plain_text_is_read(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (window, _) = common::open_window(cx, None, |_, cx| cx.new(|_| Plain));
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, _| window.simulate_a11y_activation());
    draw(&mut cx);
    assert_eq!(tree(&mut cx), "Label \"12 files\"\nButton \"Save\"\n");
}
