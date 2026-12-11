//! The observers `luna test` evaluates over a whole run (the WDM log, the
//! Nocash TTY, the DMA-discipline tally, the pooled audio, the trace
//! counters) are not in a save-state, and `load_state` drops every one of
//! them (they are `serde(skip)`: the loaded machine has none enabled). A
//! run split at a snapshot gives the same verdict inputs as a straight run
//! only if the branch carries what the first leg observed and enables the
//! observers again.
//!
//! This test is that proof. For one run from power-on to frame `T` with an
//! input script, it compares the observers of the STRAIGHT run with those of
//! a SPLIT run: leg one to `S` (a frame boundary, or an instruction boundary
//! inside the frame), its observers drained and kept, the machine saved; a
//! fresh emulator loads the state, enables the observers again, starts them
//! from the carried copy, replays the part of the script after `S`, and runs
//! on to `T`. A negative control on a synthetic ROM (WDM and active-display
//! VRAM DMA before and after `S`) shows that a branch which does not carry
//! the first leg's observers differs, so the comparison can fail.
//!
//! The synthetic test runs by default; the one over the public example ROMs
//! is ignored (about a minute in release):
//!
//! ```bash
//! LUNA_EXAMPLES_DIR=<examples folder> cargo test --release -p luna-api \
//!     --test state_resume_observers -- --ignored --nocapture
//! ```
//!
//! `LUNA_EXAMPLES_DIR` names the `examples` folder of an `OpenSNES` checkout
//! (each ROM two levels down); without it that test says so and passes.
//! Nothing of any game is read.

use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use luna_api::{DmaTraceEvent, Emulator, FRAME_STEP_BUDGET, InputEvent, InputScript};

/// The DMA trace ring `luna test` asks for.
const DMA_TRACE_CAP: usize = 1_000_000;
/// Room for the DSP write trace over the whole run.
const DSP_TRACE_CAP: usize = 1 << 22;
/// The end of the run, in frames.
const T: u64 = 150;
/// The snapshot frame.
const S: u64 = 60;
/// Instructions past frame `S` for the instruction-boundary case (less than
/// a frame, so no input event of the next frame is skipped).
const MID: u64 = 20_000;

/// `luna test`'s `DmaTally`, folded the same way.
#[derive(Default, Clone, PartialEq, Debug)]
struct Tally {
    unsafe_writes: u64,
    first_unsafe: Option<(u64, u16, u8, u16, u32)>,
    per_frame: BTreeMap<u64, u64>,
    overflowed: bool,
}

impl Tally {
    fn fold(&mut self, events: &[DmaTraceEvent]) {
        if events.len() >= DMA_TRACE_CAP {
            self.overflowed = true;
        }
        for e in events.iter().filter(|e| matches!(e.b_offset, 0x18 | 0x19)) {
            if !(e.blank || e.force_blank) {
                self.unsafe_writes += 1;
                self.first_unsafe.get_or_insert((
                    e.frame,
                    e.line,
                    e.channel,
                    e.vram_word,
                    e.src_full,
                ));
            }
            if !e.force_blank {
                *self.per_frame.entry(e.frame).or_default() += 1;
            }
        }
    }
}

/// Everything a verdict reads that accumulates from frame 0.
#[derive(Default, Clone, PartialEq, Debug)]
struct Seen {
    wdm: Vec<(u32, u8)>,
    nocash: Vec<u8>,
    dma: Tally,
    audio: Vec<(i16, i16)>,
    dsp_events: u64,
    mailbox_events: u64,
}

impl Seen {
    /// What `Pooled::drain` takes at each frame.
    fn drain_pooled(&mut self, em: &mut Emulator) {
        self.audio
            .extend(em.drain_audio(usize::MAX).expect("audio"));
        self.dma.fold(&em.take_dma_trace().expect("dma trace"));
    }

    /// What the end-of-run asserts take once.
    fn take_rest(&mut self, em: &mut Emulator) {
        self.wdm.extend(em.take_wdm_log().expect("wdm"));
        self.nocash.extend(em.take_nocash_log().expect("nocash"));
        self.dsp_events += em.take_dsp_trace().expect("dsp").len() as u64;
        self.mailbox_events += em.take_mailbox_log().expect("mailbox").len() as u64;
    }
}

/// What the run is judged on: the observers and the machine's end state.
#[derive(Clone, PartialEq, Debug)]
struct Outcome {
    seen: Seen,
    audio_hash: u64,
    picture: u64,
    wram: u64,
}

fn hash_of<H: Hash + ?Sized>(v: &H) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// Enable the observers as `run_one` does before it steps.
fn enable(em: &mut Emulator) {
    em.enable_dma_trace(DMA_TRACE_CAP).expect("dma trace");
    em.enable_wdm_log().expect("wdm");
    em.enable_nocash_log().expect("nocash");
    em.enable_dsp_trace(DSP_TRACE_CAP).expect("dsp trace");
    em.enable_mailbox_log().expect("mailbox");
}

fn script(events: &[(u64, u16)], after: u64) -> InputScript {
    let mut s = InputScript::new();
    s.extend(
        events
            .iter()
            .filter(|&&(f, _)| f > after)
            .map(|&(f, mask)| (f, InputEvent::Pad { port: 0, mask })),
    );
    s
}

/// The frame-by-frame driver of `luna test` (`drive_to` + `Pooled`): events
/// fire when their frame is reached, the pools drain at every boundary.
fn run_to(em: &mut Emulator, script: &mut InputScript, seen: &mut Seen, to: u64) {
    loop {
        let cur = em.frame_count().expect("frame");
        script.apply_due(em, cur).expect("script");
        seen.drain_pooled(em);
        if cur >= to {
            break;
        }
        if em.step_to_frame_bounded(cur + 1, 8 * FRAME_STEP_BUDGET) == 0 {
            break;
        }
    }
}

fn outcome(em: &mut Emulator, mut seen: Seen) -> Outcome {
    seen.drain_pooled(em);
    seen.take_rest(em);
    Outcome {
        audio_hash: hash_of(&seen.audio),
        picture: em.frame_hash(false).expect("picture"),
        wram: hash_of(&em.wram_snapshot().expect("wram")),
        seen,
    }
}

fn straight(boot: &dyn Fn() -> Emulator, events: &[(u64, u16)]) -> Outcome {
    let mut em = boot();
    enable(&mut em);
    let mut sc = script(events, 0);
    let mut seen = Seen::default();
    run_to(&mut em, &mut sc, &mut seen, T);
    outcome(&mut em, seen)
}

/// DMA trace events still in the ring at the last snapshot: non-zero only
/// when the snapshot is inside a frame (the ring is drained at each boundary).
static PENDING_AT_SNAPSHOT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// What the branch does about the first leg's observers.
#[derive(Clone, Copy, PartialEq)]
enum Branch {
    /// Enable them again and start from the first leg's copy.
    Carry,
    /// Enable them again, empty (the wrong way: the tail alone).
    Fresh,
    /// Leave them off (what a plain `load_state` leaves).
    Off,
}

/// Leg one to `S` (plus `mid` instructions when given), the snapshot, a
/// fresh machine, the rest. `None` when the instruction boundary crossed
/// into the next frame.
fn split(
    boot: &dyn Fn() -> Emulator,
    events: &[(u64, u16)],
    s_frame: u64,
    mid: Option<u64>,
    how: Branch,
) -> Option<Outcome> {
    let mut em = boot();
    enable(&mut em);
    let mut sc = script(events, 0);
    let mut seen = Seen::default();
    run_to(&mut em, &mut sc, &mut seen, s_frame);
    if let Some(n) = mid {
        em.step(n).expect("step");
        if em.frame_count().expect("frame") != s_frame {
            return None;
        }
    }
    // The copy of every observer at the snapshot, and the snapshot itself.
    let pending = em.take_dma_trace().expect("dma trace");
    PENDING_AT_SNAPSHOT.store(pending.len(), std::sync::atomic::Ordering::Relaxed);
    seen.dma.fold(&pending);
    seen.drain_pooled(&mut em);
    seen.take_rest(&mut em);
    let at = em.frame_count().expect("frame");
    let blob = em.save_state().expect("save");

    let mut branch = boot();
    branch.load_state(&blob).expect("load");
    if how != Branch::Off {
        enable(&mut branch);
    }
    let seen = if how == Branch::Carry {
        seen
    } else {
        Seen::default()
    };
    // The events up to `at` are in the machine: the cursor starts after them.
    let mut sc = script(events, at);
    let mut seen = seen;
    run_to(&mut branch, &mut sc, &mut seen, T);
    Some(outcome(&mut branch, seen))
}

/// Report what differs, by name.
fn diff(a: &Outcome, b: &Outcome) -> Vec<&'static str> {
    let mut d = Vec::new();
    let (x, y) = (&a.seen, &b.seen);
    for (name, same) in [
        ("wdm", x.wdm == y.wdm),
        ("nocash", x.nocash == y.nocash),
        (
            "dma.unsafe_writes",
            x.dma.unsafe_writes == y.dma.unsafe_writes,
        ),
        ("dma.first_unsafe", x.dma.first_unsafe == y.dma.first_unsafe),
        ("dma.per_frame", x.dma.per_frame == y.dma.per_frame),
        ("dma.overflowed", x.dma.overflowed == y.dma.overflowed),
        ("audio", x.audio == y.audio),
        ("dsp trace count", x.dsp_events == y.dsp_events),
        ("mailbox count", x.mailbox_events == y.mailbox_events),
        ("picture", a.picture == b.picture),
        ("wram", a.wram == b.wram),
    ] {
        if !same {
            d.push(name);
        }
    }
    d
}

// ---------------------------------------------------------------- synthetic

/// A 32 KB `LoROM`: the NMI counts frames at `$10`; the main loop reacts to
/// the counter. `WDM #1` at counters 30 and 100, `WDM #3` at 50 and 140 when
/// a button is held, a VRAM DMA in the middle of the active display at 40
/// and 110, a `$21FC` byte at 20 and 120.
fn synthetic_rom() -> Vec<u8> {
    // One reaction: when the counter (`$11`) equals `n`, run `then`.
    fn at(n: u8, then: &[u8]) -> Vec<u8> {
        let mut v = vec![
            0xAD,
            0x11,
            0x00,
            0xC9,
            n,
            0xD0,
            u8::try_from(then.len()).unwrap(),
        ];
        v.extend_from_slice(then);
        v
    }
    let init: Vec<u8> = vec![
        0x78, 0x18, 0xFB, // SEI CLC XCE
        0xC2, 0x10, // REP #$10 (X 16 bit, A stays 8 bit)
        0xA2, 0xFF, 0x1F, 0x9A, // LDX #$1FFF TXS
        0x9C, 0x00, 0x42, // STZ $4200
        0xA9, 0x8F, 0x8D, 0x00, 0x21, // forced blank
        0x9C, 0x10, 0x00, 0x9C, 0x11, 0x00, // counters
        0xA9, 0x0F, 0x8D, 0x00, 0x21, // screen on
        0xA9, 0x81, 0x8D, 0x00, 0x42, // NMI + auto-read
    ];
    let main = 0x8000 + u16::try_from(init.len()).unwrap();
    let dma: Vec<u8> = vec![
        0xA2, 0x00, 0x0C, 0xCA, 0xD0, 0xFD, // wait into the active display
        0xA9, 0x80, 0x8D, 0x15, 0x21, // VMAIN
        0x9C, 0x16, 0x21, 0x9C, 0x17, 0x21, // VMADD 0
        0xA9, 0x01, 0x8D, 0x00, 0x43, // DMAP0 = 1 (two registers)
        0xA9, 0x18, 0x8D, 0x01, 0x43, // BBAD0 = $18
        0xA9, 0x00, 0x8D, 0x02, 0x43, 0xA9, 0x80, 0x8D, 0x03, 0x43, // A1T0 = $8000
        0xA9, 0x00, 0x8D, 0x04, 0x43, // A1B0 = 0
        0xA9, 0x40, 0x8D, 0x05, 0x43, 0x9C, 0x06, 0x43, // DAS0 = $40
        0xA9, 0x01, 0x8D, 0x0B, 0x42, // MDMAEN
    ];
    let held_wdm: Vec<u8> = vec![0xAD, 0x18, 0x42, 0x0D, 0x19, 0x42, 0xF0, 0x02, 0x42, 0x03];
    let tty = |b: u8| vec![0xA9, b, 0x8D, 0xFC, 0x21];

    let mut code = init;
    // The loop head: wait for the NMI counter to move, then note it.
    code.extend_from_slice(&[
        0xAD, 0x10, 0x00, 0xCD, 0x11, 0x00, 0xF0, 0xF8, 0x8D, 0x11, 0x00,
    ]);
    code.extend(at(20, &tty(b'a')));
    code.extend(at(30, &[0x42, 0x01]));
    code.extend(at(40, &dma));
    code.extend(at(50, &held_wdm));
    code.extend(at(100, &[0x42, 0x01]));
    code.extend(at(110, &dma));
    code.extend(at(120, &tty(b'b')));
    code.extend(at(140, &held_wdm));
    code.extend_from_slice(&[0x4C, main as u8, (main >> 8) as u8]);
    assert!(code.len() < 0x400, "the main code overlaps the handler");

    let mut rom = vec![0u8; 0x8000];
    rom[..code.len()].copy_from_slice(&code);
    // The NMI handler at $8400: ack, count, return.
    let nmi = [0x48, 0xAD, 0x10, 0x42, 0xEE, 0x10, 0x00, 0x68, 0x40];
    rom[0x400..0x400 + nmi.len()].copy_from_slice(&nmi);
    for off in [0x7FEA, 0x7FFA] {
        rom[off] = 0x00;
        rom[off + 1] = 0x84;
    }
    rom[0x7FFC] = 0x00;
    rom[0x7FFD] = 0x80;
    let title = b"LUNA OBSERVERS PROOF ";
    rom[0x7FC0..0x7FC0 + title.len()].copy_from_slice(title);
    rom[0x7FD5] = 0x20;
    rom[0x7FD7] = 0x07;
    let sum: u32 = rom
        .iter()
        .enumerate()
        .filter(|(i, _)| !(0x7FDC..=0x7FDF).contains(i))
        .map(|(_, &b)| u32::from(b))
        .sum();
    let checksum = (sum & 0xFFFF) as u16;
    let complement = !checksum;
    rom[0x7FDC..0x7FE0].copy_from_slice(&[
        complement as u8,
        (complement >> 8) as u8,
        checksum as u8,
        (checksum >> 8) as u8,
    ]);
    rom
}

fn boot_synthetic() -> Emulator {
    let mut em = Emulator::new();
    em.load_rom_bytes(synthetic_rom()).expect("load rom");
    em
}

/// A button held across the snapshot (down at 40, up at 80), another press
/// after it (130).
const SYNTH_EVENTS: &[(u64, u16)] = &[(40, 0x8000), (80, 0), (130, 0x8000)];

#[test]
fn the_synthetic_rom_gives_the_same_verdict_inputs_split_or_straight() {
    let boot = boot_synthetic;
    let whole = straight(&boot, SYNTH_EVENTS);
    let s = &whole.seen;
    // The counters are non-zero, on both sides of the snapshot.
    assert_eq!(s.wdm.len(), 4, "four WDM hits: {:?}", s.wdm);
    assert_eq!(s.nocash, b"ab");
    assert!(s.dma.unsafe_writes > 0, "VRAM DMA in the active display");
    let frames: Vec<u64> = s.dma.per_frame.keys().copied().collect();
    assert!(
        frames.iter().any(|&f| f <= S) && frames.iter().any(|&f| f > S),
        "VRAM DMA on both sides of the snapshot: {frames:?}"
    );
    eprintln!(
        "synthetic: wdm {:?}, nocash {:?}, unsafe_writes {}, first {:?}, per_frame {:?}, dsp {} mailbox {}",
        s.wdm,
        s.nocash,
        s.dma.unsafe_writes,
        s.dma.first_unsafe,
        s.dma.per_frame,
        s.dsp_events,
        s.mailbox_events
    );

    // Frame 40 holds a VRAM DMA: a snapshot inside that frame, after the
    // burst, has its events still in the ring (drained only at boundaries).
    let inside_dma = [4_000u64, 8_000, 12_000, 16_000, 24_000]
        .into_iter()
        .find(|&n| {
            split(&boot, SYNTH_EVENTS, 40, Some(n), Branch::Carry).is_some()
                && PENDING_AT_SNAPSHOT.load(std::sync::atomic::Ordering::Relaxed) > 0
        })
        .expect("an instruction boundary after the DMA burst, in its frame");
    eprintln!(
        "a snapshot at frame 40 + {inside_dma} instructions holds {} DMA events in the ring",
        PENDING_AT_SNAPSHOT.load(std::sync::atomic::Ordering::Relaxed)
    );
    for (sf, mid) in [(S, None), (S, Some(3_000)), (40, Some(inside_dma))] {
        let what = mid.map_or_else(
            || format!("frame {sf} boundary"),
            |n| format!("frame {sf} + {n} instructions"),
        );
        let carried = split(&boot, SYNTH_EVENTS, sf, mid, Branch::Carry).expect("inside the frame");
        assert_eq!(
            diff(&whole, &carried),
            Vec::<&str>::new(),
            "{what}: carried"
        );
        assert_eq!(whole, carried, "{what}");

        // The negative controls: the proof can fail.
        let fresh = split(&boot, SYNTH_EVENTS, sf, mid, Branch::Fresh).unwrap();
        let d = diff(&whole, &fresh);
        eprintln!("{what}: observers not carried differ on {d:?}");
        for must in ["wdm", "nocash", "dma.unsafe_writes", "dma.per_frame"] {
            assert!(
                d.contains(&must),
                "{what}: not carrying must change {must}: {d:?}"
            );
        }
        let off = split(&boot, SYNTH_EVENTS, sf, mid, Branch::Off).unwrap();
        let d = diff(&whole, &off);
        eprintln!("{what}: observers left off differ on {d:?}");
        assert!(
            d.contains(&"wdm") && d.contains(&"dma.unsafe_writes"),
            "{what}: {d:?}"
        );
    }
}

// ------------------------------------------------------------- public ROMs

fn examples_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LUNA_EXAMPLES_DIR")?);
    dir.is_dir().then_some(dir)
}

/// Every `.sfc` with a `.sym` beside it, two folders down.
fn roms(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for group in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        for ex in std::fs::read_dir(group.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            for f in std::fs::read_dir(ex.path()).into_iter().flatten().flatten() {
                let p = f.path();
                if p.extension().is_some_and(|e| e == "sfc") && p.with_extension("sym").is_file() {
                    out.push(p);
                }
            }
        }
    }
    out.sort();
    out
}

/// A pad script on both sides of `S`, one event on `S` itself.
const ROM_EVENTS: &[(u64, u16)] = &[(25, 0x1000), (40, 0), (60, 0x8000), (90, 0x0100), (120, 0)];

#[test]
#[ignore = "runs the public OpenSNES example ROMs: cargo test --release -- --ignored"]
fn the_example_roms_give_the_same_verdict_inputs_split_or_straight() {
    let Some(dir) = examples_dir() else {
        eprintln!("no examples folder (LUNA_EXAMPLES_DIR): nothing to probe");
        return;
    };
    let roms = roms(&dir);
    let (mut splits, mut identical, mut different) = (0, 0, 0);
    let (mut with_unsafe, mut with_wdm, mut with_nocash, mut with_audio) = (0, 0, 0, 0);
    let mut failures = Vec::new();
    for rom in &roms {
        let name = rom.file_stem().unwrap().to_string_lossy().into_owned();
        let boot = || {
            let mut em = Emulator::new();
            em.load_rom(rom).expect("load rom");
            em
        };
        let whole = straight(&boot, ROM_EVENTS);
        with_unsafe += usize::from(whole.seen.dma.unsafe_writes > 0);
        with_wdm += usize::from(!whole.seen.wdm.is_empty());
        with_nocash += usize::from(!whole.seen.nocash.is_empty());
        with_audio += usize::from(whole.seen.audio.iter().any(|&s| s != (0, 0)));
        for mid in [None, Some(MID)] {
            let Some(got) = split(&boot, ROM_EVENTS, S, mid, Branch::Carry) else {
                eprintln!("skip  {name}: {mid:?} crossed the frame");
                continue;
            };
            splits += 1;
            let d = diff(&whole, &got);
            if d.is_empty() && whole == got {
                identical += 1;
            } else {
                different += 1;
                failures.push(format!("{name} {mid:?}: differs on {d:?}"));
            }
        }
        eprintln!(
            "{name}: unsafe_writes {} wdm {} nocash {}B audio {} samples",
            whole.seen.dma.unsafe_writes,
            whole.seen.wdm.len(),
            whole.seen.nocash.len(),
            whole.seen.audio.len()
        );
    }
    eprintln!(
        "{} ROMs ({with_unsafe} with unsafe_writes > 0, {with_wdm} with a WDM log, \
         {with_nocash} with a Nocash log, {with_audio} with sound), {splits} split runs \
         (frame {S} and frame {S} + {MID} instructions): {identical} identical, {different} different",
        roms.len()
    );
    assert!(failures.is_empty(), "{failures:#?}");
}
