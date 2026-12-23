//! The `test-support` feature exposes GPUI's test attribute as
//! `#[sitka_gpui::test]`.
//!
//! Use explicit imports in test modules. With `test-support` enabled,
//! `use sitka_gpui::*;` imports GPUI's `test` attribute and shadows the
//! built-in `#[test]` that the expansion needs.

use sitka_gpui::{AppContext as _, TestAppContext};

struct Counter(u32);

#[sitka_gpui::test]
fn entity_round_trip(cx: &mut TestAppContext) {
    let counter = cx.new(|_| Counter(1));
    counter.update(cx, |counter, _| counter.0 += 1);
    assert_eq!(counter.read_with(cx, |counter, _| counter.0), 2);
}

#[sitka_gpui::test]
async fn async_test_runs(cx: &mut TestAppContext) {
    let counter = cx.new(|_| Counter(0));
    cx.background_executor.run_until_parked();
    assert_eq!(counter.read_with(cx, |counter, _| counter.0), 0);
}

#[test]
fn ordinary_rust_test_keeps_the_builtin_attribute() {
    assert_eq!(
        sitka_gpui::size(sitka_gpui::px(12.), sitka_gpui::px(24.)).width,
        sitka_gpui::px(12.)
    );
}
