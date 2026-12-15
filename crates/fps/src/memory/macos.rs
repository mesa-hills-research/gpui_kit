//! Reads `ri_phys_footprint` through `proc_pid_rusage`. Activity Monitor shows
//! this value in the Memory column. Under memory pressure the kernel uses it to
//! decide which process to terminate (jetsam).
//!
//! The footprint counts dirty and compressed memory the task owns. Unlike
//! resident size, it excludes clean pages that other applications also map from
//! frameworks, the Metal stack, and drivers.
//!
//! `task_info(TASK_VM_INFO)` reports the same footprint, but the size of the
//! Mach structure `task_vm_info_data_t` serves as its version. Using it would
//! mean hard-coding a layout that has grown across releases. The
//! `proc_pid_rusage` flavors provide a stable public interface with versioned
//! layouts.

use std::mem::MaybeUninit;

pub(super) struct Probe {
    pid: libc::c_int,
}

impl Probe {
    pub(super) fn new() -> Option<Self> {
        let probe = Self {
            pid: std::process::id() as libc::c_int,
        };
        // All macOS versions provide the call, but it can refuse a request.
        // Check now so the HUD can treat the reading as missing rather than
        // zero.
        probe.read()?;
        Some(probe)
    }

    pub(super) fn sample(&mut self) -> Option<u64> {
        self.read()
    }

    /// `V2` is the oldest flavor with `ri_phys_footprint`. Later flavors
    /// support fewer systems and add only fields we don't use.
    fn read(&self) -> Option<u64> {
        let mut info = MaybeUninit::<libc::rusage_info_v2>::uninit();
        // SAFETY: `info` is a live buffer of exactly the layout `RUSAGE_INFO_V2`
        // names, which is the only thing the call writes through the pointer.
        let status = unsafe {
            libc::proc_pid_rusage(
                self.pid,
                libc::RUSAGE_INFO_V2,
                info.as_mut_ptr().cast::<libc::rusage_info_t>(),
            )
        };
        if status != 0 {
            return None;
        }
        // SAFETY: a zero return means the call filled the buffer.
        Some(unsafe { info.assume_init() }.ri_phys_footprint)
    }
}
