//! Incremental syntax highlighting for fenced code blocks in a `TextView`.
//!
//! Each chunk of a streamed code block arrives with all the preceding text.
//! Highlighting the whole block on the UI thread after each small chunk would
//! take quadratic time. The highlighter caches the syntax tree, injected
//! layers, and highlights by source text. When a chunk extends a cached block,
//! it updates only the affected part:
//!
//! 1. Apply the append edit to the syntax tree and reparse it incrementally to
//!    reuse unchanged nodes.
//! 2. Find the start of the line that continues into the new chunk, looking
//!    back at most `LINE_MARGIN` bytes. Start highlighting earlier if
//!    [`first_change`] finds a change before that point.
//! 3. Move the starting point back to include any overlapping injected layers.
//!    Reuse earlier layers and reparse affected injections from their old
//!    trees.
//! 4. Run the highlight query from the new starting point and replace the
//!    cached highlights from there on.
//!
//! The cache stores highlight names for each range of code. Resolve them to
//! colors on demand so changing themes takes one lookup per range instead of a
//! new parse.

use std::{
    cell::RefCell,
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex},
};

use gpui::{HighlightStyle, SharedString};
use gpui_base::{
    async_util::Sender,
    input::{HighlightStyleResolver, RopeExt as _},
    text::CodeBlockHighlights,
};
use ropey::Rope;
use smallvec::SmallVec;
use sum_tree::Bias;
use tree_sitter::{InputEdit, Parser, Point, QueryCursor, StreamingIterator, Tree};

use super::{
    LanguageRegistry, SyntaxHighlighter,
    compiled::{
        CompiledLanguage, HighlightName, HighlightQuery, Readiness, Waiter, compiled_language,
        compiled_language_now, layer_query, layer_query_now, ready_generation,
    },
    highlighter::{
        INJECTION_PARSE_TIMEOUT, InjectionLayer, MAX_INJECTION_BYTES, MAX_INJECTION_RANGES,
        MAX_NON_COMBINED_INJECTION_PARSES, TextProvider, bounding_byte_range,
        captured_injection_language, edit_range, injection_range_len,
        injection_ranges_within_limits, merge_highlight_style, normalize_combined_injection_ranges,
        parse_input_bytes, should_include_injection_range,
    },
};

/// Maximum number of code blocks cached per thread.
const MAX_KEPT_BLOCKS: usize = 64;
/// Per-thread memory limit for cached blocks. Estimate usage with
/// [`CodeBlockHighlighter::memory`]. Over the limit, evict the least recently
/// highlighted blocks first. Keep the block in use.
const MAX_KEPT_MEMORY: usize = 64 * 1024 * 1024;
/// Estimated bytes of syntax tree storage per byte of code.
const TREE_BYTES_PER_SOURCE_BYTE: usize = 60;
/// Maximum parse time for an injected layer during background highlighting. The
/// UI thread uses the shorter [`INJECTION_PARSE_TIMEOUT`].
const BACKGROUND_INJECTION_PARSE_TIMEOUT: std::time::Duration =
    std::time::Duration::from_millis(250);
/// When text is appended, restart highlighting at least as far back as the
/// start of the continued line, up to this many bytes. That adds a margin
/// around the edit to the changes [`first_change`] finds in the new tree.
const LINE_MARGIN: usize = 256;

/// The highlight names for a range of code in layer order. Later names take
/// precedence.
type NameStack = SmallVec<[HighlightName; 2]>;

/// A range of code and the index of its [`NameStack`] in
/// [`CodeBlockHighlighter::stacks`]. Stack 0 means no highlighting.
#[derive(Debug, Clone, PartialEq)]
struct Segment {
    range: Range<usize>,
    stack: u32,
}

/// The colors of [`CodeBlockHighlighter::segments`] in one theme.
struct Resolved {
    theme: Arc<super::HighlightTheme>,
    /// The style for each name stack. Resolve it on first use.
    stack_styles: Vec<Option<HighlightStyle>>,
    /// Styles for the first `styles.len()` segments. The code blocks that
    /// received these styles share the same storage.
    styles: Arc<Vec<(Range<usize>, HighlightStyle)>>,
}

/// Cached highlighting for a single code block that can grow as text arrives.
pub(crate) struct CodeBlockHighlighter {
    language: Arc<CompiledLanguage>,
    parser: Parser,
    /// The source code for this block.
    source: SharedString,
    text: Rope,
    tree: Option<Tree>,
    /// Injected layers, by start.
    layers: Vec<InjectionLayer>,
    /// Where each parse of a non-combined injection starts and ends, in
    /// document order, to stop at the same parse budget as a highlight from
    /// scratch.
    attempts: Vec<(usize, usize)>,
    /// The ranges collected for each combined injection language, before the
    /// separators of [`normalize_combined_injection_ranges`].
    combined: Vec<(SharedString, Arc<HighlightQuery>, Vec<tree_sitter::Range>)>,
    segments: Vec<Segment>,
    stacks: Vec<NameStack>,
    stack_ids: HashMap<NameStack, u32>,
    resolved: Option<Resolved>,
    /// Compiles the languages this block waits for in the background, and
    /// tells the application when they are ready. Without one, languages are
    /// compiled on the calling thread.
    waiter: Option<Waiter>,
    /// Whether an injected language was not ready when the layers were last
    /// found, as of [`ready_generation`] then.
    layers_pending: Option<u64>,
    /// Whether text was appended since the code was highlighted from
    /// scratch.
    incremental: bool,
    #[cfg(test)]
    parses: usize,
    /// The time the last append spent parsing, finding what changed,
    /// updating the injected layers, and highlighting.
    #[cfg(test)]
    phases: [std::time::Duration; 4],
}

impl CodeBlockHighlighter {
    /// A highlighter of `language` for `code`.
    fn new(
        language: Arc<CompiledLanguage>,
        code: &SharedString,
        waiter: Option<&Waiter>,
    ) -> Option<Self> {
        let (mut parser, grammar) = LanguageRegistry::singleton().parser(&language.name).ok()?;
        parser.set_language(&grammar).ok()?;
        let empty = NameStack::new();
        let mut this = Self {
            language,
            parser,
            source: SharedString::default(),
            text: Rope::new(),
            tree: None,
            layers: Vec::new(),
            attempts: Vec::new(),
            combined: Vec::new(),
            segments: Vec::new(),
            stacks: vec![empty.clone()],
            stack_ids: HashMap::from_iter([(empty, 0)]),
            resolved: None,
            waiter: waiter.cloned(),
            layers_pending: None,
            incremental: false,
            #[cfg(test)]
            parses: 0,
            #[cfg(test)]
            phases: Default::default(),
        };
        this.reset(code);
        Some(this)
    }

    fn len(&self) -> usize {
        self.text.len()
    }

    /// About how much memory the trees, the text, the highlights, and their
    /// styles take.
    fn memory(&self) -> usize {
        let styles = self
            .resolved
            .as_ref()
            .map_or(0, |resolved| resolved.styles.len());
        let layers: usize = self.layers.iter().map(|layer| layer.byte_range.len()).sum();
        (self.len() + layers) * TREE_BYTES_PER_SOURCE_BYTE
            + self.len()
            + self.segments.len() * std::mem::size_of::<Segment>()
            + styles * std::mem::size_of::<(Range<usize>, HighlightStyle)>()
    }

    /// Brings the highlighting up to date with `code`.
    fn update(&mut self, code: &SharedString) {
        // An injected language that was not ready may be now.
        if self
            .layers_pending
            .is_some_and(|pending_at| pending_at != ready_generation())
        {
            self.reset(code);
            return;
        }
        if *code == self.source {
            self.source = code.clone();
            return;
        }
        if self.tree.is_some() && code.starts_with(self.source.as_ref()) {
            self.append(code);
        } else {
            self.reset(code);
        }
    }

    /// Highlights `code` from scratch.
    fn reset(&mut self, code: &SharedString) {
        self.incremental = false;
        self.source = code.clone();
        self.text = Rope::from_str(code);
        self.layers_pending = None;
        self.layers.clear();
        self.attempts.clear();
        self.combined.clear();
        self.tree = self.parse(None);
        let start = self.update_layers(0, None);
        debug_assert_eq!(start, 0);
        self.highlight_from(0);
    }

    /// Highlight `code` after it extends the current source.
    fn append(&mut self, code: &SharedString) {
        self.incremental = true;
        let old_len = self.len();
        let start_position = ts_point(self.text.offset_to_point(old_len));
        self.text.insert(old_len, &code[old_len..]);
        self.source = code.clone();
        let new_len = self.len();
        let edit = InputEdit {
            start_byte: old_len,
            old_end_byte: old_len,
            new_end_byte: new_len,
            start_position,
            old_end_position: start_position,
            new_end_position: ts_point(self.text.offset_to_point(new_len)),
        };

        let mut start = old_len
            .saturating_sub(start_position.column)
            .max(old_len.saturating_sub(LINE_MARGIN));
        let mut old_tree = self.tree.take();
        if let Some(tree) = old_tree.as_mut() {
            tree.edit(&edit);
        }
        #[cfg(test)]
        let mut phase = std::time::Instant::now();
        #[cfg(test)]
        let mut lap = |phases: &mut [std::time::Duration; 4], ix: usize| {
            phases[ix] = phase.elapsed();
            phase = std::time::Instant::now();
        };
        self.tree = self.parse(old_tree.as_ref());
        #[cfg(test)]
        lap(&mut self.phases, 0);
        match (&old_tree, &self.tree) {
            (Some(old_tree), Some(tree)) => {
                let query = &self.language.highlights_source;
                let named = |kind: &str| query.contains(&format!("({kind}"));
                start = start.min(first_change(old_tree, tree, old_len, named));
            }
            _ => start = 0,
        }
        #[cfg(test)]
        lap(&mut self.phases, 1);
        let start = self.update_layers(start, Some(&edit));
        #[cfg(test)]
        lap(&mut self.phases, 2);
        self.highlight_from(start);
        #[cfg(test)]
        lap(&mut self.phases, 3);
    }

    fn parse(&mut self, old_tree: Option<&Tree>) -> Option<Tree> {
        #[cfg(test)]
        {
            self.parses += 1;
        }
        let text = &self.text;
        self.parser.parse_with_options(
            &mut |offset, _| parse_input_bytes(text, offset),
            old_tree,
            None,
        )
    }

    /// Update the injected layers after applying `edit`, if any. The tree
    /// matches its previous version up to `dirty`. Return `dirty` as the
    /// restart position unless a layer's highlights could change earlier. In
    /// that case restart at the beginning of the layer.
    ///
    /// [`SyntaxHighlighter::compute_injection_layers`] performs the same update
    /// for a whole tree.
    fn update_layers(&mut self, dirty: usize, edit: Option<&InputEdit>) -> usize {
        let Some(injections) = self.language.injections.clone() else {
            return dirty;
        };
        let Some(tree) = self.tree.clone() else {
            self.layers.clear();
            return dirty;
        };

        // Find injections again starting at `from`. Begin at `dirty` and move
        // back to include each layer or combined range that extends beyond it.
        // Its node may have grown or shrunk.
        //
        // Before `dirty` the source is unchanged, so reuse layers ending by
        // `from`. If a node now extends past `from`, the query finds it again
        // and its new layer replaces the one with the same language and start.
        //
        // Use the old offsets. Appending text stretches any range ending at the
        // insertion point even if its node stays the same size.
        let mut from = dirty;
        loop {
            let layer_starts = self
                .layers
                .iter()
                .filter(|layer| !layer.combined && layer.byte_range.end > from)
                .map(|layer| layer.byte_range.start);
            let range_starts = self
                .combined
                .iter()
                .flat_map(|(_, _, ranges)| ranges)
                .filter(|range| range.end_byte > from)
                .map(|range| range.start_byte);
            let next = layer_starts.chain(range_starts).fold(from, usize::min);
            if next == from {
                break;
            }
            from = next;
        }
        let (mut kept, replaced): (Vec<_>, Vec<_>) = std::mem::take(&mut self.layers)
            .into_iter()
            .partition(|layer| !layer.combined && layer.byte_range.end <= from);
        // Keep the ranges originally parsed for combined layers. The edit
        // stretches a range ending at the insertion point.
        let (old_combined, mut replaced): (Vec<_>, Vec<_>) =
            replaced.into_iter().partition(|layer| layer.combined);
        let mut old_combined = old_combined
            .into_iter()
            .map(|layer| (layer.ranges.clone(), layer))
            .collect::<Vec<_>>();
        // The replaced layers move to the edited text, so their trees can be
        // reparsed from and compared with the new ones.
        if let Some(edit) = edit {
            for layer in replaced
                .iter_mut()
                .chain(old_combined.iter_mut().map(|(_, layer)| layer))
            {
                edit_layer(layer, edit);
            }
        }
        let edit_start = edit.map(|edit| edit.start_byte);
        self.attempts.retain(|(_, end)| *end <= from);
        for (_, _, ranges) in &mut self.combined {
            ranges.retain(|range| range.end_byte <= from);
        }

        let ready_at = ready_generation();
        let waiter = self.waiter.clone();
        // A highlighter with a waiter works in the background.
        let background = waiter.is_some();
        let injection_timeout = if background {
            BACKGROUND_INJECTION_PARSE_TIMEOUT
        } else {
            INJECTION_PARSE_TIMEOUT
        };
        let mut layers_pending = false;
        let text = &self.text;
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(from..text.len());
        let mut matches = cursor.matches(&injections, tree.root_node(), TextProvider(text));
        let mut resolved_languages: HashMap<
            SharedString,
            Option<(SharedString, Arc<HighlightQuery>)>,
        > = HashMap::new();
        let mut new_layers = Vec::new();
        while let Some(query_match) = StreamingIterator::next(&mut matches) {
            let mut language_name: Option<SharedString> = None;
            let mut combined = false;
            for prop in injections.property_settings(query_match.pattern_index) {
                match prop.key.as_ref() {
                    "injection.language" => {
                        language_name = prop
                            .value
                            .as_ref()
                            .map(|v| SharedString::from(v.to_string()));
                    }
                    "injection.combined" => combined = true,
                    _ => {}
                }
            }

            let mut ranges = query_match
                .captures
                .iter()
                .filter(|cap| Some(cap.index) == self.language.injection_content_capture_index)
                .map(|capture| capture.node.range())
                .collect::<Vec<_>>();
            // We already handled matches ending by `from`. We either kept the
            // layer or skipped it for the same reason.
            if ranges.is_empty() || ranges.iter().all(|range| range.end_byte <= from) {
                continue;
            }
            let first = ranges
                .iter()
                .map(|range| range.start_byte)
                .min()
                .unwrap_or_default();
            if !combined {
                // A parse attempt of this node's earlier extent is replaced.
                self.attempts.retain(|(start, _)| *start != first);
                if self.attempts.len() >= MAX_NON_COMBINED_INJECTION_PARSES {
                    continue;
                }
            }

            if language_name.is_none() {
                language_name = query_match
                    .captures
                    .iter()
                    .find(|cap| Some(cap.index) == self.language.injection_language_capture_index)
                    .and_then(|capture| {
                        captured_injection_language(text, capture.node.byte_range())
                    });
            }
            let Some(raw_language_name) = language_name else {
                continue;
            };
            let Some((language_name, highlight_query)) = resolved_languages
                .entry(raw_language_name.clone())
                .or_insert_with(|| match &waiter {
                    None => layer_query(&raw_language_name),
                    Some(waiter) => match layer_query_now(&raw_language_name, waiter) {
                        Readiness::Ready(query) => query,
                        // Highlighted without the layer until it is ready.
                        Readiness::Pending => {
                            layers_pending = true;
                            None
                        }
                    },
                })
                .clone()
            else {
                continue;
            };

            ranges.retain(|range| should_include_injection_range(&language_name, range, text));
            if ranges.is_empty() {
                continue;
            }
            ranges.sort_unstable_by_key(|range| (range.start_byte, range.end_byte));

            if combined {
                let collected = match self
                    .combined
                    .iter_mut()
                    .position(|(name, _, _)| *name == language_name)
                {
                    Some(ix) => &mut self.combined[ix].2,
                    None => {
                        self.combined
                            .push((language_name, highlight_query, Vec::new()));
                        &mut self.combined.last_mut().unwrap().2
                    }
                };
                for range in ranges.into_iter().filter(|range| range.end_byte > from) {
                    // The node's earlier extent, kept, is replaced.
                    collected.retain(|kept| kept.start_byte != range.start_byte);
                    collected.push(range);
                }
                continue;
            }

            if !injection_ranges_within_limits(&ranges) {
                continue;
            }
            self.attempts.push((
                first,
                ranges.iter().map(|range| range.end_byte).max().unwrap_or(0),
            ));
            let same_node = |layer: &InjectionLayer| {
                !layer.combined
                    && layer.language_name == language_name
                    && layer.ranges.first().map(|range| range.start_byte) == Some(first)
            };
            if let Some(ix) = kept.iter().position(same_node) {
                let mut superseded = kept.remove(ix);
                if let Some(edit) = edit {
                    edit_layer(&mut superseded, edit);
                }
                replaced.push(superseded);
            }
            let old_tree = replaced
                .iter()
                .find(|layer| same_node(layer))
                .map(|layer| &layer.tree);
            if let Some(layer) = SyntaxHighlighter::parse_injection_layer(
                &language_name,
                highlight_query,
                ranges,
                old_tree,
                false,
                text,
                injection_timeout,
            ) {
                new_layers.push(layer);
            }
        }

        // Layers of combined injections parsed over the same ranges as
        // before, kept as they are.
        let mut unchanged = Vec::new();
        for (language_name, highlight_query, collected) in &mut self.combined {
            collected.sort_unstable_by_key(|range| (range.start_byte, range.end_byte));
            limit_combined_ranges(collected);
            // Parsed in groups in the background, see `grouped_ranges`.
            let groups = if background && GROUPED_INJECTIONS.contains(&language_name.as_ref()) {
                grouped_ranges(collected)
            } else {
                vec![collected.clone()]
            };
            for group in groups {
                let ranges = normalize_combined_injection_ranges(language_name, group);
                if ranges.is_empty() {
                    continue;
                }
                // A layer over the same ranges, all before the edit, parsed
                // the same text. The edit stretches the nodes that end where
                // it starts, so those don't count.
                let before_edit = ranges
                    .last()
                    .zip(edit_start)
                    .is_some_and(|(range, edit_start)| range.end_byte < edit_start);
                if before_edit
                    && let Some(ix) = old_combined.iter().position(|(parsed_over, layer)| {
                        layer.language_name == *language_name && *parsed_over == ranges
                    })
                {
                    unchanged.push(old_combined.swap_remove(ix).1);
                    continue;
                }
                // Parse the combined layer from scratch. If the included ranges
                // change, reusing the old tree can change how the parser
                // recovers from unfinished code. The highlights would then
                // depend on how the code arrived. Keep the old tree to bound
                // the changed region below.
                if let Some(layer) = SyntaxHighlighter::parse_injection_layer(
                    language_name,
                    highlight_query.clone(),
                    ranges,
                    None,
                    true,
                    text,
                    injection_timeout,
                ) {
                    new_layers.push(layer);
                }
            }
        }
        self.combined.retain(|(_, _, ranges)| !ranges.is_empty());
        replaced.extend(old_combined.into_iter().map(|(_, layer)| layer));

        // Where the new layers can highlight differently from the old ones.
        let mut start = dirty;
        for layer in &new_layers {
            let old = replaced.iter().position(|old| {
                old.combined == layer.combined
                    && old.language_name == layer.language_name
                    && old.ranges.first().map(|range| range.start_byte)
                        == layer.ranges.first().map(|range| range.start_byte)
            });
            let Some(old) = old.map(|ix| replaced.swap_remove(ix)) else {
                start = start.min(layer.byte_range.start);
                continue;
            };
            let common = old.ranges.len().min(layer.ranges.len());
            if let Some(ix) = (0..common).find(|ix| old.ranges[*ix] != layer.ranges[*ix]) {
                start = start.min(old.ranges[ix].start_byte.min(layer.ranges[ix].start_byte));
            } else if let Some(range) = old.ranges.get(common).or(layer.ranges.get(common)) {
                start = start.min(range.start_byte);
            }
            for range in old.tree.changed_ranges(&layer.tree) {
                start = start.min(range.start_byte);
            }
        }
        // A layer that is gone leaves its highlights behind otherwise.
        for old in &replaced {
            start = start.min(old.byte_range.start);
        }

        self.layers = kept;
        self.layers.extend(new_layers);
        self.layers.extend(unchanged);
        self.layers.sort_by_key(|layer| layer.byte_range.start);
        if layers_pending {
            self.layers_pending.get_or_insert(ready_at);
        }
        start
    }

    /// Highlights the code from `start` to its end again, keeping the
    /// highlights before it.
    fn highlight_from(&mut self, start: usize) {
        let range = start..self.len();
        let mut captures = Vec::new();
        self.host_captures(range.clone(), &mut captures);
        for layer in &self.layers {
            if layer.byte_range.end <= range.start {
                continue;
            }
            if layer.byte_range.start >= range.end {
                break;
            }
            layer_captures(layer, range.clone(), &self.text, &mut captures);
        }
        let segments = self.segments(range, captures);

        // Keep the segments before `start`, cutting the one it falls in.
        let keep = self
            .segments
            .partition_point(|segment| segment.range.end <= start);
        if let Some(segment) = self.segments.get_mut(keep)
            && segment.range.start < start
        {
            segment.range.end = start;
            self.segments.truncate(keep + 1);
        } else {
            self.segments.truncate(keep);
        }
        // The cut segment is resolved again for its new range. The styles
        // handed out before are usually dropped with their block by now, so
        // they are changed in place. When they are not, copy what is kept.
        if let Some(resolved) = &mut self.resolved {
            match Arc::get_mut(&mut resolved.styles) {
                Some(styles) => styles.truncate(keep),
                None => {
                    let kept = resolved.styles[..keep.min(resolved.styles.len())].to_vec();
                    resolved.styles = Arc::new(kept);
                }
            }
        }
        self.segments.extend(segments);
    }

    /// The captures of the language's own highlights query over `range`, in
    /// the order [`SyntaxHighlighter`] collects them.
    fn host_captures(&self, range: Range<usize>, out: &mut Vec<(Range<usize>, HighlightName)>) {
        let Some(tree) = &self.tree else {
            return;
        };
        let query = &self.language.highlights;
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(range);
        let mut matches = cursor.matches(&query.query, tree.root_node(), TextProvider(&self.text));
        let mut last: Option<(Range<usize>, HighlightName)> = None;
        while let Some(query_match) = StreamingIterator::next(&mut matches) {
            for capture in query_match.captures.iter() {
                let Some(name) = query.name(capture.index) else {
                    continue;
                };
                let node_range = capture.node.start_byte()..capture.node.end_byte();
                // Two captures of the same node keep the first one's name.
                let name = match &last {
                    Some((last_range, last_name)) if *last_range == node_range => *last_name,
                    _ => name,
                };
                last = Some((node_range.clone(), name));
                out.push((node_range, name));
            }
        }
    }

    /// Layers `captures` (in the order they were collected) into segments
    /// covering `range`, the way `unique_styles` layers styles.
    fn segments(
        &mut self,
        range: Range<usize>,
        captures: Vec<(Range<usize>, HighlightName)>,
    ) -> Vec<Segment> {
        let mut events = Vec::with_capacity(captures.len() * 2);
        let mut names = Vec::with_capacity(captures.len());
        for (capture, name) in captures {
            let start = capture.start.max(range.start);
            let end = capture.end.min(range.end);
            // A capture of a stale or odd tree may end inside a character, and
            // text shaping panics on a style boundary there.
            let start = self.text.clip_offset(start, Bias::Left);
            let end = self.text.clip_offset(end.max(start), Bias::Right);
            if start >= end {
                continue;
            }
            let id = names.len();
            names.push(name);
            // Captures cut at `range.start` were layered in the order they
            // started, as a highlight from scratch layers them.
            events.push((start, true, capture.start, id));
            events.push((end, false, capture.start, id));
        }
        // Ends before starts at one position, then by where each started.
        events.sort_unstable_by_key(|&(position, is_start, start, id)| {
            (position, is_start, start, id)
        });

        let mut segments = Vec::new();
        let mut active: SmallVec<[usize; 8]> = SmallVec::new();
        let mut last = range.start;
        for (position, is_start, _, id) in events {
            if position > last {
                let stack = self.stack_id(active.iter().map(|id| names[*id]).collect());
                segments.push(Segment {
                    range: last..position,
                    stack,
                });
                last = position;
            }
            if is_start {
                active.push(id);
            } else {
                active.retain(|active| *active != id);
            }
        }
        if last < range.end {
            segments.push(Segment {
                range: last..range.end,
                stack: 0,
            });
        }
        segments
    }

    fn stack_id(&mut self, stack: NameStack) -> u32 {
        if let Some(id) = self.stack_ids.get(&stack) {
            return *id;
        }
        let id = self.stacks.len() as u32;
        self.stacks.push(stack.clone());
        self.stack_ids.insert(stack, id);
        id
    }

    /// The highlight styles of the code in `theme`.
    fn styles(&mut self, theme: &Arc<super::HighlightTheme>) -> CodeBlockHighlights {
        let resolved = match &mut self.resolved {
            Some(resolved) if Arc::ptr_eq(&resolved.theme, theme) => resolved,
            resolved => resolved.insert(Resolved {
                theme: theme.clone(),
                stack_styles: Vec::new(),
                styles: Arc::new(Vec::with_capacity(self.segments.len())),
            }),
        };
        if resolved.styles.len() == self.segments.len() {
            return CodeBlockHighlights::shared(resolved.styles.clone());
        }
        resolved.stack_styles.resize(self.stacks.len(), None);
        let styles = Arc::make_mut(&mut resolved.styles);
        for segment in &self.segments[styles.len()..] {
            let style = *resolved.stack_styles[segment.stack as usize].get_or_insert_with(|| {
                let mut style = HighlightStyle::default();
                for name in &self.stacks[segment.stack as usize] {
                    if let Some(name_style) = theme.style(name.name().as_ref()) {
                        merge_highlight_style(&mut style, &name_style);
                    }
                }
                style
            });
            styles.push((segment.range.clone(), style));
        }
        CodeBlockHighlights::shared(resolved.styles.clone())
    }
}

/// The captures of an injected layer's highlights query over `range`, in
/// the order [`SyntaxHighlighter`] collects them.
fn layer_captures(
    layer: &InjectionLayer,
    range: Range<usize>,
    text: &Rope,
    out: &mut Vec<(Range<usize>, HighlightName)>,
) {
    let query = &layer.highlight_query;
    let mut cursor = QueryCursor::new();
    // Overlapping captures are dropped in order from the layer's start, so
    // a layer that started before `range` is matched from its start.
    cursor.set_byte_range(layer.byte_range.start.min(range.start)..range.end);
    let mut matches = cursor.matches(&query.query, layer.tree.root_node(), TextProvider(text));
    let mut last_end = 0usize;
    while let Some(query_match) = StreamingIterator::next(&mut matches) {
        let allow_overlapping_captures = query
            .query
            .property_settings(query_match.pattern_index)
            .iter()
            .any(|prop| prop.key.as_ref() == "highlight.allow-overlap");
        for capture in query_match.captures.iter() {
            let node_range = capture.node.start_byte()..capture.node.end_byte();
            if !allow_overlapping_captures && node_range.start < last_end {
                continue;
            }
            if let Some(name) = query.name(capture.index) {
                if !allow_overlapping_captures {
                    last_end = node_range.end;
                }
                out.push((node_range, name));
            }
        }
    }
}

/// How many siblings before a changed node are highlighted again with it, as
/// a query pattern can match a node together with the siblings after it.
const SIBLING_MARGIN: usize = 2;

/// How far before the edit the siblings of the nodes [`first_change`]
/// descends through are highlighted again, at most.
const LEVEL_MARGIN: usize = 1024;

/// Compare `old` and `new` from the roots down. Return the first byte that may
/// need different highlighting after applying the edit at `edit_start` to `old`
/// and reparsing.
///
/// [`Tree::changed_ranges`] reports an entire ERROR node as changed. Error
/// recovery often wraps unfinished code in one ERROR root, so relying on it
/// would rehighlight a long block from the start after each chunk.
///
/// Nodes match if the edit left the old node untouched and both nodes have the
/// same kind, range, and child count. Compare every descendant of a node
/// containing an error because recovery can rebuild the subtree differently.
///
/// Rehighlight the first mismatch and the preceding [`SIBLING_MARGIN`]
/// siblings. If the nodes share a kind and start, look for the first mismatch
/// among their children instead. At each level, include preceding siblings back
/// to [`LEVEL_MARGIN`] before the edit. A pattern can match a node based on a
/// later sibling's descendant.
///
/// Error recovery can turn the root or its only child into an ERROR node and
/// back again. These nodes have no distinguishing fields. Compare their
/// children even when their kinds differ unless the query names either kind
/// (`named`).
///
/// An ERROR node can hold items directly that would normally appear in a single
/// child like a JSON array or YAML sequence. Descend into that child for
/// comparison.
fn first_change(old: &Tree, new: &Tree, edit_start: usize, named: impl Fn(&str) -> bool) -> usize {
    /// The only child of `node`, when `other` has several.
    fn single_child<'tree>(
        node: tree_sitter::Node<'tree>,
        other: tree_sitter::Node<'_>,
        named: &dyn Fn(&str) -> bool,
    ) -> Option<tree_sitter::Node<'tree>> {
        (node.child_count() == 1 && other.child_count() > 1)
            .then(|| node.child(0))
            .flatten()
            .filter(|child| child.child_count() > 0 && !named(child.kind()))
    }

    let mut old = old.root_node();
    let mut new = new.root_node();
    let floor = edit_start.saturating_sub(LEVEL_MARGIN);
    let mut levels_margin = usize::MAX;
    // Compare roots and only children of matching nodes even if their kinds
    // differ.
    let mut kinds_can_differ = true;
    loop {
        if old.kind_id() != new.kind_id() {
            if !kinds_can_differ || named(old.kind()) || named(new.kind()) {
                return old.start_byte().min(new.start_byte()).min(levels_margin);
            }
            loop {
                if let Some(child) = single_child(old, new, &named) {
                    old = child;
                } else if let Some(child) = single_child(new, old, &named) {
                    new = child;
                } else {
                    break;
                }
            }
        }
        if old.start_byte() != new.start_byte() {
            return old.start_byte().min(new.start_byte()).min(levels_margin);
        }

        // Use cursors to find the first differing children. `Node::child`
        // starts at the first sibling on every call.
        let mut old_cursor = old.walk();
        let mut new_cursor = new.walk();
        let mut old_children = old.children(&mut old_cursor);
        let mut new_children = new.children(&mut new_cursor);
        // The starts of the last SIBLING_MARGIN children that matched.
        let mut recent = [old.start_byte(); SIBLING_MARGIN];
        let mut matched = 0;
        // The first pair of children that differ, or `Err` when one has
        // more children than the other.
        let differing = loop {
            match (old_children.next(), new_children.next()) {
                (Some(old_child), Some(new_child)) if same_node(old_child, new_child) => {
                    recent[matched % SIBLING_MARGIN] = old_child.start_byte();
                    matched += 1;
                }
                (Some(old_child), Some(new_child)) => break Some(Ok((old_child, new_child))),
                (None, None) => break None,
                _ => break Some(Err(())),
            }
        };
        let margin = if matched >= SIBLING_MARGIN {
            recent[matched % SIBLING_MARGIN]
        } else {
            old.start_byte()
        };
        let only_children = old.child_count() == 1 && new.child_count() == 1;
        match differing {
            // The children match, so whatever differs comes after them.
            None => return old.end_byte().min(new.end_byte()).min(levels_margin),
            Some(Ok((old_child, new_child)))
                if (old_child.kind_id() == new_child.kind_id() || only_children)
                    && old_child.start_byte() == new_child.start_byte()
                    && old_child.child_count() > 0
                    && new_child.child_count() > 0 =>
            {
                kinds_can_differ = only_children;
                levels_margin = levels_margin.min(margin.max(floor));
                old = old_child;
                new = new_child;
            }
            Some(_) => return margin.min(levels_margin),
        }
    }
}

/// Whether `new` is `old` again (see [`first_change`]).
fn same_node(old: tree_sitter::Node, new: tree_sitter::Node) -> bool {
    let mut pending = vec![(old, new)];
    while let Some((old, new)) = pending.pop() {
        if old.kind_id() != new.kind_id()
            || old.byte_range() != new.byte_range()
            || old.child_count() != new.child_count()
            || old.is_missing() != new.is_missing()
            || old.has_changes()
        {
            return false;
        }
        if old.has_error() || new.has_error() {
            let mut old_cursor = old.walk();
            let mut new_cursor = new.walk();
            pending.extend(
                old.children(&mut old_cursor)
                    .zip(new.children(&mut new_cursor)),
            );
        }
    }
    true
}

/// Moves `layer` to the text after `edit`.
fn edit_layer(layer: &mut InjectionLayer, edit: &InputEdit) {
    layer.tree.edit(edit);
    for range in &mut layer.ranges {
        edit_range(edit, range);
    }
    if let Some(byte_range) = bounding_byte_range(&layer.ranges) {
        layer.byte_range = byte_range;
    }
}

/// Identify combined injections to parse in groups in the background. Only
/// Markdown inline text qualifies. Its paragraphs, headings, and list items can
/// be parsed independently.
const GROUPED_INJECTIONS: [&str; 1] = ["markdown_inline"];

/// About how many bytes of ranges a group of [`grouped_ranges`] takes.
const RANGE_GROUP_BYTES: usize = 4096;

/// `ranges` in groups of about [`RANGE_GROUP_BYTES`], each parsed as a layer
/// of its own.
///
/// Markdown combines inline text across all paragraphs into one layer. Each new
/// chunk changes the included ranges. Reparsing the entire layer took 190 ms
/// for a 200 KB block. Build groups from the first range forward so appending
/// text preserves all but the last group and lets us reuse their layers.
fn grouped_ranges(ranges: &[tree_sitter::Range]) -> Vec<Vec<tree_sitter::Range>> {
    let mut groups = Vec::new();
    let mut group = Vec::new();
    let mut bytes = 0;
    for range in ranges {
        let len = injection_range_len(range);
        if !group.is_empty() && bytes + len > RANGE_GROUP_BYTES {
            groups.push(std::mem::take(&mut group));
            bytes = 0;
        }
        bytes += len;
        group.push(*range);
    }
    if !group.is_empty() {
        groups.push(group);
    }
    groups
}

/// Drops the ranges past the combined-layer limits, as
/// `SyntaxHighlighter::compute_injection_layers` collects them.
fn limit_combined_ranges(ranges: &mut Vec<tree_sitter::Range>) {
    let mut bytes = 0usize;
    let mut keep = 0;
    for range in ranges.iter() {
        if keep >= MAX_INJECTION_RANGES {
            break;
        }
        let len = injection_range_len(range);
        if bytes.saturating_add(len) > MAX_INJECTION_BYTES {
            break;
        }
        bytes += len;
        keep += 1;
    }
    ranges.truncate(keep);
}

fn ts_point(point: gpui_base::input::Point) -> Point {
    Point::new(point.row, point.column)
}

/// The kept highlighters of this thread, the most recently used last.
struct KeptBlocks {
    blocks: Vec<CodeBlockHighlighter>,
    max_blocks: usize,
    max_memory: usize,
}

impl Default for KeptBlocks {
    fn default() -> Self {
        Self {
            blocks: Vec::new(),
            max_blocks: MAX_KEPT_BLOCKS,
            max_memory: MAX_KEPT_MEMORY,
        }
    }
}

impl KeptBlocks {
    /// Takes the highlighter of `code`, or of the longest code it extends.
    fn take(
        &mut self,
        language: &Arc<CompiledLanguage>,
        code: &SharedString,
    ) -> Option<CodeBlockHighlighter> {
        let mut best: Option<usize> = None;
        for (ix, block) in self.blocks.iter().enumerate().rev() {
            if !Arc::ptr_eq(&block.language, language) || block.source.len() > code.len() {
                continue;
            }
            let same = block.source.len() == code.len()
                && (block.source.as_ptr() == code.as_ptr() || block.source == *code);
            if same {
                best = Some(ix);
                break;
            }
            if block.tree.is_some()
                && best.is_none_or(|best| self.blocks[best].source.len() < block.source.len())
                && code.starts_with(block.source.as_ref())
            {
                best = Some(ix);
            }
        }
        best.map(|ix| self.blocks.remove(ix))
    }

    fn put(&mut self, block: CodeBlockHighlighter) {
        self.blocks.push(block);
        let mut memory: usize = self.blocks.iter().map(CodeBlockHighlighter::memory).sum();
        while self.blocks.len() > 1
            && (self.blocks.len() > self.max_blocks || memory > self.max_memory)
        {
            memory -= self.blocks.remove(0).memory();
        }
    }
}

thread_local! {
    static KEPT_BLOCKS: RefCell<KeptBlocks> = RefCell::default();
}

/// Return the highlight styles for `code` in `lang` and `theme`. `complete`
/// indicates whether the block has finished growing (see
/// [`CodeBlock::is_complete`]).
///
/// Return empty styles for languages without a grammar. With a `waiter`, run
/// compilation as needed and all parsing and highlighting in the background
/// (see [`highlight_in_background`]). The code stays plain until compilation
/// finishes. Without a waiter, do all the work here.
///
/// [`CodeBlock::is_complete`]: gpui_base::text::CodeBlock::is_complete
pub(crate) fn highlight_code_block(
    lang: &str,
    code: &SharedString,
    complete: bool,
    theme: &Arc<super::HighlightTheme>,
    waiter: Option<&Waiter>,
) -> CodeBlockHighlights {
    let language = match waiter {
        None => compiled_language(lang),
        Some(waiter) => match compiled_language_now(lang, waiter) {
            Readiness::Ready(language) => language,
            Readiness::Pending => None,
        },
    };
    let Some(language) = language else {
        return CodeBlockHighlights::default();
    };
    if let Some(waiter) = waiter {
        return highlight_in_background(language, code, complete, theme, waiter);
    }
    KEPT_BLOCKS.with(|kept| {
        let mut kept = kept.borrow_mut();
        let mut block = match kept.take(&language, code) {
            Some(mut block) => {
                if block.waiter.is_none() {
                    block.waiter = waiter.cloned();
                }
                block.update(code);
                block
            }
            None => match CodeBlockHighlighter::new(language, code, waiter) {
                Some(block) => block,
                None => return CodeBlockHighlights::default(),
            },
        };
        let styles = block.styles(theme);
        kept.put(block);
        styles
    })
}

/// [`highlight_in_background`] shares the stored highlights for a code block
/// with the task that updates them.
struct BlockJob {
    /// The [`Waiter`] domain whose executor the task runs on, so that an
    /// application's blocks are its own.
    domain: u64,
    language: Arc<CompiledLanguage>,
    /// The code asked for last, in the theme asked for, and whether it was
    /// complete then.
    wanted: SharedString,
    theme: Arc<super::HighlightTheme>,
    complete: bool,
    /// The highlighter, while no task has it.
    highlighter: Option<CodeBlockHighlighter>,
    /// Whether a task is bringing the highlighting up to date.
    running: bool,
    /// The highlights the task made last.
    done: Option<Done>,
    /// Told when the task makes highlights.
    waiting: Vec<Sender<()>>,
    /// The memory the highlighter took when the task last let it go.
    memory: usize,
}

/// Highlights a task made.
struct Done {
    code: SharedString,
    theme: Arc<super::HighlightTheme>,
    /// Whether the code was highlighted from scratch, rather than bit by bit
    /// as it streamed in.
    from_scratch: bool,
    /// The [`ready_generation`] at which an injected language was not ready,
    /// if one wasn't.
    layers_pending: Option<u64>,
    styles: CodeBlockHighlights,
}

impl BlockJob {
    /// Whether the highlights made last are of the code asked for, in
    /// whichever theme.
    fn is_current(&self) -> bool {
        self.done.as_ref().is_some_and(|done| {
            done.code == self.wanted
                && (done.from_scratch || !self.complete)
                && done
                    .layers_pending
                    .is_none_or(|pending_at| pending_at == ready_generation())
        })
    }

    /// Whether the highlights made last are the ones asked for.
    fn is_up_to_date(&self) -> bool {
        self.is_current()
            && self
                .done
                .as_ref()
                .is_some_and(|done| Arc::ptr_eq(&done.theme, &self.theme))
    }

    /// Recolor the last highlights if only the theme changed and no task holds
    /// the highlighter. Look up the colors for each span now. A background task
    /// would leave the old colors on screen until it finished.
    fn recolored(&mut self) -> Option<CodeBlockHighlights> {
        if !self.is_current() {
            return None;
        }
        let highlighter = self.highlighter.as_mut()?;
        let done = self.done.as_mut()?;
        done.styles = highlighter.styles(&self.theme);
        done.theme = self.theme.clone();
        Some(done.styles.clone())
    }
}

/// Maximum number of bytes [`BackgroundBlocks::find`] looks past to account for
/// a closing fence's line break, indentation, and backticks or tildes.
const MAX_FENCE_START: usize = 16;

/// The code blocks [`highlight_in_background`] keeps, the most recently
/// used last.
struct BackgroundBlocks {
    blocks: Vec<Arc<Mutex<BlockJob>>>,
    max_blocks: usize,
    max_memory: usize,
}

impl Default for BackgroundBlocks {
    fn default() -> Self {
        Self {
            blocks: Vec::new(),
            max_blocks: MAX_KEPT_BLOCKS,
            max_memory: MAX_KEPT_MEMORY,
        }
    }
}

impl BackgroundBlocks {
    /// The block of `code`, or of the longest code it extends, made the most
    /// recently used. The code of a complete block doesn't grow, so longer
    /// code is most likely another block's, and a block that streams is taken
    /// before a complete one.
    ///
    /// Failing those, the block of `code` followed by the start of a closing
    /// fence. A fence that arrives in pieces shows in the code until it's
    /// whole, and the block keeps its highlights while the shorter code is
    /// highlighted.
    fn find(
        &mut self,
        domain: u64,
        language: &Arc<CompiledLanguage>,
        code: &SharedString,
    ) -> Option<Arc<Mutex<BlockJob>>> {
        // The index of the best block, whether it streams, and its length.
        let mut best: Option<(usize, (bool, usize))> = None;
        let mut fenced: Option<usize> = None;
        for (ix, block) in self.blocks.iter().enumerate().rev() {
            let block = block.lock().unwrap();
            if block.domain != domain || !Arc::ptr_eq(&block.language, language) {
                continue;
            }
            if block.wanted.len() > code.len() {
                if fenced.is_none()
                    && block.wanted.len() - code.len() <= MAX_FENCE_START
                    && block.wanted.starts_with(code.as_ref())
                    && block.wanted[code.len()..]
                        .chars()
                        .all(|char| matches!(char, '`' | '~' | ' ' | '\t' | '\r' | '\n'))
                {
                    fenced = Some(ix);
                }
                continue;
            }
            if block.wanted.len() == code.len()
                && (block.wanted.as_ptr() == code.as_ptr() || block.wanted == *code)
            {
                best = Some((ix, (true, code.len())));
                break;
            }
            let rank = (!block.complete, block.wanted.len());
            if best.is_none_or(|(_, best)| best < rank) && code.starts_with(block.wanted.as_ref()) {
                best = Some((ix, rank));
            }
        }
        let block = self.blocks.remove(best.map(|(ix, _)| ix).or(fenced)?);
        self.blocks.push(block.clone());
        Some(block)
    }

    /// Keeps `block`, and returns the least recently used blocks past the
    /// budget, down to it.
    fn put(&mut self, block: Arc<Mutex<BlockJob>>) -> Vec<Arc<Mutex<BlockJob>>> {
        self.blocks.push(block);
        let mut memory: usize = self
            .blocks
            .iter()
            .map(|block| block.lock().unwrap().memory)
            .sum();
        let mut evicted = Vec::new();
        while self.blocks.len() > 1
            && (self.blocks.len() > self.max_blocks || memory > self.max_memory)
        {
            let block = self.blocks.remove(0);
            memory -= block.lock().unwrap().memory;
            evicted.push(block);
        }
        evicted
    }
}

thread_local! {
    static BACKGROUND_BLOCKS: RefCell<BackgroundBlocks> = RefCell::default();
}

/// [`highlight_code_block`] off the calling thread.
///
/// Update the block's highlights on `waiter`'s executor.
/// [`highlight_code_block`] can do the same work on the calling thread.
///
/// Return the last highlights as pending until the task finishes. The latest
/// chunk of a streaming block stays plain and a new block has no highlights
/// yet. Process any chunks that arrived during the task together when it
/// finishes.
///
/// A block that streamed in is highlighted once more from scratch when it's
/// complete, so it ends up highlighted as if it arrived whole.
fn highlight_in_background(
    language: Arc<CompiledLanguage>,
    code: &SharedString,
    complete: bool,
    theme: &Arc<super::HighlightTheme>,
    waiter: &Waiter,
) -> CodeBlockHighlights {
    BACKGROUND_BLOCKS.with(|blocks| {
        let mut blocks = blocks.borrow_mut();
        let block = match blocks.find(waiter.domain, &language, code) {
            Some(block) => block,
            None => {
                let block = Arc::new(Mutex::new(BlockJob {
                    domain: waiter.domain,
                    language,
                    wanted: code.clone(),
                    theme: theme.clone(),
                    complete,
                    highlighter: None,
                    running: false,
                    done: None,
                    waiting: Vec::new(),
                    memory: 0,
                }));
                let evicted = blocks.put(block.clone());
                // Freeing a long block's trees takes milliseconds.
                if !evicted.is_empty() {
                    waiter.executor.spawn(async move { drop(evicted) }).detach();
                }
                block
            }
        };
        let mut job = block.lock().unwrap();
        job.wanted = code.clone();
        job.theme = theme.clone();
        job.complete = complete;
        if job.is_up_to_date()
            && let Some(done) = &job.done
        {
            return done.styles.clone();
        }
        if let Some(styles) = job.recolored() {
            return styles;
        }
        if !job.running {
            job.running = true;
            waiter
                .executor
                .spawn(bring_up_to_date(block.clone(), waiter.clone()))
                .detach();
        }
        let (ready, ready_rx) = gpui_base::async_util::unbounded::<()>();
        job.waiting.push(ready);
        let shown = job
            .done
            .as_ref()
            .map(|done| done.styles.clone())
            .unwrap_or_default();
        shown.pending_until(async move {
            _ = ready_rx.recv().await;
        })
    })
}

/// Highlights the code `job` asks for, until the highlights are the ones it
/// asks for.
async fn bring_up_to_date(job: Arc<Mutex<BlockJob>>, waiter: Waiter) {
    loop {
        let (language, code, theme, complete, highlighter) = {
            let mut job = job.lock().unwrap();
            (
                job.language.clone(),
                job.wanted.clone(),
                job.theme.clone(),
                job.complete,
                job.highlighter.take(),
            )
        };
        let highlighter = match highlighter {
            Some(mut highlighter) => {
                // Highlight complete code once from scratch. Appending first
                // would parse it twice when expanding a capped block.
                if complete && (highlighter.incremental || highlighter.source != code) {
                    highlighter.reset(&code);
                } else {
                    highlighter.update(&code);
                }
                Some(highlighter)
            }
            None => CodeBlockHighlighter::new(language, &code, Some(&waiter)),
        };
        let mut highlighter = match highlighter {
            Some(highlighter) => highlighter,
            None => {
                // Leave code plain without a parser.
                let mut job = job.lock().unwrap();
                job.done = Some(Done {
                    code,
                    theme,
                    from_scratch: true,
                    layers_pending: None,
                    styles: CodeBlockHighlights::default(),
                });
                job.running = false;
                for ready in job.waiting.drain(..) {
                    _ = ready.try_send(());
                }
                return;
            }
        };
        let styles = highlighter.styles(&theme);
        let mut job = job.lock().unwrap();
        job.done = Some(Done {
            code,
            theme,
            from_scratch: !highlighter.incremental,
            layers_pending: highlighter.layers_pending,
            styles,
        });
        job.memory = highlighter.memory();
        job.highlighter = Some(highlighter);
        for ready in job.waiting.drain(..) {
            _ = ready.try_send(());
        }
        if job.is_up_to_date() {
            job.running = false;
            return;
        }
    }
}

/// The time each `chunk`-byte chunk of `code[from..to]` takes to highlight,
/// streamed into the highlighting of `code[..from]`, with a waiter as in the
/// background or without one as on the calling thread.
#[cfg(test)]
pub(crate) fn time_streamed_chunks(
    lang: &str,
    code: &str,
    from: usize,
    to: usize,
    chunk: usize,
    waiter: Option<&Waiter>,
) -> (Vec<std::time::Duration>, [std::time::Duration; 4]) {
    let theme = super::HighlightTheme::default_dark();
    let language = compiled_language(lang).expect("a grammar");
    // The layers the code injects are compiled here, not in the background.
    for injected in ["markdown_inline", "javascript", "css"] {
        layer_query(injected);
    }
    let mut end = from;
    while !code.is_char_boundary(end) {
        end += 1;
    }
    let mut highlighter =
        CodeBlockHighlighter::new(language, &code[..end].to_string().into(), waiter)
            .expect("a parser");
    highlighter.styles(&theme);
    let mut times = Vec::new();
    let mut phases = [std::time::Duration::ZERO; 4];
    while end < to {
        end = (end + chunk).min(code.len());
        while !code.is_char_boundary(end) {
            end += 1;
        }
        let prefix = SharedString::from(code[..end].to_string());
        let start = std::time::Instant::now();
        highlighter.update(&prefix);
        std::hint::black_box(highlighter.styles(&theme));
        times.push(start.elapsed());
        for (total, phase) in phases.iter_mut().zip(highlighter.phases) {
            *total += phase;
        }
    }
    let chunks = times.len().max(1) as u32;
    (times, phases.map(|total| total / chunks))
}

/// Compiles the languages an application's code blocks wait for in the
/// background, and has them highlighted again when one is ready.
struct LanguageReady {
    waiter: Waiter,
    _repaint: gpui::Task<()>,
}

impl gpui::Global for LanguageReady {}

/// Has code blocks in `cx` wait for their languages off the UI thread, and
/// repaints the windows when one is ready.
pub(crate) fn init(cx: &mut gpui::App) {
    let (sender, ready) = gpui_base::async_util::unbounded::<()>();
    let repaint = cx.spawn(async move |cx| {
        while ready.recv().await.is_ok() {
            // One repaint for every language that is ready by now.
            while ready.try_recv().is_ok() {}
            // Code blocks highlighted while their language was not ready
            // are highlighted again.
            _ = cx.update(gpui_base::text::refresh_code_block_highlights);
        }
    });
    let waiter = Waiter::new(cx.background_executor().clone(), Some(sender));
    cx.set_global(LanguageReady {
        waiter,
        _repaint: repaint,
    });
}

/// The waiter to hand [`highlight_code_block`] in `cx`, when [`init`] ran.
pub(crate) fn language_ready_waiter(cx: &gpui::App) -> Option<Waiter> {
    cx.try_global::<LanguageReady>()
        .map(|ready| ready.waiter.clone())
}

#[cfg(test)]
mod tests;
