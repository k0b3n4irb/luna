//! Dedicated emulator thread, paced by a video-as-clock frame limiter.
//!
//! The thread shares the [`Emulator`] (`Arc<Mutex<Option<Emulator>>>`)
//! with the UI thread and drives it only through `luna-api`. It loops:
//!
//!   1. Acquire the emulator lock briefly,
//!   2. Step a short batch of CPU instructions,
//!   3. Drain as many audio samples as the cpal producer ring can take,
//!   4. When a PPU frame completed, publish it into the triple buffer
//!      the UI reads without taking the lock,
//!   5. Release the lock,
//!   6. If a frame completed, sleep until that frame's wall-clock
//!      deadline (the cart's real rate, `Emulator::frame_rate_hz`).
//!      Otherwise, if the ring was full, [`park`] until the cpal
//!      callback [`unpark`]s us (or 50 ms pass); else [`yield_now`].
//!
//! The frame limiter sets the pace. The audio ring only applies
//! back-pressure (no sample is dropped), and the resampler's dynamic
//! rate control in `audio.rs` absorbs the small difference between the
//! emulated rate and the audio device's clock. The UI's repaint cadence
//! has no influence on emulation speed.
//!
//! [`park`]: std::thread::park
//! [`unpark`]: std::thread::Thread::unpark
//! [`yield_now`]: std::thread::yield_now

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use luna_api::{BreakHit, DisplayFrame, Emulator};
use ringbuf::HeapProd;
use ringbuf::traits::{Observer, Producer};

/// Reclaimed audio-side state the emu thread hands back to the UI on
/// exit, so the next ROM's [`spawn`] can reuse the same cpal-bound
/// producer + the silence-gate flag.
pub(crate) type AudioReclaim = (HeapProd<(i16, i16)>, Arc<AtomicBool>);

/// State shared between the UI thread, the emu thread, and the cpal
/// A debugger step the emu thread runs while paused.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum DebugStep {
    /// One of the 65C816's (or the console's: a scanline, a frame).
    Cpu(luna_api::StepKind),
    /// One of the SPC700's.
    Spc(luna_api::SpcStepKind),
}

/// The most instructions one debugger step may run (a step out of a
/// routine that never returns ends there).
const STEP_KIND_LIMIT: u64 = 200_000_000;

/// callback. Cheaply clonable via `Arc<Self>`.
pub(crate) struct EmuShared {
    /// Set by the UI thread on ROM unload / app exit. The emu thread
    /// checks this every batch and exits its loop.
    pub shutdown: AtomicBool,
    /// Pause flag — flipped by the UI's Pause menu item. While set,
    /// the emu thread sleeps in a short `park_timeout` cycle.
    pub paused: AtomicBool,
    /// Handle to the emu thread, registered once at startup. The cpal
    /// callback calls `.unpark()` on this after consuming samples,
    /// waking the emu thread if it parked on a full producer ring.
    pub thread_handle: Mutex<Option<thread::Thread>>,
    /// `true` while ≥1 breakpoint is registered (issue #68). Synced by
    /// the UI after every registry mutation. Gates the run loop between
    /// the plain `step(BATCH)` hot path (unchanged pacing) and the
    /// break-aware `run_until_break(BATCH)` path — with no debugger in
    /// play the hot path is byte-identical to before.
    pub has_breakpoints: AtomicBool,
    /// Single-step request: number of instructions to execute while
    /// paused. The UI stores a count and `unpark_emu()`s; the emu
    /// thread's paused branch consumes it, steps, and republishes a
    /// framebuffer (the triple-buffer input lives on this thread).
    pub step_request: AtomicU32,
    /// Step-one-frame request while paused (same protocol as
    /// [`Self::step_request`]).
    pub step_frame_request: AtomicBool,
    /// The breakpoint hit that auto-paused the emu thread, for the UI
    /// to display (halt banner + disasm jump). Taken by the UI.
    pub last_break: Mutex<Option<BreakHit>>,
    /// A debugger step (Mesen2's step commands) to run while paused, queued
    /// by the Debugger window and served in the paused branch.
    pub step_kind_request: Mutex<Option<DebugStep>>,
    /// Raised by the Debugger window's Break to end a long step (a step
    /// out, a frame); cleared when the next step starts.
    pub step_interrupt: AtomicBool,
    /// Steps served so far: the Debugger window re-centres on the PC when
    /// it moves.
    pub steps_served: AtomicU64,
    /// A debugger step is running (the window shows the CPU as running
    /// and offers Break).
    pub stepping: AtomicBool,
    /// Hot audio hand-off: when the UI rebuilds the cpal stream (device
    /// reconnected, or one appearing after a silent start), it parks the
    /// fresh producer + primed gate here and raises
    /// [`Self::audio_swap_pending`]; the running emu thread adopts them
    /// at the top of its next loop iteration — no ROM reload needed.
    pub audio_swap: Mutex<Option<AudioReclaim>>,
    /// Cheap flag checked every batch so the hot path never touches
    /// [`Self::audio_swap`]'s mutex unless a swap is actually queued.
    pub audio_swap_pending: AtomicBool,
    /// Emulated frames per second over the last report window, in tenths
    /// (601 = 60.1 fps). Written once a second by the emu thread while it
    /// runs, read by the UI for the on-screen counter.
    pub fps_tenths: AtomicU32,
    /// The last report window ran below [`SLOW_PERCENT`] of the console's
    /// frame rate.
    pub slow: AtomicBool,
    /// PPU frame number of the last published picture: the NTSC video
    /// filter's burst phase follows its parity.
    pub frame: AtomicU64,
    /// Tap on the core's audio stream (before the cpal ring): `Some` while
    /// the GUI's "Record input" is on, so the take is the exact stream the
    /// core produced, whatever the host device or its pacing did.
    pub audio_tap: Mutex<Option<Vec<(i16, i16)>>>,
    /// Mirrors `audio_tap.is_some()`, so the hot path takes no lock when off.
    pub audio_tap_on: AtomicBool,
}

impl EmuShared {
    /// Append `samples` to the recording tap, if one is on.
    pub(crate) fn tap_audio(&self, samples: &[(i16, i16)]) {
        if samples.is_empty() || !self.audio_tap_on.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(mut g) = self.audio_tap.lock()
            && let Some(v) = g.as_mut()
        {
            v.extend_from_slice(samples);
        }
    }

    pub(crate) const fn new() -> Self {
        Self {
            shutdown: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            thread_handle: Mutex::new(None),
            has_breakpoints: AtomicBool::new(false),
            step_request: AtomicU32::new(0),
            step_frame_request: AtomicBool::new(false),
            last_break: Mutex::new(None),
            step_kind_request: Mutex::new(None),
            step_interrupt: AtomicBool::new(false),
            steps_served: AtomicU64::new(0),
            stepping: AtomicBool::new(false),
            audio_swap: Mutex::new(None),
            audio_swap_pending: AtomicBool::new(false),
            fps_tenths: AtomicU32::new(0),
            slow: AtomicBool::new(false),
            frame: AtomicU64::new(0),
            audio_tap: Mutex::new(None),
            audio_tap_on: AtomicBool::new(false),
        }
    }

    /// Wake the emu thread if it is currently parked. Called from the
    /// cpal audio callback every time it consumes samples (the emu
    /// thread parks on a full producer ring) and by the UI when it
    /// changes something the thread must notice (pause, step, audio
    /// swap).
    pub(crate) fn unpark_emu(&self) {
        if let Ok(g) = self.thread_handle.lock()
            && let Some(t) = g.as_ref()
        {
            t.unpark();
        }
    }
}

/// Spawn the emu thread. Returns its `JoinHandle` so the UI can `.join()`
/// on shutdown / ROM unload to ensure the thread has stopped using the
/// emulator before the UI replaces it. The `primed` flag is shared
/// with the cpal callback — the emu thread flips it on first push so
/// the callback's "silence until ready" gate opens.
///
/// `framebuffer_in` is the writer side of a triple buffer holding the
/// picture a screen shows (`Emulator::render_display_rgba`: 256 × (224 |
/// 239), or 512 × twice the rows for a frame drawn in hi-res, RGBA): the
/// emu thread publishes once per
/// emulated frame and the UI thread reads the latest one without any
/// lock, then uploads it to the GPU. This decouples the UI's repaint
/// cadence from the emulator mutex (which the emu thread holds for
/// the duration of each 1024-instruction batch).
///
/// A frame that was forced-blank (INIDISP bit 7) on every line is held
/// back at first — the UI keeps showing the previous frame, which
/// absorbs an isolated blank. When the run of blank frames reaches
/// `BLANK_HOLD_FRAMES` the black frame is published (a real transition).
/// `audio` is `None` when no output device could be opened — emulation
/// still runs (paced by the video-as-clock frame limiter alone) and the
/// APU output is discarded; a stream rebuilt later is adopted hot via
/// [`EmuShared::audio_swap`]. The emulator must never be held hostage by
/// the host's audio stack.
pub(crate) fn spawn(
    emu: Arc<Mutex<Option<Emulator>>>,
    shared: Arc<EmuShared>,
    audio: Option<AudioReclaim>,
    framebuffer_in: triple_buffer::Input<DisplayFrame>,
) -> JoinHandle<Option<AudioReclaim>> {
    thread::Builder::new()
        .name("luna-emu".into())
        .spawn(move || run(emu, shared, audio, framebuffer_in))
        .expect("failed to spawn luna-emu thread")
}

/// The `Arc<...>` params take ownership so the thread closure can move
/// them across the `spawn` boundary; pedantic flags them as "not
/// consumed" because the body only borrows, but a `&Arc` signature
/// would force every caller to outlive the thread, defeating the
/// owned-handle design.
#[allow(clippy::needless_pass_by_value)]
fn run(
    emu: Arc<Mutex<Option<Emulator>>>,
    shared: Arc<EmuShared>,
    mut audio: Option<AudioReclaim>,
    mut framebuffer_in: triple_buffer::Input<DisplayFrame>,
) -> Option<AudioReclaim> {
    const BATCH: usize = 1024;
    // Hold the last content frame across up to this many consecutive
    // full-frame forced-blank frames (absorbs the transient per-frame blanks
    // of double-buffered Super FX titles); a longer run is a real
    // transition/fade and is shown as black, like Mesen2.
    //
    // Two frames, not eight: hardware blanks the screen the moment the game
    // sets INIDISP bit 7, so every held frame is a picture the console does
    // not show. Kirby Super Star force-blanks for 31 consecutive frames
    // before its intro's next scene; at eight the display froze on the old
    // picture for ~130 ms and only then went black, which reads as a stutter
    // right at the cut. At two the freeze is ~33 ms — below what an eye
    // catches — and an isolated blank frame is still absorbed.
    //
    // Measured 2026-09-12 before lowering it: across Star Fox, Doom and
    // Stunt Race FX, in the intro and in gameplay, `frame_showed_content`
    // never reported a whole-frame blank, so the alternating-blank case the
    // eight was chosen for no longer reaches this policy (the per-frame
    // content latch counts a frame with ANY un-blanked line as content).
    const BLANK_HOLD_FRAMES: u32 = 2;

    if let Ok(mut g) = shared.thread_handle.lock() {
        *g = Some(thread::current());
    }
    eprintln!("luna-emu: started");

    // Diagnostic counters — log every second so we can tell whether
    // the emu thread is actually making progress when the user
    // reports a black screen.
    let mut last_report = Instant::now();
    let mut batches_since_report = 0u64;
    let mut samples_since_report = 0u64;
    let mut frames_since_report = 0u32;
    // The console's frame rate, as of the last frame produced.
    let mut nominal_hz = 60.0988_f64;
    // Wall-clock deadline for the next emulated frame (the frame-rate limiter).
    let mut next_frame_at = Instant::now();
    let mut ring_full_count = 0u64;

    // Last emulated frame_count we copied into the shared RGBA buffer.
    // We only refresh the shared buffer when the PPU's frame_count has
    // advanced, so we don't pay the conversion cost on every batch.
    let mut last_emu_frame: u64 = u64::MAX;
    // Consecutive full-frame forced-blank frames seen so far. A short run is a
    // transient double-buffer blank (Super FX) → hold the last content frame so
    // the screen doesn't strobe; a sustained run is a real transition/fade →
    // publish the black so it matches Mesen instead of freezing greyed.
    let mut blank_run: u32 = 0;
    // Set once the emulator panics: we stop stepping it (to avoid
    // re-panicking) but keep the thread alive so the UI stays responsive.
    let mut emu_dead = false;

    loop {
        if shared.shutdown.load(Ordering::Acquire) {
            break;
        }
        // Adopt a rebuilt cpal stream's producer + primed gate (device
        // reconnected, or one appearing after a silent start).
        if shared.audio_swap_pending.swap(false, Ordering::AcqRel)
            && let Ok(mut g) = shared.audio_swap.lock()
            && let Some(pair) = g.take()
        {
            eprintln!("luna-emu: adopting a rebuilt audio stream");
            audio = Some(pair);
        }
        if shared.paused.load(Ordering::Acquire) {
            // Debugger stepping (issue #68): while paused, the UI can queue
            // "step N instructions" / "step one frame" requests. They are
            // serviced HERE (not on the UI thread) because the framebuffer
            // triple-buffer input is owned by this thread — stepping and
            // republishing stay on the same path as normal running.
            let step_n = shared.step_request.swap(0, Ordering::AcqRel);
            let step_frame = shared.step_frame_request.swap(false, Ordering::AcqRel);
            let step_kind = shared
                .step_kind_request
                .lock()
                .ok()
                .and_then(|mut g| g.take());
            if let Some(kind) = step_kind.filter(|_| !emu_dead) {
                // A debugger step: bounded, and Break ends it early.
                shared.step_interrupt.store(false, Ordering::Release);
                shared.stepping.store(true, Ordering::Release);
                if let Ok(mut guard) = emu.lock()
                    && let Some(em) = guard.as_mut()
                {
                    let ran = match kind {
                        DebugStep::Cpu(k) => {
                            em.step_kind_interruptible(k, STEP_KIND_LIMIT, &shared.step_interrupt)
                        }
                        DebugStep::Spc(k) => {
                            em.step_spc_interruptible(k, STEP_KIND_LIMIT, &shared.step_interrupt)
                        }
                    };
                    match ran {
                        Ok(out) => {
                            if let Some(hit) = out.hit
                                && let Ok(mut g) = shared.last_break.lock()
                            {
                                *g = Some(hit);
                            }
                        }
                        Err(e) => {
                            eprintln!("luna-emu: EMULATOR PANIC during a debugger step — {e}");
                            emu_dead = true;
                        }
                    }
                    let cur = em.frame_count().unwrap_or(last_emu_frame);
                    last_emu_frame = cur;
                    if let Ok(rgba) = em.render_display_rgba() {
                        shared.frame.store(cur, Ordering::Release);
                        framebuffer_in.write(rgba);
                    }
                }
                shared.stepping.store(false, Ordering::Release);
                shared.steps_served.fetch_add(1, Ordering::AcqRel);
                continue;
            }
            if (step_n > 0 || step_frame) && !emu_dead {
                if let Ok(mut guard) = emu.lock()
                    && let Some(em) = guard.as_mut()
                {
                    let res = if step_frame {
                        em.step_until_frame(1_000_000).map(|_| ())
                    } else {
                        em.step(u64::from(step_n)).map(|_| ())
                    };
                    if let Err(e) = res {
                        let st = em.state();
                        eprintln!(
                            "luna-emu: EMULATOR PANIC during step at PB:PC=${:02X}:{:04X} — {e}",
                            st.cpu.pb, st.cpu.pc
                        );
                        emu_dead = true;
                    }
                    let cur = em.frame_count().unwrap_or(last_emu_frame);
                    last_emu_frame = cur;
                    // Republish so the user SEES the effect of the step
                    // (paused = inspecting; show the current PPU state).
                    if let Ok(rgba) = em.render_display_rgba() {
                        shared.frame.store(cur, Ordering::Release);
                        framebuffer_in.write(rgba);
                    }
                }
                continue; // more requests may already be queued
            }
            // The pause is not part of a rate: restart the report window
            // so the first second after resuming is measured on its own.
            last_report = Instant::now();
            frames_since_report = 0;
            batches_since_report = 0;
            samples_since_report = 0;
            thread::park_timeout(Duration::from_millis(50));
            continue;
        }

        let outcome = {
            let Ok(mut guard) = emu.lock() else {
                break;
            };
            let Some(em) = guard.as_mut() else {
                drop(guard);
                thread::park_timeout(Duration::from_millis(50));
                continue;
            };

            // Step a batch through the API. `Emulator::step` catches an
            // emulator panic and halts on STP internally; on a panic we
            // stop stepping (to avoid re-panicking) but keep the thread
            // alive so the UI stays responsive. The PB:PC is read back
            // from the API state snapshot for the freeze-debug log.
            //
            // With ≥1 breakpoint registered (issue #68) the batch goes
            // through `run_until_break` instead (same panic-catch +
            // instruction-accounting service level); on a hit we stash it
            // for the UI, auto-pause, and publish the halt frame. With no
            // debugger in play the hot path is unchanged.
            // A stopped S-CPU (`STP`) leaves the PPU, the APU and the
            // frame counter running (ares loops `idle()` on it): the batch
            // goes on through it, one idle tick per step.
            em.set_run_through_stp(true);
            let step_res: Result<u64, luna_api::ApiError> = if emu_dead {
                Ok(0)
            } else if shared.has_breakpoints.load(Ordering::Acquire) {
                em.run_until_break(BATCH as u64).map(|out| {
                    if let Some(hit) = out.hit {
                        if let Ok(mut g) = shared.last_break.lock() {
                            *g = Some(hit);
                        }
                        shared.paused.store(true, Ordering::Release);
                        if let Ok(rgba) = em.render_display_rgba() {
                            shared
                                .frame
                                .store(em.frame_count().unwrap_or(0), Ordering::Release);
                            framebuffer_in.write(rgba);
                        }
                    }
                    out.steps
                })
            } else {
                em.step(BATCH as u64)
            };
            let done: u64 = match step_res {
                Ok(n) => n,
                Err(e) => {
                    let st = em.state();
                    eprintln!(
                        "luna-emu: EMULATOR PANIC at PB:PC=${:02X}:{:04X} — {}",
                        st.cpu.pb, st.cpu.pc, e
                    );
                    emu_dead = true;
                    0
                }
            };

            // Audio (ring back-pressure): drain only as many
            // samples as the host ring can accept, so none are lost. If
            // the API queue still holds more afterwards, the ring (not
            // the queue) was the limiter → `full` → we park until cpal
            // consumes and unparks us.
            //
            // With no audio stream (`audio == None`) the APU output is
            // drained and discarded so the queue stays flat; pacing then
            // falls entirely to the video-as-clock frame limiter below.
            let mut ring_low = false;
            let (pushed, full) = if let Some((producer, primed)) = audio.as_mut() {
                let free = producer.vacant_len();
                let samples = em.drain_audio(free).unwrap_or_default();
                let pushed = samples.len() as u64;
                shared.tap_audio(&samples);
                for s in samples {
                    let _ = producer.try_push(s);
                }
                let full = em.audio_queue_len().unwrap_or(0) > 0;
                ring_low = crate::audio::ring_is_low(producer.occupied_len());
                // Open the cpal callback's silence gate the moment we have
                // pushed any sample at all. Without this, the callback
                // returns zeros forever, the SPSC ring stays full of the
                // initial burst, and the emu thread parks indefinitely.
                if pushed > 0 && !primed.load(Ordering::Relaxed) {
                    primed.store(true, Ordering::Release);
                }
                (pushed, full)
            } else {
                let samples = em.drain_audio(usize::MAX).unwrap_or_default();
                shared.tap_audio(&samples);
                (0, false)
            };

            // Framebuffer publication via the SAME API render path the
            // CLI/MCP use (`render_frame_rgba`) — so the GUI and CLI cannot
            // disagree on pixels. The hard part is the full-frame forced-blank:
            //   - a SUSTAINED blank is a real transition / fade / loading screen
            //     → show the black, like Mesen2 (holding the last content frame
            //     there froze it as a grey "stuck" screen — the original bug);
            //   - a TRANSIENT blank (1-few frames) is a double-buffered Super FX
            //     title swapping buffers; the visible frame is momentarily
            //     blank ~every other frame → publishing it would strobe the
            //     whole screen. So HOLD across short blank runs.
            // We tell them apart by run length: hold up to BLANK_HOLD_FRAMES
            // consecutive blanks, then publish the black once. (Verified
            // 2026-06-10: the CLI render path, which never held, shows
            // Williams→black→DOOM at full brightness — the core is correct.)
            // Frame-rate limiter signals (consumed outside the lock): whether a
            // full PPU frame completed this batch, and the cart's real-time rate.
            let mut frame_produced = false;
            let mut frame_hz = 60.0988_f64;
            let cur_frame = em.frame_count().unwrap_or(last_emu_frame);
            // A frame-count regression means the core was reset (or a new
            // ROM loaded): `reset` zeroes frame_count. The `emu_dead`
            // latch lives in this thread, so `Emulator::reset` cannot
            // clear it — without this, a core that panicked once stays
            // frozen forever and a subsequent `Reset` never reboots the
            // ROM (the reported Doom symptom). Clear the per-thread
            // latches so the reset actually resumes stepping.
            if last_emu_frame != u64::MAX && cur_frame < last_emu_frame {
                eprintln!(
                    "luna-emu: reset detected (frame {last_emu_frame} -> {cur_frame}); \
                     emu_dead was {emu_dead}, resuming"
                );
                emu_dead = false;
                blank_run = 0;
            }
            if cur_frame != last_emu_frame {
                last_emu_frame = cur_frame;
                frames_since_report += 1;
                frame_produced = true;
                frame_hz = em.frame_rate_hz();
                let publish = if em.frame_showed_content().unwrap_or(true) {
                    blank_run = 0;
                    true
                } else {
                    blank_run += 1;
                    // Publish the black exactly once, when the run crosses the
                    // threshold (a genuine transition); hold otherwise.
                    blank_run == BLANK_HOLD_FRAMES
                };
                if publish && let Ok(rgba) = em.render_display_rgba() {
                    // Lock-free publish into the triple buffer (moves
                    // `rgba`, no copy; the UI reads the latest contention-
                    // free).
                    shared.frame.store(cur_frame, Ordering::Release);
                    framebuffer_in.write(rgba);
                }
            }
            (done, pushed, full, frame_produced, frame_hz, ring_low)
        };

        let (_done, pushed, ring_full, frame_produced, frame_hz, ring_low) = outcome;
        batches_since_report += 1;
        samples_since_report += pushed;
        if ring_full {
            ring_full_count += 1;
        }

        if frame_produced {
            nominal_hz = frame_hz;
        }
        let report_window = last_report.elapsed();
        if report_window >= Duration::from_secs(1) {
            let rate = fps_tenths(frames_since_report, report_window);
            shared.fps_tenths.store(rate, Ordering::Relaxed);
            shared
                .slow
                .store(is_slow(rate, nominal_hz), Ordering::Relaxed);
            eprintln!(
                "luna-emu: {frames_since_report} fps, {batches_since_report} batches/s, \
                 {samples_since_report} samples/s ({:.1}/frame), ring_full×{ring_full_count}",
                samples_since_report as f64 / frames_since_report.max(1) as f64,
            );
            last_report = Instant::now();
            batches_since_report = 0;
            samples_since_report = 0;
            frames_since_report = 0;
            ring_full_count = 0;
        }

        // Frame-rate limiter (video-as-clock): cap the emu at the cart's real
        // rate so it cannot outrun the display. The old audio-as-clock loop let
        // the emu free-run to ~62 fps whenever the ring had space, so on a
        // ~60 Hz display ~2 frames/s were dropped → motion judder. Sleep (NOT
        // park_timeout — the cpal unpark would cut it short) until the frame's
        // wall-clock deadline; the audio ring + DRC absorb the small rate delta.
        if frame_produced {
            let period = Duration::from_secs_f64(1.0 / frame_hz);
            let now = Instant::now();
            if ring_low {
                // The sound ring is nearly dry: the emulator fell behind the
                // device clock (descheduled, or the machine is saturated).
                // The samples it did not make are lost for good, so do not
                // sleep to the deadline: run on, bounded by the ring (a
                // full one parks us), until the ring is back above its low
                // mark. Video runs briefly fast; a dropout is worse.
                next_frame_at = now + period;
            } else if now < next_frame_at {
                thread::sleep(next_frame_at - now);
                next_frame_at += period;
            } else {
                // Behind schedule (slow frame / startup): resync to avoid a
                // catch-up spiral that would run fast to "make up" time.
                next_frame_at = now + period;
            }
        } else if ring_full {
            thread::park_timeout(Duration::from_millis(50));
        } else {
            thread::yield_now();
        }
    }

    shared.fps_tenths.store(0, Ordering::Relaxed);
    shared.slow.store(false, Ordering::Relaxed);
    eprintln!("luna-emu: exiting");
    if let Ok(mut g) = shared.thread_handle.lock() {
        *g = None;
    }
    // Hand back the audio-side ownership (if any) so the next ROM's emu
    // thread can re-spawn with the same producer + primed gate. cpal's
    // consumer is held by the audio callback of the live stream, so the
    // producer must round-trip across ROM swaps.
    audio
}

/// Below this share of the console's frame rate the game is running slow.
const SLOW_PERCENT: f64 = 97.0;

/// Whether `rate_tenths` frames per second (in tenths) falls short of
/// [`SLOW_PERCENT`] of `nominal_hz`.
fn is_slow(rate_tenths: u32, nominal_hz: f64) -> bool {
    f64::from(rate_tenths) < nominal_hz * 10.0 * SLOW_PERCENT / 100.0
}

/// `frames` produced over `window`, as frames per second in tenths.
fn fps_tenths(frames: u32, window: Duration) -> u32 {
    let secs = window.as_secs_f64();
    if secs <= 0.0 {
        return 0;
    }
    (f64::from(frames) * 10.0 / secs).round() as u32
}

#[cfg(test)]
mod fps_tests {
    use super::*;

    #[test]
    fn a_rate_under_97_percent_of_the_console_is_slow() {
        // NTSC: 97 % of 60.0988 Hz is 58.30; PAL: 97 % of 50.007 is 48.51.
        assert!(is_slow(582, 60.0988));
        assert!(!is_slow(583, 60.0988));
        assert!(!is_slow(601, 60.0988));
        assert!(is_slow(485, 50.007));
        assert!(!is_slow(486, 50.007));
    }

    #[test]
    fn the_rate_is_frames_over_the_real_window_not_over_one_second() {
        assert_eq!(fps_tenths(60, Duration::from_secs(1)), 600);
        // The report fires a little after the second: 61 frames in
        // 1.015 s is still 60.1 fps, not 61.
        assert_eq!(fps_tenths(61, Duration::from_millis(1015)), 601);
        assert_eq!(fps_tenths(50, Duration::from_secs(1)), 500);
        assert_eq!(fps_tenths(0, Duration::from_secs(1)), 0);
        assert_eq!(fps_tenths(60, Duration::ZERO), 0);
    }
}

#[cfg(test)]
mod audio_tap_tests {
    use super::*;

    #[test]
    fn tap_collects_only_while_on() {
        let shared = EmuShared::new();
        shared.tap_audio(&[(1, 2)]);
        assert!(shared.audio_tap.lock().unwrap().is_none());
        *shared.audio_tap.lock().unwrap() = Some(Vec::new());
        shared.audio_tap_on.store(true, Ordering::Release);
        shared.tap_audio(&[(1, 2), (3, 4)]);
        shared.audio_tap_on.store(false, Ordering::Release);
        shared.tap_audio(&[(5, 6)]);
        let got = shared.audio_tap.lock().unwrap().take().unwrap();
        assert_eq!(got, vec![(1, 2), (3, 4)]);
    }
}
