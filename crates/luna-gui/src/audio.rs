//! Host audio output for the SNES APU.
//!
//! The APU generates a steady 32 kHz stereo sample stream (drained
//! through `luna_api::Emulator::drain_audio`). We connect that to the host
//! audio device via [cpal] and a lock-free SPSC ring buffer
//! (the `ringbuf` crate) so the audio callback thread can drain
//! samples without ever blocking on the emulation thread:
//!
//! ```text
//!   Emulation thread                                Audio callback
//! ────────────────────                              ──────────────
//!   Emulator::drain_audio → try_push
//!                            │
//!                            ▼
//!                       ┌─────────────┐
//!                       │  ringbuf    │
//!                       │  Producer   │
//!                       └─────────────┘
//!                            │
//!                            ▼
//!                       ┌─────────────┐
//!                       │  ringbuf    │
//!                       │  Consumer   │ → [`Resampler`] → device buffer
//!                       └─────────────┘
//! ```
//!
//! The host device's sample rate is usually 44.1 kHz or 48 kHz, not
//! 32.04 kHz. We request 32 040 Hz from cpal where supported; in every case a
//! 6-point cubic Hermite [`Resampler`] (Niemitalo 2009) sits between
//! the ring consumer and the device buffer. The resampler tracks a
//! sub-sample fractional position and steps it by
//! `32040 / device_rate` per output sample (nudged by the dynamic rate
//! control, see `apply_drc`) — well below the audible
//! stopband ripple of a naïve linear interpolator.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat, Stream, StreamConfig};
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer, Observer, Split};

/// Target SNES audio sample rate. The host stream is configured to
/// this rate when the device supports it.
pub(crate) const TARGET_SAMPLE_RATE: u32 = luna_api::SAMPLE_RATE_HZ;

/// Maximum number of stereo samples the SPSC ring can hold (~255 ms
/// at 32 kHz — comfortable safety margin against UI hitches without
/// adding too much latency).
pub(crate) const RING_CAPACITY: usize = 8_192;

/// Host audio output. Owns the cpal stream + a flag that flips on
/// first sample push; the consumer end of the SPSC ring lives inside
/// the cpal callback, and the producer end is handed to the dedicated
/// emulator thread (see `emu_thread.rs`).
pub(crate) struct AudioBackend {
    /// Held just to keep the stream alive — dropping the `Stream`
    /// stops the callback.
    _stream: Stream,
    /// Set by the cpal error callback when the stream dies (device
    /// unplugged, audio server restarted). Polled by the UI's
    /// `ensure_audio` to rebuild the stream.
    dead: Arc<AtomicBool>,
}

/// What [`AudioBackend::try_start`] returns — the backend itself, the
/// producer end of the SPSC ring (handed to the dedicated emu thread),
/// and the shared `primed` flag (also handed to the emu thread so it
/// can flip on first push, unblocking the cpal callback's gated
/// "emit silence until ready" branch).
pub(crate) struct AudioStreamArtifacts {
    pub backend: AudioBackend,
    pub producer: ringbuf::HeapProd<(i16, i16)>,
    pub primed: Arc<AtomicBool>,
}

impl AudioBackend {
    /// Whether the cpal stream has reported a fatal error since it
    /// started (the callback will never fire again).
    pub(crate) fn is_dead(&self) -> bool {
        self.dead.load(Ordering::Relaxed)
    }

    /// Try to start an audio stream on the default output device.
    /// Returns `None` (with a logged reason) if any setup step
    /// fails — emulation continues silently in that case.
    #[must_use]
    pub(crate) fn try_start(
        emu_shared: Arc<crate::emu_thread::EmuShared>,
        volume: Arc<AtomicU32>,
    ) -> Option<AudioStreamArtifacts> {
        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            eprintln!("luna-gui audio: no default output device — running silent");
            return None;
        };
        let default_cfg = match device.default_output_config() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("luna-gui audio: default_output_config failed: {e} — running silent");
                return None;
            }
        };
        // Pick the best matching config: target rate first, else
        // device default. Prefer higher-fidelity formats (F32 → I16 →
        // U8) so a device whose *default* is U8 (some PulseAudio /
        // ALSA configs) still picks I16/F32 when available.
        let mut config: StreamConfig = default_cfg.config();
        let mut chosen_format = default_cfg.sample_format();
        let format_rank = |fmt: SampleFormat| -> u8 {
            match fmt {
                SampleFormat::F32 => 3,
                SampleFormat::I16 => 2,
                SampleFormat::U8 => 1,
                _ => 0,
            }
        };
        if let Ok(supported) = device.supported_output_configs() {
            for c in supported {
                if c.channels() == 2
                    && c.min_sample_rate().0 <= TARGET_SAMPLE_RATE
                    && c.max_sample_rate().0 >= TARGET_SAMPLE_RATE
                    && format_rank(c.sample_format()) > format_rank(chosen_format)
                {
                    config = c
                        .with_sample_rate(cpal::SampleRate(TARGET_SAMPLE_RATE))
                        .config();
                    chosen_format = c.sample_format();
                }
            }
        }
        config.channels = 2;

        let rb = HeapRb::<(i16, i16)>::new(RING_CAPACITY);
        let (producer, mut consumer) = rb.split();
        let primed = Arc::new(AtomicBool::new(false));
        let primed_cb = primed.clone();
        // Death flag: flipped by the error callback so the UI can
        // notice a lost device and rebuild the stream.
        let dead = Arc::new(AtomicBool::new(false));
        let on_error = {
            let dead = dead.clone();
            move |err| {
                eprintln!("luna-gui audio error: {err} — marking stream dead");
                dead.store(true, Ordering::Release);
            }
        };

        let device_rate = config.sample_rate.0;
        let mut stage = OutputStage::new(device_rate);

        let stream_result = match chosen_format {
            SampleFormat::F32 => {
                let primed_inner = primed_cb;
                let emu_inner = emu_shared;
                let vol = volume;
                device.build_output_stream(
                    &config,
                    move |data: &mut [f32], _| {
                        fill_buffer_f32(
                            data,
                            &mut consumer,
                            &mut stage,
                            &primed_inner,
                            f32::from_bits(vol.load(Ordering::Relaxed)),
                        );
                        // Back-pressure: each callback drained samples
                        // from the ring → tell the emu thread it can
                        // push more (it parks on a full ring).
                        emu_inner.unpark_emu();
                    },
                    on_error,
                    None,
                )
            }
            SampleFormat::I16 => {
                let primed_inner = primed_cb;
                let emu_inner = emu_shared;
                let vol = volume;
                device.build_output_stream(
                    &config,
                    move |data: &mut [i16], _| {
                        fill_buffer_i16(
                            data,
                            &mut consumer,
                            &mut stage,
                            &primed_inner,
                            f32::from_bits(vol.load(Ordering::Relaxed)),
                        );
                        emu_inner.unpark_emu();
                    },
                    on_error,
                    None,
                )
            }
            SampleFormat::U8 => {
                let primed_inner = primed_cb;
                let emu_inner = emu_shared;
                let vol = volume;
                device.build_output_stream(
                    &config,
                    move |data: &mut [u8], _| {
                        fill_buffer_u8(
                            data,
                            &mut consumer,
                            &mut stage,
                            &primed_inner,
                            f32::from_bits(vol.load(Ordering::Relaxed)),
                        );
                        emu_inner.unpark_emu();
                    },
                    on_error,
                    None,
                )
            }
            other => {
                eprintln!("luna-gui audio: unsupported sample format {other:?} — running silent");
                return None;
            }
        };
        let stream = match stream_result {
            Ok(s) => s,
            Err(e) => {
                eprintln!("luna-gui audio: build_output_stream failed: {e} — running silent");
                return None;
            }
        };
        if let Err(e) = stream.play() {
            eprintln!("luna-gui audio: stream.play failed: {e} — running silent");
            return None;
        }
        eprintln!(
            "luna-gui audio: started ({:?}, {} Hz, 2 ch)",
            chosen_format, config.sample_rate.0
        );
        Some(AudioStreamArtifacts {
            backend: Self {
                _stream: stream,
                dead,
            },
            producer,
            primed,
        })
    }
}

/// Output-stage fade length, in device frames (~5 ms at 48 kHz): long
/// enough that a dropout enters and leaves silence without a step, short
/// enough not to be heard as a swell.
const FADE_FRAMES: f32 = 240.0;

/// After the input ring ran dry, the stage stays silent until the ring
/// holds this many samples again (~64 ms of input). Resuming on the first
/// sample that arrives makes a late producer flicker around "empty",
/// each flicker being a click; waiting turns it into one short, clean gap.
const REFILL_LEVEL: usize = RING_CAPACITY / 4;

/// Below this many queued samples (~32 ms of input) the emulator is
/// running behind the device clock and must catch up instead of sleeping.
pub(crate) const RING_LOW: usize = RING_CAPACITY / 8;

/// Whether a ring holding `occupied` samples is low enough that the
/// frame limiter must stop sleeping (see [`RING_LOW`]).
pub(crate) const fn ring_is_low(occupied: usize) -> bool {
    occupied < RING_LOW
}

/// What sits between the input ring and the device buffer: the DC
/// blocker, the [`Resampler`] and the underrun policy. Kept free of
/// `cpal` so a starved callback can be driven in a test.
pub(crate) struct OutputStage {
    resampler: Resampler,
    dc_blocker: DcBlocker,
    /// The ring ran dry and has not refilled to [`REFILL_LEVEL`] yet.
    refilling: bool,
    /// Gain applied to the output, ramped to 0 while refilling and back
    /// to 1 once playing.
    fade: f32,
    /// Last frame produced, held (and faded out) while refilling.
    last: (f32, f32),
}

impl OutputStage {
    pub(crate) fn new(device_rate: u32) -> Self {
        Self {
            resampler: Resampler::new(TARGET_SAMPLE_RATE, device_rate),
            // Sit a 5 Hz first-order high-pass between the SPSC ring and
            // the resampler. The SNES DSP accumulates slow DC drift through
            // echo feedback and per-voice mix rounding; left unchecked it
            // adds a barely-audible low rumble and consumes headroom that
            // could clip a transient. Corner well below any musical
            // content; -3 dB only at 5 Hz, slope 6 dB/oct.
            dc_blocker: DcBlocker::new(5.0, TARGET_SAMPLE_RATE),
            refilling: false,
            fade: 1.0,
            last: (0.0, 0.0),
        }
    }

    /// Whether the stage is currently silent because its input ran dry.
    #[cfg(test)]
    pub(crate) const fn is_refilling(&self) -> bool {
        self.refilling
    }

    /// Render `frames` device frames, handing each (left, right) to `sink`.
    pub(crate) fn render(
        &mut self,
        consumer: &mut ringbuf::HeapCons<(i16, i16)>,
        frames: usize,
        mut sink: impl FnMut(f32, f32),
    ) {
        apply_drc(consumer, &mut self.resampler);
        for _ in 0..frames {
            if self.refilling && consumer.occupied_len() >= REFILL_LEVEL {
                self.refilling = false;
            }
            if !self.refilling {
                let mut starved = false;
                let dc = &mut self.dc_blocker;
                self.last = self.resampler.pull(|| {
                    let next = pop_input(consumer).map(|s| dc.process(s));
                    starved |= next.is_none();
                    next
                });
                self.refilling = starved;
            }
            let target = if self.refilling { 0.0 } else { 1.0 };
            self.fade += (target - self.fade).clamp(-1.0 / FADE_FRAMES, 1.0 / FADE_FRAMES);
            sink(self.last.0 * self.fade, self.last.1 * self.fade);
        }
    }
}

fn fill_buffer_f32(
    data: &mut [f32],
    consumer: &mut ringbuf::HeapCons<(i16, i16)>,
    stage: &mut OutputStage,
    primed: &AtomicBool,
    gain: f32,
) {
    if !primed.load(Ordering::Relaxed) {
        data.fill(0.0);
        return;
    }
    let mut idx = 0;
    stage.render(consumer, data.len() / 2, |l, r| {
        data[idx] = l * gain;
        data[idx + 1] = r * gain;
        idx += 2;
    });
}

/// Dynamic rate control, run once per device callback: measure the input
/// ring's fill level and nudge the resampler step toward keeping it at
/// half capacity. A too-full ring (emulator ahead of the device clock)
/// raises the step so the callback consumes input faster — and vice
/// versa. Bounded to ±0.5 % so the pitch shift is inaudible. The
/// emulator keeps its own pace (the frame limiter in `emu_thread.rs`);
/// this makes audio consumption follow it, absorbing the slow drift
/// between the emulated frame rate and the audio-device clock (jgenesis DRC).
fn apply_drc(consumer: &ringbuf::HeapCons<(i16, i16)>, resampler: &mut Resampler) {
    let occupied = consumer.occupied_len() as f32;
    let target = (RING_CAPACITY / 2) as f32;
    // Proportional: ±half-capacity error maps to the full ±0.5 % range.
    let correction = (occupied - target) / RING_CAPACITY as f32 * 0.01;
    resampler.set_drc_correction(correction);
}

fn fill_buffer_i16(
    data: &mut [i16],
    consumer: &mut ringbuf::HeapCons<(i16, i16)>,
    stage: &mut OutputStage,
    primed: &AtomicBool,
    gain: f32,
) {
    if !primed.load(Ordering::Relaxed) {
        data.fill(0);
        return;
    }
    let mut idx = 0;
    stage.render(consumer, data.len() / 2, |l, r| {
        // The resampler works in normalised f32 [-1, 1]; round back
        // to i16. Clamp because the cubic Hermite interp can
        // mathematically overshoot by an LSB on extreme transients.
        data[idx] = (l * gain * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
        data[idx + 1] = (r * gain * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
        idx += 2;
    });
}

/// U8 device-format variant. cpal's u8 sample convention is offset-
/// binary: silence is `128` (`0x80`), the full positive scale is
/// `255`, and the full negative scale is `0`. Maps the resampled
/// `f32 ∈ [-1, 1]` into that range.
fn fill_buffer_u8(
    data: &mut [u8],
    consumer: &mut ringbuf::HeapCons<(i16, i16)>,
    stage: &mut OutputStage,
    primed: &AtomicBool,
    gain: f32,
) {
    if !primed.load(Ordering::Relaxed) {
        data.fill(0x80);
        return;
    }
    let mut idx = 0;
    stage.render(consumer, data.len() / 2, |l, r| {
        data[idx] = (l * gain).mul_add(128.0, 128.0).round().clamp(0.0, 255.0) as u8;
        data[idx + 1] = (r * gain).mul_add(128.0, 128.0).round().clamp(0.0, 255.0) as u8;
        idx += 2;
    });
}

/// Pull one stereo sample from the ring and normalise to f32 in
/// `[-1.0, 1.0]`. Returns `None` on an empty ring so the resampler
/// can hold its current sample rather than ramp toward zero.
fn pop_input(consumer: &mut ringbuf::HeapCons<(i16, i16)>) -> Option<(f32, f32)> {
    consumer
        .try_pop()
        .map(|(l, r)| (i16_to_f32(l), i16_to_f32(r)))
}

fn i16_to_f32(v: i16) -> f32 {
    <f32 as Sample>::from_sample(v)
}

// =============================================================================
// Resampler
// =============================================================================

/// Sample-rate converter from the SPC APU's fixed 32 kHz output to the
/// host device rate (typically 44.1 or 48 kHz). Uses **6-point cubic
/// Hermite interpolation** based on the closed-form polynomial fit
/// derived in Olli Niemitalo's *"Polynomial Interpolators for
/// High-Quality Resampling of Oversampled Audio"* (2009,
/// <https://yehar.com/blog/wp-content/uploads/2009/08/deip.pdf>),
/// section "6-point, 3rd-order Hermite".
///
/// Compared to the previous linear interpolator, 6-point cubic Hermite
/// has much lower passband ripple and lower aliasing energy above the
/// Nyquist of the source rate. At 32 k → 48 k (step ≈ 0.667), linear
/// interpolation aliases noticeably above ~ 10 kHz; the cubic version's
/// stopband is well below the SNES's own DAC noise floor.
///
/// State: a 6-sample circular history of the input stream plus a
/// fractional position `frac ∈ [0, 1)` that walks by `step =
/// source_rate / device_rate` per output sample. On `frac >= 1` we
/// rotate one new sample into the history; on input underrun we
/// stop rotating and keep emitting samples interpolated from the
/// last good window (graceful degradation rather than zero-output
/// click).
pub(crate) struct Resampler {
    /// Stereo history, oldest-first: indices `[y-2, y-1, y0, y1, y2, y3]`
    /// in Niemitalo's notation. `y0` and `y1` are the two samples
    /// straddling the current interpolation point; the other four are
    /// the neighbours needed by the cubic fit.
    history: [(f32, f32); 6],
    /// Fractional position between `history[2]` (= y0) and `history[3]`
    /// (= y1). `frac == 0` means "output exactly y0"; `frac` close to
    /// 1 means "output close to y1". Updated by adding `step` per pull.
    frac: f32,
    /// Per-output-sample step in input-sample units.
    /// `source_rate / device_rate`. For 32 k → 48 k → `≈ 0.667`.
    step: f32,
    /// Nominal `source/device` ratio. Dynamic rate control (DRC) warps
    /// `step` around this by ≤±0.5 % to lock the emulator's frame-
    /// production rate to the real audio-device clock (jgenesis
    /// `DynamicResamplingRate`), eliminating the slow drift/beat between
    /// the two ~60 Hz clocks. ≤0.5 % is inaudible pitch-wise.
    base_step: f32,
}

impl Resampler {
    pub(crate) fn new(source_rate: u32, device_rate: u32) -> Self {
        let base = source_rate as f32 / device_rate as f32;
        Self {
            history: [(0.0, 0.0); 6],
            frac: 0.0,
            step: base,
            base_step: base,
        }
    }

    /// Dynamic rate control: nudge the resample step around its nominal
    /// ratio by `correction` (clamped to ±0.5 %). Positive = consume the
    /// input ring faster (drain a too-full ring → emulator, paced by the
    /// ring, slows to match the device); negative = let the ring fill.
    pub(crate) fn set_drc_correction(&mut self, correction: f32) {
        let c = correction.clamp(-0.005, 0.005);
        self.step = self.base_step * (1.0 + c);
    }

    /// Closed-form 6-point cubic Hermite interpolation in one
    /// dimension. Coefficients `c0..c3` from Niemitalo 2009, evaluated
    /// via Horner's method. `x` is the fractional position between
    /// `y0` and `y1` (= `history[2]` and `history[3]`).
    #[inline]
    fn hermite6(ym2: f32, ym1: f32, y0: f32, y1: f32, y2: f32, y3: f32, x: f32) -> f32 {
        let c0 = y0;
        let c1 = (ym2 - y2).mul_add(1.0 / 12.0, (y1 - ym1) * (2.0 / 3.0));
        let c2 = ym2.mul_add(
            -(1.0 / 6.0),
            y3.mul_add(
                1.0 / 12.0,
                y2.mul_add(
                    -0.5,
                    y1.mul_add(5.0 / 3.0, ym1.mul_add(5.0 / 4.0, -(y0 * (7.0 / 3.0)))),
                ),
            ),
        );
        let c3 = (y0 - y1).mul_add(
            4.0 / 3.0,
            (ym2 - y3).mul_add(1.0 / 12.0, (y2 - ym1) * (7.0 / 12.0)),
        );
        (c3 * x + c2).mul_add(x, c1).mul_add(x, c0)
    }

    pub(crate) fn pull(&mut self, mut pop_input: impl FnMut() -> Option<(f32, f32)>) -> (f32, f32) {
        let h = &self.history;
        let l = Self::hermite6(h[0].0, h[1].0, h[2].0, h[3].0, h[4].0, h[5].0, self.frac);
        let r = Self::hermite6(h[0].1, h[1].1, h[2].1, h[3].1, h[4].1, h[5].1, self.frac);
        self.frac += self.step;
        // Subtract whole steps off `frac` until it sits in [0, 1). The
        // float-while is the standard resampler idiom — frac stays a
        // small fraction by construction, the comparison is exact for
        // the integer endpoint.
        #[allow(clippy::while_float)]
        while self.frac >= 1.0 {
            self.frac -= 1.0;
            // Shift oldest out, append newest. On underrun, repeat the
            // newest known sample — this keeps the cubic well-behaved
            // (no zero-jump) at the cost of a low-passed echo for the
            // duration of the dry spell.
            let next = pop_input().unwrap_or(self.history[5]);
            self.history[0] = self.history[1];
            self.history[1] = self.history[2];
            self.history[2] = self.history[3];
            self.history[3] = self.history[4];
            self.history[4] = self.history[5];
            self.history[5] = next;
        }
        (l, r)
    }
}

// =============================================================================
// DC offset filter
// =============================================================================

/// First-order IIR high-pass filter ("DC blocker"), applied to each
/// stereo channel independently before resampling. Standard difference
/// equation `y[n] = x[n] - x[n-1] + R · y[n-1]` with
/// `R = exp(-2π · fc / fs)`. A first-order Butterworth at the same
/// corner has the same magnitude response; this form is just one
/// formulation of it.
///
/// Rationale: the SNES DSP accumulates slow DC drift through echo
/// feedback (EFB factor < 1 but the feedback path's quantisation noise
/// is not zero-mean) and per-voice mix rounding. Left unchecked, the
/// drift consumes headroom that could otherwise hold a transient, and
/// adds a barely-audible low rumble that imaging-sensitive ears pick
/// up as "muddy bass." Filtering at 5 Hz keeps the entire musical
/// range untouched (slope is only -3 dB at 5 Hz, → -0.05 dB at 50 Hz).
pub(crate) struct DcBlocker {
    r: f32,
    x_prev_l: f32,
    y_prev_l: f32,
    x_prev_r: f32,
    y_prev_r: f32,
}

impl DcBlocker {
    pub(crate) fn new(cutoff_hz: f32, sample_rate: u32) -> Self {
        let r = (-2.0 * std::f32::consts::PI * cutoff_hz / sample_rate as f32).exp();
        Self {
            r,
            x_prev_l: 0.0,
            y_prev_l: 0.0,
            x_prev_r: 0.0,
            y_prev_r: 0.0,
        }
    }

    #[inline]
    pub(crate) fn process(&mut self, (l, r): (f32, f32)) -> (f32, f32) {
        let yl = self.r.mul_add(self.y_prev_l, l - self.x_prev_l);
        let yr = self.r.mul_add(self.y_prev_r, r - self.x_prev_r);
        self.x_prev_l = l;
        self.y_prev_l = yl;
        self.x_prev_r = r;
        self.y_prev_r = yr;
        (yl, yr)
    }
}

#[cfg(test)]
mod tests {
    use super::{DcBlocker, OutputStage, RING_CAPACITY, Resampler};
    use ringbuf::HeapRb;
    use ringbuf::traits::{Producer, Split};

    /// A 440 Hz sine, sample `n` of the 32 040 Hz stream, as the core
    /// would emit it.
    fn sine(n: usize) -> (i16, i16) {
        let v = (f64::from(n as u32) * 440.0 * std::f64::consts::TAU / 32_040.0).sin() * 16_000.0;
        (v as i16, v as i16)
    }

    /// Drive the output stage with callbacks of 480 frames (10 ms at
    /// 48 kHz); `feed(callback_index)` says how many input samples the
    /// producer manages to push before each one. Returns the output
    /// (left channel) and whether the stage ever went silent.
    fn drive(callbacks: usize, mut feed: impl FnMut(usize) -> usize) -> (Vec<f32>, bool) {
        let (mut prod, mut cons) = HeapRb::<(i16, i16)>::new(RING_CAPACITY).split();
        let mut stage = OutputStage::new(48_000);
        let mut next = 0usize;
        let mut out = Vec::new();
        let mut went_silent = false;
        for cb in 0..callbacks {
            for _ in 0..feed(cb) {
                if prod.try_push(sine(next)).is_ok() {
                    next += 1;
                }
            }
            stage.render(&mut cons, 480, |l, _| out.push(l));
            went_silent |= stage.is_refilling();
        }
        (out, went_silent)
    }

    fn max_step(v: &[f32]) -> f32 {
        v.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn the_limiter_catches_up_only_when_the_ring_is_nearly_dry() {
        assert!(super::ring_is_low(0));
        assert!(super::ring_is_low(super::RING_LOW - 1));
        assert!(!super::ring_is_low(super::RING_LOW));
        assert!(!super::ring_is_low(RING_CAPACITY / 2));
    }

    #[test]
    fn a_producer_on_time_never_silences_the_stage() {
        // 10 ms of output consumes 320.4 input samples: feed 321, after a
        // 100 ms head start.
        let (out, silent) = drive(300, |cb| if cb == 0 { 3_200 } else { 321 });
        assert!(!silent, "an on-time producer must never starve the stage");
        // A 440 Hz sine of 16 000/32 768 moves at most ~0.0282 per 48 kHz sample.
        assert!(
            max_step(&out[2_000..]) < 0.035,
            "step {}",
            max_step(&out[2_000..])
        );
    }

    #[test]
    fn a_producer_late_by_half_a_second_leaves_one_clean_gap_not_clicks() {
        // On time, then nothing for 50 callbacks (500 ms: the emulator was
        // descheduled), then on time again, flickering around empty on the way
        // back (a trickle of 40 samples per callback before the full rate).
        let (out, silent) = drive(300, |cb| match cb {
            0 => 3_200,
            1..=99 => 321,
            100..=149 => 0,
            150..=159 => 40,
            _ => 330,
        });
        assert!(silent, "the dry ring must have been noticed");
        // The ramp in and out of the gap is a step well below a click.
        assert!(max_step(&out) < 0.035, "step {}", max_step(&out));
        // The tail is playing again at full level.
        let tail_peak = out[out.len() - 2_000..]
            .iter()
            .fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(tail_peak > 0.4, "tail peak {tail_peak}");
        // And the gap is silent, not a held buzz.
        let quiet = out[(125 * 480)..(135 * 480)]
            .iter()
            .fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(quiet < 1e-3, "gap peak {quiet}");
    }

    #[test]
    fn a_trickle_does_not_flicker_the_stage_in_and_out() {
        // 40 samples per callback is far below the 320 the device eats:
        // the stage must stay silent until the ring has refilled, not
        // alternate between a few samples and silence.
        let (out, _) = drive(80, |cb| match cb {
            0 => 3_200,
            1..=9 => 321,
            _ => 40,
        });
        // From the moment the first dry callback starves it, the output
        // reaches silence and stays there until refill (never reached here).
        // Dry from about callback 20; 40 samples a callback reach the
        // 2 048 refill level only around callback 72.
        let tail = &out[30 * 480..65 * 480];
        assert!(tail.iter().all(|v| v.abs() < 1e-3), "output not silent");
    }

    #[test]
    fn resampler_step_is_below_one_when_upsampling() {
        // 32 k → 48 k: step = 0.667. Three output samples consume
        // two input samples on average.
        let r = Resampler::new(super::TARGET_SAMPLE_RATE, 48_000);
        assert!((r.step - 32_040.0 / 48_000.0).abs() < 1e-6);
    }

    #[test]
    fn resampler_input_rate_is_the_s_dsp_rate() {
        // The core produces 32 040 Hz; reading it as 32 000 would play
        // the stream 0.125 % flat.
        assert_eq!(super::TARGET_SAMPLE_RATE, 32_040);
    }

    #[test]
    fn resampler_consumes_one_input_per_step_at_44100() {
        // 32 k → 44.1 k, step ≈ 0.7256. 1000 output samples should
        // consume ~ 0.7256 × 1000 ≈ 725 inputs (within ±25 for the
        // initial priming).
        let mut r = Resampler::new(32_000, 44_100);
        let mut consumed = 0usize;
        for _ in 0..1000 {
            r.pull(|| {
                consumed += 1;
                Some((0.0, 0.0))
            });
        }
        assert!(
            (700..=750).contains(&consumed),
            "expected ~725 inputs consumed, got {consumed}",
        );
    }

    #[test]
    fn resampler_passes_dc_signal_unchanged_after_priming() {
        // A constant input must produce that same constant on the
        // output (post-priming). The 6-point Hermite formula is
        // exact for constants — its coefficients are derived such
        // that `c0 = y0` and all higher-order coefficients sum to
        // zero when all `yk` are equal.
        let mut r = Resampler::new(32_000, 48_000);
        let v = (0.42_f32, -0.17_f32);
        // Prime the history: 8 inputs is enough at step 0.667 since
        // 8 × 1.5 > 6 (the history window).
        for _ in 0..32 {
            r.pull(|| Some(v));
        }
        let out = r.pull(|| Some(v));
        assert!(
            (out.0 - v.0).abs() < 1e-5,
            "L: got {} expected {}",
            out.0,
            v.0
        );
        assert!(
            (out.1 - v.1).abs() < 1e-5,
            "R: got {} expected {}",
            out.1,
            v.1
        );
    }

    #[test]
    fn resampler_holds_on_underrun() {
        // Feed two known samples, then return None forever. The
        // history rotates the latest known sample into every new
        // slot on underrun, so once it propagates through the whole
        // 6-slot window the output settles on that value.
        let mut r = Resampler::new(32_000, 48_000);
        let mut count = 0;
        for _ in 0..200 {
            r.pull(|| {
                count += 1;
                if count <= 2 { Some((0.5, -0.5)) } else { None }
            });
        }
        let final_sample = r.pull(|| None);
        assert!((final_sample.0 - 0.5).abs() < 0.01);
        assert!((final_sample.1 - (-0.5)).abs() < 0.01);
    }

    #[test]
    fn dc_blocker_removes_pure_dc() {
        // Feed a constant non-zero signal. After many samples (well
        // past the filter's time constant ≈ 32 ms at fc=5 Hz, fs=32k),
        // the output must converge to ~ 0.
        let mut f = DcBlocker::new(5.0, 32_000);
        for _ in 0..32_000 {
            f.process((0.7, -0.3));
        }
        let out = f.process((0.7, -0.3));
        assert!(out.0.abs() < 1e-3, "L should be ≈ 0, got {}", out.0);
        assert!(out.1.abs() < 1e-3, "R should be ≈ 0, got {}", out.1);
    }

    #[test]
    fn dc_blocker_passes_passband_through_at_unit_gain() {
        // 1 kHz sine at 32 kHz is well above the 5 Hz corner; the
        // filter should pass it with essentially no amplitude change
        // and no phase distortion at this frequency.
        let mut f = DcBlocker::new(5.0, 32_000);
        let fs = 32_000.0_f32;
        let freq = 1_000.0_f32;
        // Run a few periods first to settle, then measure peak.
        for n in 0..96 {
            let t = n as f32 / fs;
            let s = (2.0 * std::f32::consts::PI * freq * t).sin();
            f.process((s, s));
        }
        let mut peak = 0.0_f32;
        for n in 96..(96 + 320) {
            let t = n as f32 / fs;
            let s = (2.0 * std::f32::consts::PI * freq * t).sin();
            let out = f.process((s, s));
            peak = peak.max(out.0.abs());
        }
        // Magnitude response at 1 kHz is ≈ 1.000 for fc=5 Hz; ≥ 0.99
        // after settling is comfortably within tolerance.
        assert!(peak > 0.99, "expected ≥ 0.99, got {peak}");
    }
}
