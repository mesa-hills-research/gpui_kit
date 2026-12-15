//! How much of the GPU this process is using, on the platforms that attribute
//! it per process without a vendor SDK or elevated privileges.
//!
//! Like CPU and memory usage, GPU usage covers this process alone. Device-wide
//! figures would vary with the compositor and other windows, which the
//! application can't control. Each platform measures usage differently. Where
//! none of these methods work, the HUD omits the reading.

#[cfg_attr(target_os = "macos", path = "gpu/macos.rs")]
#[cfg_attr(target_os = "windows", path = "gpu/windows.rs")]
#[cfg_attr(target_os = "linux", path = "gpu/linux.rs")]
#[cfg_attr(
    not(any(target_os = "macos", target_os = "windows", target_os = "linux")),
    path = "gpu/unsupported.rs"
)]
mod platform;

/// Samples GPU utilization.
///
/// [`new`] returns `None` if the platform has no GPU counter or the machine
/// doesn't publish one. For example, a Linux driver may omit the counter or a
/// GPU may provide no statistics. The HUD then omits the row. If a reading is
/// temporarily unavailable, [`sample`] returns `None` and the last reading
/// stays on screen.
///
/// [`new`]: GpuProbe::new
/// [`sample`]: GpuProbe::sample
pub(crate) struct GpuProbe(platform::Probe);

impl GpuProbe {
    pub(crate) fn new() -> Option<Self> {
        platform::Probe::new().map(Self)
    }

    /// The share of the wall clock the GPU spent on this process since the
    /// previous call, in `0..=100`.
    ///
    /// Several engines can run at once. Their combined busy time can exceed the
    /// elapsed time, so the result is capped at 100%.
    pub(crate) fn sample(&mut self) -> Option<f32> {
        self.0.sample().map(|percent| percent.clamp(0., 100.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A headless CI machine may have no accelerator. If a probe is available,
    /// it must report a percentage rather than a raw counter or a fraction.
    #[test]
    fn a_reading_is_a_percentage() {
        let Some(mut probe) = GpuProbe::new() else {
            return;
        };

        if let Some(percent) = probe.sample() {
            assert!(
                (0. ..=100.).contains(&percent),
                "{percent} is not a percentage"
            );
        }
    }
}
