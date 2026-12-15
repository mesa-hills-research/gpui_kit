//! Reads `RssAnon` from `/proc/self/status`. It counts resident anonymous
//! memory, including the heap, thread stacks, and private anonymous mappings. It
//! excludes mapped files.
//!
//! `Private_Dirty` in `/proc/self/smaps_rollup` is closer to the counters on
//! macOS and Windows. But reading `smaps_rollup` locks the address space while
//! the kernel walks every mapping. A windowed application with the graphics
//! stack loaded has a few hundred mappings. A read took about 425 µs for
//! `smaps_rollup` and 5 µs for `status`.
//!
//! `Private_Dirty` also counts private file pages for relocations, `.data`, and
//! the GOT. Those account for a few megabytes and hardly change. Using
//! `RssAnon` avoids taking the address space lock twice a second just to count
//! them, which could distort the measurement.

use std::fs;

/// Per-process counters, including the resident set split by kind. Reading it
/// formats counters the kernel already holds, with no walk of the address space
/// behind it.
const STATUS: &str = "/proc/self/status";

/// The line carrying resident anonymous memory, as in `RssAnon:    118016 kB`.
/// Split out of `VmRSS` in 4.5, which is old enough not to need a fallback.
const ANONYMOUS: &str = "RssAnon:";

pub(super) struct Probe {
    _private: (),
}

impl Probe {
    pub(super) fn new() -> Option<Self> {
        // Check that the kernel publishes this line. Otherwise the HUD falls
        // back to the resident set instead of showing zero.
        read()?;
        Some(Self { _private: () })
    }

    pub(super) fn sample(&mut self) -> Option<u64> {
        read()
    }
}

/// The kernel labels all these memory counters `kB` and reports them in
/// kibibytes. We convert to bytes without parsing the unit.
fn read() -> Option<u64> {
    let status = fs::read_to_string(STATUS).ok()?;
    let value = status
        .lines()
        .find_map(|line| line.strip_prefix(ANONYMOUS))?;
    let kibibytes: u64 = value.split_whitespace().next()?.parse().ok()?;
    Some(kibibytes * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `RssAnon` excludes the file pages that can make the graphics stack
    /// dominate the resident set. It's part of the sum that makes up `VmRSS`,
    /// so we can check this relationship directly.
    #[test]
    fn anonymous_memory_is_a_part_of_the_resident_set() {
        let Some(anonymous) = read() else {
            return;
        };
        let status = fs::read_to_string(STATUS).expect("`read` just parsed this file");
        let resident: u64 = status
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))
            .and_then(|value| value.split_whitespace().next()?.parse().ok())
            .map(|kibibytes: u64| kibibytes * 1024)
            .expect("every kernel publishes VmRSS");

        assert!(anonymous > 0, "a live process owns anonymous memory");
        assert!(
            anonymous <= resident,
            "{anonymous} bytes anonymous cannot exceed {resident} bytes resident"
        );
    }
}
