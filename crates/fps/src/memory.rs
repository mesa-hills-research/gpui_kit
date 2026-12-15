//! Measures the memory this process owns rather than all the pages it maps.
//!
//! On every platform the resident set that `sysinfo` reports includes read-only
//! pages from shared libraries. The graphics stack alone can account for most
//! of it. For example, with a proprietary driver and Mesa both loaded, a window
//! maps a shader compiler, a GL core, and several driver libraries.
//!
//! That can add a few hundred megabytes of code to the total. The process
//! didn't allocate this memory and can't release it. Other windows map the same
//! pages, so even starting another program can change the reading.
//!
//! Instead, each backend uses the counter you'd see in Activity Monitor, Task
//! Manager, or `top`. These estimate how much memory the system would reclaim if
//! this process exited. The platforms account for private and dirty memory
//! differently, so their results won't agree byte for byte.

#[cfg_attr(target_os = "macos", path = "memory/macos.rs")]
#[cfg_attr(target_os = "windows", path = "memory/windows.rs")]
#[cfg_attr(target_os = "linux", path = "memory/linux.rs")]
#[cfg_attr(
    not(any(target_os = "macos", target_os = "windows", target_os = "linux")),
    path = "memory/unsupported.rs"
)]
mod platform;

/// Samples this process' private memory.
///
/// If the platform has no such counter, [`new`] returns `None` and the caller
/// falls back to the less precise resident set.
///
/// [`new`]: MemoryProbe::new
pub(crate) struct MemoryProbe(platform::Probe);

impl MemoryProbe {
    pub(crate) fn new() -> Option<Self> {
        platform::Probe::new().map(Self)
    }

    /// Private memory, in bytes, or `None` for a reading that is momentarily
    /// unavailable.
    pub(crate) fn sample(&mut self) -> Option<u64> {
        self.0.sample()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much anonymous memory the reading has to move by to prove its unit.
    const BALLAST: usize = 64 * 1024 * 1024;

    /// The probe may be unavailable, but when present it must report bytes.
    /// Linux supplies kibibytes while the other two platforms supply bytes.
    ///
    /// A small test binary can use well under a megabyte, so a fixed minimum
    /// would tell us little. Instead we allocate a known amount and check how
    /// much the reading grows. A reading in kibibytes would grow by about a
    /// thousandth of the allocation and one in pages by about a
    /// four-thousandth.
    #[test]
    fn a_reading_follows_what_the_process_allocates_in_bytes() {
        let Some(mut probe) = MemoryProbe::new() else {
            return;
        };
        let Some(before) = probe.sample() else {
            return;
        };

        // Touched a page at a time, because two of the three counters move only
        // once the pages are faulted in rather than when they are reserved.
        let mut ballast = vec![0u8; BALLAST];
        for page in ballast.chunks_mut(4096) {
            page[0] = 1;
        }

        let after = probe.sample().expect("the probe just answered");
        // Held live across the reading, so nothing can free or elide it first.
        std::hint::black_box(&ballast);

        // Half the allocation is enough to distinguish the units and leaves
        // room for the process to free other memory between readings.
        assert!(
            after.saturating_sub(before) > BALLAST as u64 / 2,
            "{before} -> {after} did not follow {BALLAST} bytes of ballast"
        );
    }
}
