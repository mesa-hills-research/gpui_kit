//! Limits how deep a document nests. Reading, drawing, and dropping one all go down its levels one by
//! one, and a document can have as many as it has characters. What's deeper than the
//! limit moves up to it, so its text still shows.

use std::{borrow::Cow, ops::Range, rc::Rc};

use html5ever::tendril::StrTendril;
use markdown::mdast;
use markup5ever_rcdom::{Node as DomNode, NodeData};

use super::markdown::{inline_html_mark, inline_html_tag};

/// The most levels of quotes, lists, and list items in Markdown, and of emphasis and links in a line of it.
/// A list takes two, one for itself and one for its item.
const MARKDOWN_LEVELS: usize = 24;

/// The most levels of elements in HTML. An element that only wraps another one counts for nothing.
const HTML_LEVELS: usize = 32;

/// Elements without a look of their own. The first ones are blocks.
const WRAPPERS: [&str; 16] = [
    "address", "article", "aside", "center", "details", "dialog", "div", "fieldset", "figure",
    "footer", "form", "header", "main", "nav", "section", "span",
];

/// The most quotes and list items that one line may open. Parsing a line takes time with the square of
/// their number.
const MARKERS: usize = 100;

/// The most runs of `*`, `_`, and `~` in one paragraph, for the same reason.
const EMPHASES: usize = 2_000;

/// What opens an HTML comment and its like, and what closes it. An open one that isn't closed is text, and
/// Markdown looks for the end from each of them again.
const COMMENTS: [(&str, &str); 4] = [
    ("<!--", "-->"),
    ("<?", "?>"),
    ("<![CDATA[", "]]>"),
    ("<!", ">"),
];

/// The source of a Markdown document, in which what Markdown would take too long to read has stand-ins, so
/// it's text. Each is as long as what it stands for, so every place in the source stays where it was.
pub(super) struct LimitedSource<'a> {
    pub(super) text: Cow<'a, str>,
    /// The stand-ins, each with what it stands for.
    stand_ins: Vec<(char, char)>,
}

impl<'a> LimitedSource<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        let mut limited = Vec::new();
        extra_markers(source, &mut limited);
        mismatched_items(source, &mut limited);
        for paragraph in paragraphs(source) {
            extra_emphases(source, paragraph.clone(), &mut limited);
            open_comments(source, paragraph, &mut limited);
        }
        if limited.is_empty() {
            return Self {
                text: Cow::Borrowed(source),
                stand_ins: Vec::new(),
            };
        }

        // Control characters that the source doesn't have. One that has them all gets spaces, which stay.
        let mut free = (1u8..=8)
            .chain(14..=31)
            .filter(|byte| !source.as_bytes().contains(byte));
        let mut stand_ins = Vec::new();
        let mut bytes = source.as_bytes().to_vec();
        for at in limited {
            let original = source.as_bytes()[at] as char;
            let known = stand_ins.iter().find(|(_, other)| *other == original);
            let stand_in = match known {
                Some((stand_in, _)) => *stand_in,
                None => {
                    let stand_in = free.next().map_or(' ', char::from);
                    stand_ins.push((stand_in, original));
                    stand_in
                }
            };
            bytes[at] = stand_in as u8;
        }
        stand_ins.retain(|(stand_in, _)| *stand_in != ' ');
        Self {
            // Each byte that changed was a character by itself, and it's another one now.
            text: String::from_utf8(bytes).map_or(Cow::Borrowed(source), Cow::Owned),
            stand_ins,
        }
    }

    /// Puts back what the stand-ins in the parsed document stand for.
    pub(super) fn restore(&self, root: &mut mdast::Node) {
        if self.stand_ins.is_empty() {
            return;
        }
        let mut open = vec![root];
        while let Some(node) = open.pop() {
            for text in texts_of(node) {
                if text.contains(|c| self.stand_ins.iter().any(|(stand_in, _)| *stand_in == c)) {
                    *text = text.chars().map(|c| self.original(c)).collect();
                }
            }
            open.extend(node.children_mut().into_iter().flatten());
        }
    }

    fn original(&self, c: char) -> char {
        let known = self.stand_ins.iter().find(|(stand_in, _)| *stand_in == c);
        known.map_or(c, |(_, original)| *original)
    }
}

/// The strings in `node` that a reader gets to see or that name a place.
fn texts_of(node: &mut mdast::Node) -> Vec<&mut String> {
    use mdast::Node;

    match node {
        Node::Text(node) => vec![&mut node.value],
        Node::InlineCode(node) => vec![&mut node.value],
        Node::InlineMath(node) => vec![&mut node.value],
        Node::Html(node) => vec![&mut node.value],
        Node::Math(node) => vec![&mut node.value],
        Node::Code(node) => {
            let info = node.lang.iter_mut().chain(&mut node.meta);
            [&mut node.value].into_iter().chain(info).collect()
        }
        Node::Link(node) => [&mut node.url].into_iter().chain(&mut node.title).collect(),
        Node::Image(node) => [&mut node.alt, &mut node.url]
            .into_iter()
            .chain(&mut node.title)
            .collect(),
        Node::ImageReference(node) => [&mut node.alt, &mut node.identifier]
            .into_iter()
            .chain(&mut node.label)
            .collect(),
        Node::LinkReference(node) => [&mut node.identifier]
            .into_iter()
            .chain(&mut node.label)
            .collect(),
        Node::FootnoteReference(node) => [&mut node.identifier]
            .into_iter()
            .chain(&mut node.label)
            .collect(),
        Node::FootnoteDefinition(node) => [&mut node.identifier]
            .into_iter()
            .chain(&mut node.label)
            .collect(),
        Node::Definition(node) => [&mut node.url, &mut node.identifier]
            .into_iter()
            .chain(&mut node.title)
            .chain(&mut node.label)
            .collect(),
        _ => Vec::new(),
    }
}

/// Adds the first characters of the markers of quotes and list items in a line after the first hundred.
fn extra_markers(source: &str, limited: &mut Vec<usize>) {
    let mut line_start = 0;
    for line in lines(source) {
        let bytes = line.as_bytes();
        let (mut at, mut count) = (0, 0);
        loop {
            at += spaces(&bytes[at..]);
            let Some(marker) = marker_len(&bytes[at..]) else {
                break;
            };
            count += 1;
            if count > MARKERS {
                // A number is a marker by what comes after it.
                let digits = bytes[at..]
                    .iter()
                    .take_while(|byte| byte.is_ascii_digit())
                    .count();
                limited.push(line_start + at + digits);
            }
            at += marker;
        }
        line_start += line.len();
    }
}

/// Adds the marker of an item right after an item of the other kind of list that begins an open block of code,
/// math, or HTML, as in "- ```" and then "2. b". The parser reads no such list, and a reply that's still written can
/// have that for a moment.
fn mismatched_items(source: &str, limited: &mut Vec<usize>) {
    /// Whether `content` begins a block that goes on in the next line. One that ends in its own line, such as
    /// "$$x$$", doesn't.
    fn is_open(content: &str) -> bool {
        for fence in ['`', '$'] {
            let rest = content.trim_start_matches(fence);
            if content.len() - rest.len() >= if fence == '`' { 3 } else { 2 } {
                return !rest.contains(fence);
            }
        }
        if content.starts_with("<![CDATA[") {
            return !content.contains("]]>");
        }
        if let Some(rest) = content.strip_prefix("<!") {
            // "<!-->" is a comment too.
            let is_comment = rest.starts_with("--");
            let is_declaration = rest.starts_with(|c: char| c.is_ascii_alphabetic());
            return is_comment && !rest.contains("-->") || is_declaration && !rest.contains('>');
        }
        let is_instruction = content.starts_with("<?") && !content[1..].contains("?>");
        content.starts_with("~~~") || is_instruction
    }

    /// The place of the marker's sign in `line`, whether it has a number, and what comes after it.
    fn item(line: &str) -> Option<(usize, bool, &str)> {
        let content = line.trim_start_matches([' ', '\t']);
        if matches!(content.as_bytes().first()?, b'>' | b'[') {
            return None;
        }
        // An empty item has nothing after its marker.
        let marker = marker_len(content.as_bytes()).or_else(|| {
            let marker = content.trim_end();
            marker_len(format!("{marker} ").as_bytes()).filter(|len| *len == marker.len())
        })?;
        let sign = line.len() - content.len() + marker - 1;
        Some((sign, marker > 1, content[marker..].trim_start()))
    }

    let mut opened = None;
    let mut at = 0;
    for line in lines(source) {
        let item = item(line);
        if let (Some(opened), Some((sign, has_number, _))) = (opened, item)
            && opened != has_number
        {
            limited.push(at + sign);
        }
        opened = item.and_then(|(_, has_number, mut content)| {
            // An item can be the only thing in another one.
            while let Some(marker) = marker_len(content.as_bytes()) {
                content = content[marker..].trim_start();
            }
            is_open(content).then_some(has_number)
        });
        at += line.len();
    }
}

fn spaces(line: &[u8]) -> usize {
    let is_space = |byte: &&u8| matches!(byte, b' ' | b'\t');
    line.iter().take_while(is_space).count()
}

/// The lines of `source` with their ends.
fn lines(source: &str) -> impl DoubleEndedIterator<Item = &str> {
    source.split_inclusive('\n').flat_map(|line| {
        // A carriage return ends a line too, unless it belongs to the line feed.
        let end = line.len() - usize::from(line.ends_with("\r\n")) * 2;
        let (text, end) = line.split_at(end);
        let last = text.rfind('\r').map_or(0, |at| at + 1);
        let (others, last_text) = text.split_at(last);
        let last = &line[others.len()..others.len() + last_text.len() + end.len()];
        others
            .split_inclusive('\r')
            .chain((!last.is_empty()).then_some(last))
    })
}

/// The parts of `source` that no paragraph goes beyond. A part can be several paragraphs, such as the cells of
/// a table.
fn paragraphs(source: &str) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    let (mut start, mut at) = (0, 0);
    let mut blocks = Blocks::default();
    for line in lines(source) {
        if blocks.begin(line) {
            parts.push(start..at);
            start = at;
        }
        at += line.len();
    }
    parts.push(start..at);
    parts.retain(|part| !part.is_empty());
    parts
}

/// Tells which lines begin a block, reading them one after the other.
struct Blocks {
    /// The items of lists that a line can go on with, the outer ones first.
    items: Vec<Item>,
    /// Whether the line before was empty, so there's no paragraph to go on with.
    is_after_nothing: bool,
}

impl Default for Blocks {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            is_after_nothing: true,
        }
    }
}

struct Item {
    /// Where its text begins. What's in the item is indented as far.
    column: usize,
    has_number: bool,
}

impl Blocks {
    /// Whether it's sure that `line` doesn't go on with the paragraph before it.
    fn begin(&mut self, line: &str) -> bool {
        let line = without_quotes(line);
        let content = line.trim_start();
        let is_after_nothing = std::mem::replace(&mut self.is_after_nothing, content.is_empty());
        if content.is_empty() {
            return true;
        }
        let indent = columns(&line[..line.len() - content.len()]);
        let marker = match content.as_bytes()[0] {
            b'[' => None,
            _ => marker_len(content.as_bytes()),
        };
        // The items that this line isn't in.
        let left = self.items.partition_point(|item| item.column <= indent);
        let is_beside_number = self.items.get(left).is_some_and(|item| item.has_number);
        let begins_item = marker.is_some_and(|marker| {
            let is_empty = content[marker..].trim().is_empty();
            // Right after a paragraph, only the number one begins a list.
            let is_free = marker == 1 || content[..marker - 1] == *"1";
            !is_empty && (is_free || is_after_nothing || is_beside_number)
        });
        let begins = begins_item || begins_other(content);
        if !begins && !is_after_nothing {
            return false;
        }
        self.items.truncate(left);
        let outer = self.items.last().map_or(0, |item| item.column);
        if indent > outer + 3 {
            // It's text of the paragraph, or code after an empty line.
            return is_after_nothing;
        }
        if let Some(marker) = marker.filter(|_| begins_item) {
            let text = content[marker..].trim_start();
            let space = columns(&content[marker..content.len() - text.len()]);
            self.items.push(Item {
                // With more space, the text is code, which begins behind one.
                column: indent + marker + if space > 4 { 1 } else { space },
                has_number: marker > 1,
            });
        }
        true
    }
}

/// Whether a line with `content` begins a heading, a rule, or a block of code, or ends one.
fn begins_other(content: &str) -> bool {
    let title = content.trim_start_matches('#');
    let is_heading = (1..=6).contains(&(content.len() - title.len())) && title.starts_with(' ');
    is_heading || content.starts_with("```") || content.starts_with("~~~") || is_rule(content)
}

/// Whether `content` is three or more of one mark, such as `***`.
fn is_rule(content: &str) -> bool {
    let mut marks = content.chars().filter(|c| !c.is_whitespace());
    let mark = marks.next();
    matches!(mark, Some('*' | '-' | '_'))
        && marks.clone().count() >= 2
        && marks.all(|c| Some(c) == mark)
}

/// How many columns `space` takes. A tab goes on to the next multiple of four.
fn columns(space: &str) -> usize {
    space.chars().fold(0, |column, c| match c {
        '\t' => (column / 4 + 1) * 4,
        _ => column + 1,
    })
}

fn without_quotes(line: &str) -> &str {
    let mut line = line.trim_end();
    while let Some(quoted) = line.trim_start().strip_prefix('>') {
        line = quoted.strip_prefix(' ').unwrap_or(quoted);
    }
    line
}

/// Adds the runs of `*`, `_`, and `~` in `paragraph` after the first ones. In a table, each line counts by
/// itself.
fn extra_emphases(source: &str, paragraph: Range<usize>, limited: &mut Vec<usize>) {
    let text = &source[paragraph.clone()];
    let bytes = text.as_bytes();
    let rows = table_rows(text);
    let is_mark = |byte: &u8| matches!(byte, b'*' | b'_' | b'~');
    let (mut count, mut at) = (0, 0);
    // The marks of a rule and of a block of code are no emphasis.
    let first = lines(text).next().map_or("", without_quotes).trim();
    if is_rule(first) || first.starts_with("~~~") {
        at = lines(text).next().map_or(0, str::len);
    }
    while at < bytes.len() {
        if matches!(bytes[at], b'\n' | b'\r') && rows.is_some_and(|rows| at >= rows) {
            count = 0;
        }
        if !is_mark(&bytes[at]) {
            at += 1;
            continue;
        }
        let mark = bytes[at];
        let len = bytes[at..].iter().take_while(|byte| **byte == mark).count();
        // Between two letters, `_` is one of them.
        let is_word = |byte: Option<&u8>| byte.is_some_and(|byte| byte.is_ascii_alphanumeric());
        let before = at.checked_sub(1).and_then(|before| bytes.get(before));
        if mark != b'_' || !is_word(before) || !is_word(bytes.get(at + len)) {
            count += 1;
            if count > EMPHASES {
                limited.extend((at..at + len).map(|at| paragraph.start + at));
            }
        }
        at += len;
    }
}

/// Where the rows of a table begin in `paragraph`, behind its header. The line under a header has as many cells
/// as the header.
fn table_rows(paragraph: &str) -> Option<usize> {
    let mut header = 0;
    let mut at = 0;
    for line in lines(paragraph) {
        at += line.len();
        let is_delimiter = line.contains('-')
            && line.contains('|')
            && line.bytes().all(|byte| {
                matches!(byte, b'|' | b'-' | b':' | b'>') || byte.is_ascii_whitespace()
            });
        let cells = cells(line);
        if is_delimiter && cells == header {
            return Some(at);
        }
        header = cells;
    }
    None
}

fn cells(row: &str) -> usize {
    let row = without_quotes(row).trim();
    let row = row.strip_prefix('|').unwrap_or(row);
    let mut is_escaped = false;
    let mut cells = 1;
    let mut is_empty = true;
    for byte in row.bytes() {
        let is_end = byte == b'|' && !is_escaped;
        cells += usize::from(is_end);
        is_empty = is_end;
        is_escaped = byte == b'\\' && !is_escaped;
    }
    // The last one ended with the row.
    cells - usize::from(is_empty && cells > 1)
}

/// Adds the `<` of the comments in `paragraph` that aren't closed in it. One that begins a line is a block, and
/// that goes on to the end of the document.
fn open_comments(source: &str, paragraph: Range<usize>, limited: &mut Vec<usize>) {
    let text = &source[paragraph.clone()];
    if !text.contains("<!") && !text.contains("<?") {
        return;
    }
    // The last places where each kind ends. From behind, a line that may begin a block forgets them.
    let mut ends = [None; COMMENTS.len()];
    let mut found = Vec::new();
    let mut line_end = text.len();
    for line in lines(text).rev() {
        let line_start = line_end - line.len();
        for (end, (_, pattern)) in ends.iter_mut().zip(COMMENTS) {
            *end = end.or(line.rfind(pattern).map(|at| line_start + at));
        }
        let mut block = spaces(line.as_bytes());
        while let Some(marker) = marker_len(&line.as_bytes()[block..]) {
            block += marker;
            block += spaces(&line.as_bytes()[block..]);
        }
        for (at, _) in line.match_indices('<') {
            let kind = COMMENTS
                .iter()
                .position(|(start, _)| line[at..].starts_with(start));
            if let Some(kind) = kind
                && at > block
                && ends[kind].is_none_or(|end| end < line_start + at)
            {
                found.push(paragraph.start + line_start + at);
            }
        }
        let begins = line.trim_start().bytes().next();
        let may_begin_a_block = begins.is_none_or(|byte| byte.is_ascii_punctuation())
            || marker_len(line.trim_start().as_bytes()).is_some()
            || line.contains('|');
        if may_begin_a_block {
            ends = [None; COMMENTS.len()];
        }
        line_end = line_start;
    }
    limited.extend(found);
}

/// How long the marker is that `line` begins with.
fn marker_len(line: &[u8]) -> Option<usize> {
    let marker = match line.first()? {
        b'>' => return Some(1),
        b'-' | b'+' | b'*' => 1,
        // A footnote, whose text can begin with more of them.
        b'[' if line.get(1) == Some(&b'^') => {
            let end = line.iter().position(|byte| *byte == b']')?;
            return (line.get(end + 1) == Some(&b':')).then_some(end + 2);
        }
        _ => {
            let digits = line.iter().take_while(|byte| byte.is_ascii_digit()).count();
            let is_marker =
                (1..10).contains(&digits) && matches!(line.get(digits), Some(b'.' | b')'));
            is_marker.then_some(digits + 1)?
        }
    };
    matches!(line.get(marker), Some(b' ' | b'\t')).then_some(marker)
}

/// Moves up what's nested too deep in a Markdown document.
pub(super) fn limit_markdown(root: &mut mdast::Node) {
    let mut open = vec![(root, 0)];
    while let Some((node, depth)) = open.pop() {
        // Blocks don't nest in these, so the levels inside a line count from here.
        let depth = if matches!(
            node,
            mdast::Node::Paragraph(_) | mdast::Node::Heading(_) | mdast::Node::TableCell(_)
        ) {
            0
        } else {
            depth + 1
        };
        // A list and a table need their own items, which are cut in turn.
        let is_cut = depth >= MARKDOWN_LEVELS
            && !matches!(
                node,
                mdast::Node::List(_) | mdast::Node::Table(_) | mdast::Node::TableRow(_)
            );
        let Some(children) = node.children_mut() else {
            continue;
        };
        if is_cut {
            *children = markdown_leaves(std::mem::take(children));
        }
        limit_inline_tags(children);
        open.extend(children.iter_mut().map(|child| (child, depth)));
    }
}

/// Leaves out the tags such as `<b>` that nest too deep. In Markdown, each tag in a line is a node of its
/// own beside the text, and a pair of them is a level.
fn limit_inline_tags(nodes: &mut Vec<mdast::Node>) {
    let mut depth = 0;
    nodes.retain(|node| match inline_html_tag(node) {
        Some((is_closing, name)) if inline_html_mark(&name).is_some() => {
            if !is_closing {
                depth += 1;
            }
            let is_kept = depth <= MARKDOWN_LEVELS;
            if is_closing {
                depth = depth.saturating_sub(1);
            }
            is_kept
        }
        _ => true,
    });
}

/// What `nodes` hold apart from the levels around it, in order. It takes the levels apart one by one,
/// because dropping a deep one would go down it too.
fn markdown_leaves(mut nodes: Vec<mdast::Node>) -> Vec<mdast::Node> {
    use mdast::Node;

    let mut leaves = Vec::new();
    nodes.reverse();
    while let Some(mut node) = nodes.pop() {
        let is_level = matches!(
            node,
            Node::Blockquote(_)
                | Node::List(_)
                | Node::ListItem(_)
                | Node::FootnoteDefinition(_)
                | Node::Emphasis(_)
                | Node::Strong(_)
                | Node::Delete(_)
                | Node::Link(_)
                | Node::LinkReference(_)
                | Node::MdxJsxFlowElement(_)
                | Node::MdxJsxTextElement(_)
        );
        match node.children_mut() {
            Some(children) if is_level => nodes.extend(std::mem::take(children).into_iter().rev()),
            _ => leaves.push(node),
        }
    }
    leaves
}

/// Moves up what's nested too deep in an HTML document.
pub(in crate::text::format) fn limit_html(document: &Rc<DomNode>) {
    let mut open = vec![(document.clone(), 0)];
    while let Some((node, depth)) = open.pop() {
        for child in node.children.borrow_mut().iter_mut() {
            unwrap(child);
        }
        if depth >= HTML_LEVELS {
            let children = node.children.take();
            *node.children.borrow_mut() = html_leaves(children);
        }
        let children = node.children.borrow();
        open.extend(children.iter().map(|child| (child.clone(), depth + 1)));
    }
}

/// Leaves out the elements that only wrap another one, from `node` down to the first with more in it.
fn unwrap(node: &mut Rc<DomNode>) {
    loop {
        if let Some(wrapped) = wrapped(node) {
            *node = wrapped;
            continue;
        }
        // A span around a block hides it from the block around the span.
        let Some(only) = only_element(node) else {
            return;
        };
        let Some(wrapped) = wrapped(&only) else {
            return;
        };
        *node.children.borrow_mut() = vec![wrapped];
    }
}

/// The element in `node`, if there's nothing else in it.
fn only_element(node: &DomNode) -> Option<Rc<DomNode>> {
    let is_blank = |node: &&Rc<DomNode>| match &node.data {
        NodeData::Text { contents } => contents.borrow().trim().is_empty(),
        NodeData::Comment { .. } => true,
        _ => false,
    };
    let children = node.children.borrow();
    let mut others = children.iter().filter(|child| !is_blank(child));
    let only = others.next()?;
    (others.next().is_none() && element_name(only).is_some()).then(|| only.clone())
}

/// The element that `node` only wraps, which draws the same without it. It's taken out of `node`, because
/// dropping a deep one would go down all its levels.
fn wrapped(node: &Rc<DomNode>) -> Option<Rc<DomNode>> {
    let name = element_name(node)?;
    if !WRAPPERS.contains(&name) {
        return None;
    }
    let only = only_element(node)?;
    // A block around something in a line of text would no longer end that line.
    let is_block = |name: &str| WRAPPERS.contains(&name) && name != "span";
    let only_name = element_name(&only)?;
    let has_own_block = is_block(only_name)
        || matches!(
            only_name,
            "blockquote" | "ul" | "ol" | "table" | "p" | "pre" | "dl"
        )
        || matches!(only_name, "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
    if name != "span" && !has_own_block {
        return None;
    }
    node.children.borrow_mut().clear();
    Some(only)
}

fn element_name(node: &DomNode) -> Option<&str> {
    match &node.data {
        NodeData::Element { name, .. } => Some(&*name.local),
        _ => None,
    }
}

/// The texts and images in `nodes`, in order, with a space where an element ended.
fn html_leaves(mut nodes: Vec<Rc<DomNode>>) -> Vec<Rc<DomNode>> {
    let mut leaves = Vec::new();
    nodes.reverse();
    while let Some(node) = nodes.pop() {
        match &node.data {
            NodeData::Element { name, .. } if matches!(&*name.local, "script" | "style") => {}
            NodeData::Element { name, .. } if !matches!(&*name.local, "img" | "br") => {
                nodes.push(DomNode::new(NodeData::Text {
                    contents: StrTendril::from(" ").into(),
                }));
                let children = node.children.take();
                nodes.extend(children.into_iter().rev());
            }
            _ => leaves.push(node),
        }
    }
    leaves
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the source says for Markdown, with `·` for a stand-in.
    fn limited(source: &str) -> String {
        let limited = LimitedSource::new(source);
        assert_eq!(limited.text.len(), source.len());
        let is_stand_in = |c: char| limited.stand_ins.iter().any(|(stand_in, _)| *stand_in == c);
        let shown = |c| if is_stand_in(c) { '·' } else { c };
        limited.text.chars().map(shown).collect()
    }

    fn is_unlimited(source: &str) -> bool {
        matches!(LimitedSource::new(source).text, Cow::Borrowed(same) if same == source)
    }

    #[test]
    fn a_line_opens_at_most_a_hundred_quotes_and_items() {
        for text in [
            "> a\n> > - 1. b\n\n```\n>>> c\n```\n",
            "- - - - -\n1.5 > 1\n*a* **b**\n-x\n",
            "é > ñ\n",
            "[^1]: - > a\n[^2] - b\n[a](b)\r> c\r\n",
            "",
        ] {
            assert!(is_unlimited(text), "{text}");
        }
        let text = format!("é\n{}x > y\n> z", "> 12) - ".repeat(50));
        let expected = format!(
            "é\n{}> 12· · {}x > y\n> z",
            "> 12) - ".repeat(33),
            "· 12· · ".repeat(16)
        );
        assert_eq!(limited(&text), expected);

        // After a lone carriage return, and in a footnote.
        for start in ["a\r", "[^1]: "] {
            let limited = limited(&format!("{start}{} x", "- ".repeat(300)));
            let kept = limited.matches('-').count();
            assert!((99..=100).contains(&kept), "{start:?}: {kept}");
        }
    }

    #[test]
    fn a_paragraph_has_at_most_two_thousand_emphases() {
        let words = |count: usize| "**a** ".repeat(count);
        assert!(is_unlimited(&words(EMPHASES / 2)));
        let more = words(EMPHASES / 2 + 1);
        assert_eq!(limited(&more), format!("{}··a·· ", words(EMPHASES / 2)));

        // Paragraphs, items, headings, and rows are counted by themselves.
        for (start, end) in [
            ("", "\n\n"),
            ("", "\n \n"),
            ("> ", "\n>\n"),
            ("- ", "\n"),
            ("1. ", "\n"),
            ("7. ", "\n"),
            ("## ", "\n"),
            ("| a | b |\n| - | - |\n", ""),
            ("", "\r\n\r\n"),
            ("- ", "\r\n"),
            ("- a\n    - ", "\n"),
            ("1. a\n\t- ", "\n"),
            ("***\n", "\n***\n"),
            ("~~~\n", "\n~~~\n"),
        ] {
            let block = |count: usize| format!("{start}{}{end}", words(count));
            assert!(
                is_unlimited(&block(EMPHASES / 2 - 1).repeat(3)),
                "{start}{end}"
            );
        }
        // Parts of words, addresses, rules, and the ends of code.
        for text in [
            "some_long_name ",
            "[a](https://example.com/b_c) ",
            "a\n\n___\n\n",
        ] {
            assert!(is_unlimited(&text.repeat(EMPHASES)), "{text:?}");
        }
        let row = format!("| {} | b |\n", words(EMPHASES / 2 - 1));
        assert!(is_unlimited(&format!(
            "| a | b |\n| - | - |\n{}",
            row.repeat(3)
        )));
        // These go on with the paragraph, whatever they look like.
        for line in [
            "\n",
            "\ntext\n7. ",
            "\n7. ",
            "\n    - ",
            "\r\n",
            "\n-",
            "\n#a ",
            "\n| a |\n| - | - |\n",
        ] {
            let half = words(EMPHASES / 4 + 1);
            assert!(!is_unlimited(&format!("{half}{line}{half}")), "{line:?}");
        }
    }

    #[test]
    fn a_comment_that_is_not_closed_is_text() {
        for text in [
            "a <!-- b --> c",
            "a <!-- b\nc --> d",
            "<!-- a\n\nb",
            "> <!-- a",
            "a <? b ?> <!X y> <![CDATA[ z ]]>",
            "a < b <a> </a> <b>",
            "a <!-- b\r\nc --> d\r\n",
        ] {
            assert!(is_unlimited(text), "{text}");
        }
        assert_eq!(limited("a <!-- b <!-- c"), "a ·!-- b ·!-- c");
        assert_eq!(limited("a <!-- b --> <!-- c"), "a <!-- b --> ·!-- c");
        assert_eq!(limited("a <? b <![CDATA[ c <!X"), "a ·? b ·![CDATA[ c ·!X");
        for next in ["\n\n", "\n- ", "\n1. ", "\n# "] {
            assert_eq!(
                limited(&format!("a <!-- b{next}-->")),
                format!("a ·!-- b{next}-->")
            );
        }
    }

    #[test]
    fn a_line_ends_with_its_own_end() {
        for (source, expected) in [
            ("a\nb", vec!["a\n", "b"]),
            ("a\r\nb\r\n", vec!["a\r\n", "b\r\n"]),
            ("a\rb\r\r\n\nc\r", vec!["a\r", "b\r", "\r\n", "\n", "c\r"]),
            ("\r\n", vec!["\r\n"]),
            ("", vec![]),
        ] {
            assert_eq!(lines(source).collect::<Vec<_>>(), expected, "{source:?}");
        }
    }

    /// The parser reads none of these as they are.
    #[test]
    fn an_item_after_an_open_block_is_read() {
        for open in [
            "```",
            "~~~",
            "$$",
            "<!-- ",
            "<!-- a",
            "<?a",
            "<!x",
            "<![CDATA[",
        ] {
            for (first, second) in [
                ("- ", "2. b"),
                ("1. ", "- b"),
                ("* ", "3) b"),
                ("- - ", "1. b"),
            ] {
                for end in ["\n", "\r\n", "\n\nc\n"] {
                    let source = format!("{first}{open}\n{second}{end}");
                    let mut cx = crate::text::node::NodeContext::default();
                    let document = super::super::markdown::parse(&source, &mut cx).unwrap();
                    assert!(document.text().contains('b'), "{source:?}");
                }
            }
        }
    }

    /// A block that ends in the line of its item leaves the next list as it is.
    #[test]
    fn a_list_after_a_closed_block_is_a_list() {
        for closed in [
            "$$x^2$$",
            "```a``` b",
            "````",
            "<!-- a -->",
            "<!-->",
            "<!x>",
            "<!",
            "<?a?>",
            "<![CDATA[a]]>",
            "`a`",
            "~~a~~",
        ] {
            let mut limited = Vec::new();
            mismatched_items(&format!("- {closed}\n1. b\n"), &mut limited);
            assert_eq!(limited.is_empty(), closed != "````", "{closed}");
        }
    }

    /// What a reader sees is what the document says, and what's copied has no stand-ins.
    #[test]
    fn a_document_shows_what_it_says() {
        let code = ">".repeat(150);
        let source = format!(
            "```\n{code}\n```\n\n{}`*x*` [b*c](d) ![f*](g) a <!-- b\n\n[h*]: i\n",
            "*a* ".repeat(EMPHASES / 2)
        );
        let limited = LimitedSource::new(&source);
        let mut root = markdown::to_mdast(&limited.text, &markdown::ParseOptions::gfm()).unwrap();
        limited.restore(&mut root);
        let (mut texts, mut open) = (Vec::new(), vec![&mut root]);
        while let Some(node) = open.pop() {
            texts.extend(texts_of(node).into_iter().map(|text| text.clone()));
            open.extend(node.children_mut().into_iter().flatten());
        }
        for text in [&*code, "*x*", "b*c", "f*", " a <!-- b"] {
            assert!(texts.iter().any(|found| found == text), "{text}: {texts:?}");
        }

        // A document that has every character that could stand in.
        let all: String = (1u8..32).map(char::from).collect();
        let source = format!("{all}\n{}", ">".repeat(200));
        assert_eq!(LimitedSource::new(&source).text.matches('>').count(), 100);
    }
}
