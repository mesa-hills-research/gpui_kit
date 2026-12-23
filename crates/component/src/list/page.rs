use gpui::{Pixels, Size, px};

/// Finds the line that Page Down or Page Up goes to, in a list of `height`. It's as far from `from` as fits,
/// so one row of the last page stays in sight, and at least the next row.
///
/// `is_row` says whether a line is a row, and not a label or a separator. A row that isn't `enabled` is passed
/// over, in the same direction first.
pub(crate) fn page_from(
    from: usize,
    is_down: bool,
    height: Pixels,
    lines: &[Size<Pixels>],
    is_row: impl Fn(usize) -> bool,
    is_enabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    let count = lines.len();
    let ahead: Box<dyn Iterator<Item = usize>> = match is_down {
        true => Box::new(from + 1..count),
        false => Box::new((0..from).rev()),
    };
    let mut room = height - lines.get(from)?.height;
    let mut to = from;
    for line in ahead {
        room -= lines[line].height;
        if room < px(-0.5) && to != from {
            break;
        }
        if is_row(line) {
            to = line;
        }
    }
    nearest(to, is_down, count, |line| is_row(line) && is_enabled(line))
}

/// The first line from `from` on that `counts`, or without one the first on the other side of it.
pub(crate) fn nearest(
    from: usize,
    is_down: bool,
    count: usize,
    counts: impl Fn(usize) -> bool,
) -> Option<usize> {
    let mut lines: Box<dyn Iterator<Item = usize>> = match is_down {
        true => Box::new((from..count).chain((0..from).rev())),
        false => Box::new((0..(from + 1).min(count)).rev().chain(from + 1..count)),
    };
    lines.find(|line| counts(*line))
}
