use std::{
    f32::consts::TAU,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use anyhow::anyhow;
use capta::ErrorKind;
use gpui::{App, Subscription};
use smol::channel::{Sender, unbounded};

use super::{AudioFormat, AudioInput, AudioSink, SpeechError};

/// How much captured audio may wait for the app by default.
const DEFAULT_MAX_BACKLOG: Duration = Duration::from_secs(15);

/// The default microphone, through Capta. On Linux, recording needs PulseAudio
/// or PipeWire with `pipewire-pulse`. On Windows it uses WASAPI and on macOS
/// Core Audio.
///
/// The device opens in the background. The recognizer gets interleaved PCM
/// at the rate and channel count it requests.
///
/// Captured audio waits for the app's main thread to take it. If more than
/// [`Self::max_backlog`] piles up, because the app is busy for that long, the
/// session fails with [`SpeechError::Input`] rather than keep it all in memory
/// or lose some of it.
///
/// On macOS the application's `Info.plist` must describe why it uses the
/// microphone (`NSMicrophoneUsageDescription`), or the system refuses access
/// without asking.
#[derive(Debug, Clone)]
pub struct Microphone {
    max_backlog: Duration,
}

impl Default for Microphone {
    fn default() -> Self {
        Self {
            max_backlog: DEFAULT_MAX_BACKLOG,
        }
    }
}

impl Microphone {
    /// Set how much captured audio may wait for the app before the session
    /// fails, default 15 seconds.
    pub fn max_backlog(mut self, max_backlog: Duration) -> Self {
        self.max_backlog = max_backlog;
        self
    }
}

impl AudioInput for Microphone {
    fn start(
        &self,
        format: AudioFormat,
        sink: AudioSink,
        cx: &mut App,
    ) -> Result<Subscription, SpeechError> {
        #[cfg(target_os = "macos")]
        if super::system::macos::is_microphone_denied() {
            return Err(SpeechError::PermissionDenied);
        }

        Ok(self.start_with(format, sink, cx, |options, stream| {
            let audio = stream.clone();
            capta::open(
                options,
                move |samples, rate| audio.samples(samples, rate),
                move |error| stream.error(microphone_error(error)),
            )
            .map_err(microphone_error)
        }))
    }
}

impl Microphone {
    fn start_with<C: Send + 'static>(
        &self,
        format: AudioFormat,
        sink: AudioSink,
        cx: &mut App,
        open: impl FnOnce(&capta::Options, Stream) -> Result<C, SpeechError> + Send + 'static,
    ) -> Subscription {
        // Count the backlog in frames rather than messages, which vary in size.
        let (tx, rx) = unbounded();
        let backlog = Arc::new(Backlog::new(self.max_backlog));
        let stream = Stream {
            tx: tx.clone(),
            backlog: backlog.clone(),
        };

        // Opening can take three seconds, and dropping waits for the last
        // callback. Keep both off the UI thread, even if stop beats open.
        sink.opening.store(true, Ordering::Relaxed);
        let opening = smol::unblock(move || {
            let options = capta::Options {
                sample_rate: format.sample_rate(),
                ..Default::default()
            };
            let stop = stream.tx.clone();
            let capture = open(&options, stream)?;
            smol::spawn(async move {
                stop.closed().await;
                smol::unblock(move || drop(capture)).await;
            })
            .detach();
            Ok(())
        });

        let task = cx.spawn(async move |cx| {
            // Callbacks can arrive before open returns. Drain them only after
            // the state has reported that capture started.
            if let Err(error) = opening.await {
                cx.update(|cx| sink.error(error, cx));
                return;
            }
            cx.update(|cx| sink.apply(cx, move |state, cx| state.on_opened(format, cx)));
            let mut converter = None;
            let mut mono = Vec::new();
            while let Ok(first) = rx.recv().await {
                // Push what has queued up in one batch, so the state updates once.
                let mut error = None;
                for capture in
                    std::iter::once(first).chain(std::iter::from_fn(|| rx.try_recv().ok()))
                {
                    match capture {
                        Capture::Samples(samples, rate) => {
                            // When the system can't resample, Capta delivers the
                            // device rate for the lifetime of this capture.
                            converter.get_or_insert_with(|| Converter::new(rate, format));
                            backlog.take(samples.len());
                            mono.extend_from_slice(&samples);
                        }
                        Capture::Error(why) => {
                            error = Some(why);
                            break;
                        }
                    }
                }

                cx.update(|cx| {
                    if let Some(converter) = &mut converter {
                        let samples = converter.convert(&mono);
                        if !samples.is_empty() {
                            sink.push(samples, cx);
                        }
                    }
                    if let Some(error) = error {
                        sink.error(error, cx);
                    }
                });
                mono.clear();
            }
        });

        Subscription::new(move || {
            tx.close();
            drop(task);
        })
    }
}

fn microphone_error(error: capta::Error) -> SpeechError {
    map_error(error.kind(), error)
}

fn map_error(kind: ErrorKind, error: impl Into<anyhow::Error>) -> SpeechError {
    match kind {
        ErrorKind::NoDevice => SpeechError::NoInputDevice,
        ErrorKind::PermissionDenied => SpeechError::PermissionDenied,
        _ => SpeechError::input(error),
    }
}

enum Capture {
    Samples(Vec<f32>, u32),
    Error(SpeechError),
}

#[derive(Clone)]
struct Stream {
    tx: Sender<Capture>,
    backlog: Arc<Backlog>,
}

impl Stream {
    fn samples(&self, samples: &[f32], rate: u32) {
        let message = match self.backlog.admit(samples.len(), rate) {
            Admission::Send => Capture::Samples(samples.to_vec(), rate),
            Admission::Overflow => Capture::Error(SpeechError::input(anyhow!(
                "the app fell more than {:?} behind the microphone",
                self.backlog.limit
            ))),
            Admission::Failed => return,
        };
        _ = self.tx.try_send(message);
    }

    fn error(&self, error: SpeechError) {
        if self.backlog.fail() {
            _ = self.tx.try_send(Capture::Error(error));
        }
    }
}

/// The frames of `duration` at `rate`, at least one.
fn frames_in(duration: Duration, rate: u32) -> usize {
    ((duration.as_secs_f64() * rate as f64) as usize).max(1)
}

/// The captured audio that waits for the app, counted in frames, shared by the
/// audio thread and the app's task.
struct Backlog {
    limit: Duration,
    frames: AtomicUsize,
    /// Set once the stream has sent an overflow or an error, which ends the
    /// session, so that it sends nothing more.
    failed: AtomicBool,
}

/// Whether the audio thread may send what it captured.
#[derive(Debug, PartialEq)]
enum Admission {
    Send,
    /// The backlog is full. Report the overflow.
    Overflow,
    /// The stream already failed. Send nothing.
    Failed,
}

impl Backlog {
    fn new(limit: Duration) -> Self {
        Self {
            limit,
            frames: AtomicUsize::new(0),
            failed: AtomicBool::new(false),
        }
    }

    /// Count `frames` more as waiting, if they fit. The first that don't fit
    /// fail the stream.
    fn admit(&self, frames: usize, rate: u32) -> Admission {
        let max_frames = frames_in(self.limit, rate);
        if self.failed.load(Ordering::Acquire) {
            return Admission::Failed;
        }
        // Newer Rust renames `fetch_update` to `try_update`. The old name
        // still builds on the older compilers this crate supports.
        #[allow(deprecated)]
        let fits = self
            .frames
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |waiting| {
                waiting
                    .checked_add(frames)
                    .filter(|&total| total <= max_frames)
            })
            .is_ok();
        if fits {
            Admission::Send
        } else if self.fail() {
            Admission::Overflow
        } else {
            Admission::Failed
        }
    }

    /// Mark the stream failed, and return whether this call did.
    fn fail(&self) -> bool {
        !self.failed.swap(true, Ordering::AcqRel)
    }

    /// Count `frames` as taken by the app.
    fn take(&self, frames: usize) {
        self.frames.fetch_sub(frames, Ordering::AcqRel);
    }
}

/// Converts mono `f32` audio at the device rate to interleaved `i16` audio in
/// the recognizer's format, carrying state across chunks.
struct Converter {
    /// Source samples per output sample.
    step: f64,
    /// Position of the next output sample, in source samples, where `0.0` is
    /// the last sample of the previous chunk.
    position: f64,
    previous: f32,
    low_pass: Option<LowPass>,
    channels: usize,
}

impl Converter {
    fn new(source_rate: u32, format: AudioFormat) -> Self {
        let target_rate = format.sample_rate().max(1);
        let source_rate = source_rate.max(1);
        Self {
            step: source_rate as f64 / target_rate as f64,
            position: 1.,
            previous: 0.,
            // Downsampling folds everything above the new Nyquist rate back
            // into the band speech lives in, so that is filtered out first.
            low_pass: (source_rate > target_rate)
                .then(|| LowPass::new(target_rate as f32 * 0.45, source_rate as f32)),
            channels: format.channels().max(1) as usize,
        }
    }

    fn convert(&mut self, input: &[f32]) -> Vec<i16> {
        if input.is_empty() {
            return Vec::new();
        }
        let filtered;
        let input = match self.low_pass.as_mut() {
            Some(low_pass) => {
                filtered = input
                    .iter()
                    .map(|&x| low_pass.process(x))
                    .collect::<Vec<_>>();
                &filtered[..]
            }
            None => input,
        };

        let sample = |ix: usize| {
            if ix == 0 {
                self.previous
            } else {
                input[ix - 1]
            }
        };
        let last = input.len();
        let len = last as f64;
        let mut output = Vec::with_capacity(((len / self.step) as usize + 1) * self.channels);
        while self.position <= len {
            let ix = self.position.floor() as usize;
            let frac = (self.position - ix as f64) as f32;
            let next = sample((ix + 1).min(last));
            let value = sample(ix) * (1. - frac) + next * frac;
            let value = (value.clamp(-1., 1.) * i16::MAX as f32) as i16;
            output.extend(std::iter::repeat_n(value, self.channels));
            self.position += self.step;
        }
        self.position -= len;
        self.previous = input[input.len() - 1];
        output
    }
}

/// Two cascaded one-pole low-pass filters, 12 dB per octave.
struct LowPass {
    alpha: f32,
    stages: [f32; 2],
}

impl LowPass {
    fn new(cutoff: f32, sample_rate: f32) -> Self {
        Self {
            alpha: 1. - (-TAU * cutoff / sample_rate).exp(),
            stages: [0.; 2],
        }
    }

    fn process(&mut self, mut x: f32) -> f32 {
        for stage in &mut self.stages {
            *stage += self.alpha * (x - *stage);
            x = *stage;
        }
        x
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc, sync::mpsc, thread};

    use gpui::{AppContext as _, TestAppContext};

    use super::*;
    use crate::speech::{
        RecognitionSession, SpeechEvent, SpeechRecognizer, SpeechSink, SpeechState, SpeechStatus,
    };

    #[test]
    fn microphone_errors_keep_their_kind_or_cause() {
        assert!(matches!(
            map_error(ErrorKind::NoDevice, anyhow!("missing")),
            SpeechError::NoInputDevice
        ));
        assert!(matches!(
            map_error(ErrorKind::PermissionDenied, anyhow!("denied")),
            SpeechError::PermissionDenied
        ));
        // A bad rate fails before Capta tries the hardware.
        let options = capta::Options {
            sample_rate: 0,
            ..Default::default()
        };
        let error = capta::open(&options, |_, _| {}, |_| {}).unwrap_err();
        let SpeechError::Input(cause) = microphone_error(error.clone()) else {
            panic!("expected an input error");
        };
        assert_eq!(cause.downcast_ref::<capta::Error>(), Some(&error));
    }

    const TIMEOUT: Duration = Duration::from_secs(3);

    struct FakeInput(mpsc::Sender<Opened>);

    struct Opened {
        thread: thread::ThreadId,
        options: capta::Options,
        stream: Stream,
        proceed: mpsc::Sender<Result<(), SpeechError>>,
        closed: mpsc::Receiver<thread::ThreadId>,
    }

    struct FakeCapture(mpsc::Sender<thread::ThreadId>);

    impl Drop for FakeCapture {
        fn drop(&mut self) {
            _ = self.0.send(thread::current().id());
        }
    }

    impl AudioInput for FakeInput {
        fn start(
            &self,
            format: AudioFormat,
            sink: AudioSink,
            cx: &mut App,
        ) -> Result<Subscription, SpeechError> {
            let opened = self.0.clone();
            Ok(
                Microphone::default().start_with(format, sink, cx, move |options, stream| {
                    let (close, closed) = mpsc::channel();
                    let (proceed, result) = mpsc::channel();
                    opened
                        .send(Opened {
                            thread: thread::current().id(),
                            options: options.clone(),
                            stream,
                            proceed,
                            closed,
                        })
                        .unwrap();
                    result.recv_timeout(TIMEOUT).unwrap()?;
                    Ok(FakeCapture(close))
                }),
            )
        }
    }

    #[derive(Clone, Default)]
    struct Recognizer(Rc<RefCell<Vec<i16>>>);

    impl SpeechRecognizer for Recognizer {
        fn audio_format(&self) -> AudioFormat {
            AudioFormat::new(24_000, 2)
        }

        fn start(
            &self,
            sink: SpeechSink,
            cx: &mut App,
        ) -> Result<Box<dyn RecognitionSession>, SpeechError> {
            sink.ready(cx);
            Ok(Box::new(self.clone()))
        }
    }

    impl RecognitionSession for Recognizer {
        fn push_audio(&mut self, samples: &[i16], _: &mut App) {
            self.0.borrow_mut().extend_from_slice(samples);
        }

        fn finish(&mut self, _: &mut App) {}
    }

    #[gpui::test(iterations = 16)]
    async fn capture_follows_the_speech_session(cx: &mut TestAppContext) {
        // The blocking pool wakes GPUI when the device opens.
        cx.executor().allow_parking();
        let (open, opened) = mpsc::channel();
        let recognizer = Recognizer::default();
        let state = cx.new(|cx| {
            SpeechState::new(cx)
                .recognizer(recognizer.clone())
                .input(FakeInput(open))
        });
        let mut events = cx.events(&state);
        let ui = thread::current().id();

        // The recognizer is ready but the microphone can still fail to open.
        state.update(cx, |state, cx| state.start(cx));
        let capture = opened.recv_timeout(TIMEOUT).unwrap();
        cx.run_until_parked();
        assert!(events.try_recv().is_err());
        assert_eq!(
            cx.read(|cx| state.read(cx).status()),
            SpeechStatus::Connecting
        );
        capture
            .proceed
            .send(Err(SpeechError::NoInputDevice))
            .unwrap();
        cx.condition(&state, |state, _| state.status() == SpeechStatus::Idle)
            .await;
        assert!(matches!(
            events.try_recv(),
            Ok(SpeechEvent::Error(SpeechError::NoInputDevice))
        ));

        // Stop while the device opens. A late success still releases it.
        state.update(cx, |state, cx| state.start(cx));
        let capture = opened.recv_timeout(TIMEOUT).unwrap();
        state.update(cx, |state, cx| state.stop(cx));
        capture.proceed.send(Ok(())).unwrap();
        assert_ne!(capture.closed.recv_timeout(TIMEOUT).unwrap(), ui);
        cx.run_until_parked();
        assert!(matches!(events.try_recv(), Ok(SpeechEvent::Cancelled)));

        // First stop normally, then disconnect a device that delivers its native rate.
        for rate in [24_000, 48_000] {
            state.update(cx, |state, cx| state.start(cx));
            let capture = opened.recv_timeout(TIMEOUT).unwrap();
            assert_ne!(capture.thread, ui);
            assert_eq!(capture.options.sample_rate, 24_000);
            assert!(capture.options.device.is_none());
            capture
                .stream
                .samples(&vec![0.5; rate as usize * 80 / 1000], rate);
            cx.run_until_parked();
            assert!(events.try_recv().is_err());
            assert!(recognizer.0.borrow().is_empty());
            capture.proceed.send(Ok(())).unwrap();
            cx.condition(&state, |state, _| state.status() == SpeechStatus::Recording)
                .await;
            assert!(matches!(events.try_recv(), Ok(SpeechEvent::Started)));
            cx.read(|cx| {
                assert_eq!(state.read(cx).status(), SpeechStatus::Recording);
                assert_eq!(state.read(cx).levels().len(), 1);
            });
            assert_eq!(recognizer.0.borrow().len(), 3_840);
            assert_eq!(recognizer.0.borrow().last(), Some(&16_383));
            recognizer.0.borrow_mut().clear();

            if rate == 48_000 {
                // Deliver the last batch before the error.
                capture.stream.samples(&[0.5; 240], rate);
                capture
                    .stream
                    .error(map_error(ErrorKind::Disconnected, anyhow!("unplugged")));
                cx.run_until_parked();
                assert_eq!(recognizer.0.borrow().len(), 240);
                assert_eq!(cx.read(|cx| state.read(cx).status()), SpeechStatus::Idle);
                let Ok(SpeechEvent::Error(SpeechError::Input(error))) = events.try_recv() else {
                    panic!("expected a microphone error");
                };
                assert_eq!(error.to_string(), "unplugged");
            } else {
                state.update(cx, |state, cx| state.stop(cx));
                assert_eq!(
                    cx.read(|cx| state.read(cx).status()),
                    SpeechStatus::Stopping
                );
            }
            assert_ne!(capture.closed.recv_timeout(TIMEOUT).unwrap(), ui);
            if rate == 24_000 {
                state.update(cx, |state, cx| state.cancel(cx));
                assert!(matches!(events.try_recv(), Ok(SpeechEvent::Cancelled)));
            }
            assert!(events.try_recv().is_err());
        }
    }

    #[test]
    fn the_stream_fails_once_when_audio_piles_up() {
        let backlog = Backlog::new(Duration::from_secs(1));
        assert_eq!(backlog.admit(600, 1_000), Admission::Send);
        assert_eq!(backlog.admit(400, 1_000), Admission::Send);
        // What the app takes makes room again.
        backlog.take(500);
        assert_eq!(backlog.admit(500, 1_000), Admission::Send);
        // Past the limit the stream fails once and sends nothing more, even
        // after the app catches up.
        assert_eq!(backlog.admit(1, 1_000), Admission::Overflow);
        backlog.take(1_000);
        assert_eq!(backlog.admit(1, 1_000), Admission::Failed);
    }

    #[test]
    fn the_stream_sends_one_error_and_nothing_after_it() {
        let backlog = Backlog::new(Duration::from_secs(1));
        assert!(backlog.fail());
        assert!(!backlog.fail());
        assert_eq!(backlog.admit(1, 1_000), Admission::Failed);
    }

    #[test]
    fn the_backlog_counts_frames_at_the_device_rate() {
        assert_eq!(frames_in(Duration::from_secs(15), 48_000), 720_000);
        assert_eq!(frames_in(Duration::ZERO, 48_000), 1);
    }

    #[test]
    fn converter_keeps_rate_and_duplicates_channels() {
        let mut converter = Converter::new(16_000, AudioFormat::new(16_000, 2));
        let output = converter.convert(&[0., 0.5, -0.5]);
        assert_eq!(output, vec![0, 0, 16383, 16383, -16383, -16383]);
    }

    #[test]
    fn converter_downsamples_across_chunks() {
        let mut converter = Converter::new(48_000, AudioFormat::default());
        let total: usize = (0..10).map(|_| converter.convert(&[0.; 480]).len()).sum();
        // 100 ms at 48 kHz is 100 ms at 16 kHz, whatever the chunking.
        assert_eq!(total, 1_600);
    }

    #[test]
    fn converter_upsamples() {
        let mut converter = Converter::new(8_000, AudioFormat::default());
        let total: usize = (0..10).map(|_| converter.convert(&[0.; 80]).len()).sum();
        // The first output lands on the first input sample, so the half step
        // before it is never produced.
        assert_eq!(total, 1_599);
    }
}
