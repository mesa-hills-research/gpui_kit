//! Reads `PrivateUsage` through `GetProcessMemoryInfo`. Task Manager shows this
//! process's private commit in the Commit size column.
//!
//! Private commit counts the pages this process requested from the memory
//! manager. It excludes image pages shared with other processes that map the
//! same DLLs, including the graphics stack in a windowed application.
//!
//! The private *working set* is closer to what the other platforms report. But
//! querying it page by page with `QueryWorkingSetEx` would require walking the
//! whole address space. Private commit also counts memory that has been paged
//! out but still belongs to the process.

use std::mem::size_of;

use windows::Win32::System::{
    ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
    Threading::GetCurrentProcess,
};

pub(super) struct Probe {
    _private: (),
}

impl Probe {
    pub(super) fn new() -> Option<Self> {
        // Check access now. Without `PROCESS_QUERY_INFORMATION` the call fails
        // and the HUD uses the resident set instead of showing zero.
        read()?;
        Some(Self { _private: () })
    }

    pub(super) fn sample(&mut self) -> Option<u64> {
        read()
    }
}

/// The call takes the shorter `PROCESS_MEMORY_COUNTERS`, and `cb` is what tells
/// it the buffer is in fact the longer structure that carries `PrivateUsage`.
/// The two share a prefix by definition, so the cast is the documented way to
/// ask for the extended counters.
fn read() -> Option<u64> {
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: size,
        ..Default::default()
    };
    // SAFETY: the pseudo handle from `GetCurrentProcess` needs no release, and
    // the buffer is live and described by the size passed alongside it.
    let read = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::from_mut(&mut counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            size,
        )
    };
    read.ok()?;
    Some(counters.PrivateUsage as u64)
}
