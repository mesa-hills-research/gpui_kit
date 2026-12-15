//! Streams a single long paragraph into a text view. Each iteration appends 16
//! bytes to a paragraph that starts at 20 KB or 80 KB. It waits for parsing to
//! finish in the background and draws the updated frame. Window draw time
//! measures the cost per frame.
//!
//! One version uses plain text. The other includes bold words and inline code
//! in every sentence.
//!
//! Run with `cargo bench -p mhr-gpui-kit-component --bench long_paragraph`.

use gpui::{
    AppContext as _, BenchAppContext, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, px,
};
use gpui_component::text::{TextView, TextViewState};

/// Generates a paragraph with at least 4 KB to stream after the initial `kb`
/// KB.
fn paragraph(kb: usize, markup: bool) -> String {
    let mut text = String::new();
    let mut sentence = 0;
    while text.len() < (kb + 4) * 1024 {
        if markup {
            text.push_str(&format!(
                "Sentence {sentence} has **bold words** and `code {sentence}` in it. "
            ));
        } else {
            text.push_str(&format!(
                "Sentence {sentence} has plain words and some more words in it. "
            ));
        }
        sentence += 1;
    }
    text
}

const CHUNK: usize = 16;

struct Answer {
    state: Entity<TextViewState>,
}

impl Render for Answer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(760.))
            .px(px(16.))
            .child(TextView::new(&self.state))
    }
}

/// Starts with `kb` KB of text and streams the remaining 4 KB or so.
fn stream_paragraph(kb: usize, markup: bool, cx: &mut BenchAppContext) {
    cx.update(gpui_component::init);
    let source = paragraph(kb, markup);
    let mut end = kb * 1024;
    let mut window = cx.add_empty_window();
    let answer = window.update(|window, cx| {
        window.replace_root(cx, |_, cx| Answer {
            state: cx.new(|cx| TextViewState::markdown(&source[..end], cx)),
        })
    });
    let state = cx.read(|cx| answer.read(cx).state.clone());
    cx.run_until_idle();

    cx.bench_iter(move |cx| {
        let next = (end + CHUNK).min(source.len());
        if next == end {
            // Once the paragraph is complete, further iterations measure
            // nothing. Each sample starts a new stream.
            return;
        }
        let chunk = source[end..next].to_string();
        end = next;
        cx.update(|cx| state.update(cx, |state, cx| state.push_str(&chunk, cx)));
        cx.run_until_idle();
    });
}

#[gpui::bench]
fn paragraph_20kb_with_markup(cx: &mut BenchAppContext) {
    stream_paragraph(20, true, cx);
}

#[gpui::bench]
fn paragraph_80kb_with_markup(cx: &mut BenchAppContext) {
    stream_paragraph(80, true, cx);
}

#[gpui::bench]
fn paragraph_20kb_plain(cx: &mut BenchAppContext) {
    stream_paragraph(20, false, cx);
}

#[gpui::bench]
fn paragraph_80kb_plain(cx: &mut BenchAppContext) {
    stream_paragraph(80, false, cx);
}

gpui::bench_group!(
    benches,
    paragraph_20kb_with_markup,
    paragraph_80kb_with_markup,
    paragraph_20kb_plain,
    paragraph_80kb_plain
);
gpui::bench_main!(benches);
