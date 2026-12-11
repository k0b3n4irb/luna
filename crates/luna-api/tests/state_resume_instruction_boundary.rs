//! A save state taken at an INSTRUCTION boundary in the middle of a frame
//! (not at a frame end) resumes identically: the picture of every frame,
//! the whole audio stream, WRAM, VRAM, CGRAM, OAM, ARAM, the DSP
//! registers, the CPU registers, the clocks and the beam.
//!
//! `luna ticks --save-state-at` / `--load-state` rest on it: a tick's
//! arrival is an instruction boundary where the scheduler, the DMA / HDMA
//! state, the beat position, the coprocessor clocks and the APU's
//! cycle-stepped state are all in flight.
//!
//! Ignored by default (it runs the public `OpenSNES` example ROMs, which
//! live in the neighbouring repository, about a minute in release):
//!
//! ```bash
//! cargo test --release -p luna-api --test state_resume_instruction_boundary \
//!     -- --ignored --nocapture
//! ```
//!
//! The ROMs come from the folder `LUNA_EXAMPLES_DIR` names (the `examples`
//! folder of an `OpenSNES` checkout, each ROM with its `.sym` two levels
//! down); without it the test says so and passes. Nothing of any game is
//! read.

use std::path::{Path, PathBuf};

use luna_api::Emulator;

/// Frames compared after the boundary.
const FRAMES: u64 = 90;
/// Instruction budget of one frame, as the front-ends use it.
const BUDGET: u64 = luna_api::FRAME_STEP_BUDGET;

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

fn boot(rom: &Path) -> Emulator {
    let mut em = Emulator::new();
    em.load_rom(rom).expect("load rom");
    em.load_symbols(&rom.with_extension("sym"))
        .expect("load sym");
    em
}

/// Everything that must agree, as named byte strings.
type Snapshot = Vec<(&'static str, Vec<u8>)>;

/// One frame: the picture hash, the audio, the snapshot.
type FrameOut = (u64, Vec<(i16, i16)>, Snapshot);

/// A way to reach an instruction boundary: `false` when it never comes.
type Reach = Box<dyn Fn(&mut Emulator) -> bool>;

fn snapshot(em: &Emulator) -> Snapshot {
    let c = em.cpu_state().expect("cpu");
    // `stack_low` is an observer outside the state: left out.
    let cpu = format!(
        "{:04x} {:04x} {:04x} {:04x} {:02x}:{:04x} {:02x} {:04x} {:02x} {} {} {}",
        c.a, c.x, c.y, c.sp, c.pb, c.pc, c.db, c.dp, c.p, c.e, c.stopped, c.waiting
    );
    let spc = format!("{:?}", em.spc700_state().expect("spc"));
    let clocks = format!(
        "{} {:?} {}",
        em.master_clock().expect("clock"),
        em.beam().expect("beam"),
        em.frame_count().expect("frame")
    );
    let cgram: Vec<u8> = em
        .peek_cgram()
        .expect("cgram")
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    vec![
        ("cpu", cpu.into_bytes()),
        ("spc700", spc.into_bytes()),
        ("clocks+beam", clocks.into_bytes()),
        ("wram", em.wram_snapshot().expect("wram")),
        ("vram", em.peek_vram(0, 0x1_0000).expect("vram")),
        ("cgram", cgram),
        ("oam", em.peek_oam().expect("oam")),
        ("aram", em.peek_aram(0, 0x1_0000).expect("aram")),
        ("dsp", em.dsp_registers().expect("dsp").to_vec()),
    ]
}

/// One frame of `em`: its picture hash, its audio, then the snapshot.
fn frame(em: &mut Emulator) -> FrameOut {
    em.step_until_frame(BUDGET).expect("frame");
    let hash = em.frame_hash(false).expect("hash");
    let audio = em.drain_audio(usize::MAX).expect("audio");
    (hash, audio, snapshot(em))
}

/// Save at the boundary `reach` leaves `em` on, then compare the straight
/// run with the resumed one. `Err` names the first component that differs.
fn probe(rom: &Path, reach: &dyn Fn(&mut Emulator) -> bool) -> Result<(), String> {
    let mut straight = boot(rom);
    if !reach(&mut straight) {
        return Err("the boundary was not reached".into());
    }
    // The samples already produced and not yet drained are the observer's,
    // not the machine's: a state does not carry them. Both runs start the
    // comparison from an empty queue.
    straight
        .drain_audio(usize::MAX)
        .map_err(|e| e.to_string())?;
    let blob = straight.save_state().map_err(|e| e.to_string())?;
    let mut resumed = boot(rom);
    resumed.load_state(&blob).map_err(|e| e.to_string())?;
    if resumed.audio_queue_len().map_err(|e| e.to_string())? != 0 {
        return Err("a loaded state brought samples with it".into());
    }
    // The state itself, before anything runs.
    let (a, b) = (snapshot(&straight), snapshot(&resumed));
    for ((name, x), (_, y)) in a.iter().zip(&b) {
        if x != y {
            return Err(format!("{name} differs right after the load"));
        }
    }
    if straight.save_state().map_err(|e| e.to_string())? != resumed.save_state().unwrap() {
        return Err("the blob saved again differs right after the load".into());
    }
    for n in 1..=FRAMES {
        let (h1, a1, s1) = frame(&mut straight);
        let (h2, a2, s2) = frame(&mut resumed);
        if h1 != h2 {
            return Err(format!("frame {n}: picture {h1:016x} against {h2:016x}"));
        }
        if a1 != a2 {
            return Err(format!(
                "frame {n}: audio ({} samples against {}, first difference at {:?})",
                a1.len(),
                a2.len(),
                a1.iter().zip(&a2).position(|(x, y)| x != y)
            ));
        }
        for ((name, x), (_, y)) in s1.iter().zip(&s2) {
            if x != y {
                let at = x.iter().zip(y).position(|(p, q)| p != q);
                return Err(format!("frame {n}: {name} differs (first byte {at:?})"));
            }
        }
    }
    Ok(())
}

/// The label of the NMI handler: the `.sym` of an `OpenSNES` ROM names it
/// `NmiHandler`; failing that, any label with `nmi` in it above `$8000`.
fn nmi_label(rom: &Path) -> Option<String> {
    let text = std::fs::read_to_string(rom.with_extension("sym")).ok()?;
    let labels = text.lines().filter_map(|l| {
        let (addr, name) = l.split_once(' ')?;
        let (bank, off) = addr.split_once(':')?;
        let _ = u8::from_str_radix(bank, 16).ok()?;
        (u16::from_str_radix(off, 16).ok()? >= 0x8000).then_some(name.to_string())
    });
    let all: Vec<String> = labels.collect();
    all.iter()
        .find(|n| *n == "NmiHandler")
        .or_else(|| all.iter().find(|n| n.to_lowercase().contains("nmi")))
        .cloned()
}

#[test]
#[ignore = "runs the public OpenSNES example ROMs: cargo test --release -- --ignored"]
fn a_state_saved_between_two_instructions_resumes_identically() {
    let Some(dir) = examples_dir() else {
        eprintln!("no examples folder (LUNA_EXAMPLES_DIR): nothing to probe");
        return;
    };
    let roms = roms(&dir);
    let mut failures = Vec::new();
    let mut points = 0;
    for rom in &roms {
        let name = rom.file_stem().unwrap().to_string_lossy().into_owned();
        let mut cases: Vec<(String, Reach)> = Vec::new();
        if let Some(label) = nmi_label(rom) {
            // The 7th arrival on the NMI handler: before its first instruction.
            let l = label.clone();
            cases.push((
                format!("{label} #7"),
                Box::new(move |em: &mut Emulator| reach_arrival(em, &l, 7)),
            ));
            let l = label.clone();
            cases.push((
                format!("{label} #61"),
                Box::new(move |em: &mut Emulator| reach_arrival(em, &l, 61)),
            ));
        }
        // The main loop: three arbitrary instruction boundaries after the
        // game has settled (frame 25), a few instructions apart in no
        // particular rhythm with the frame.
        for extra in [1u64, 4_999, 77_777] {
            cases.push((
                format!("frame 25 + {extra} instructions"),
                Box::new(move |em: &mut Emulator| {
                    while em.frame_count().unwrap() < 25 {
                        if em.step_until_frame(BUDGET).unwrap() == 0 {
                            return false;
                        }
                    }
                    em.step(extra).unwrap();
                    true
                }),
            ));
        }
        for (what, reach) in &cases {
            points += 1;
            match probe(rom, reach.as_ref()) {
                Ok(()) => eprintln!("ok    {name}: {what}"),
                Err(e) => {
                    eprintln!("FAIL  {name}: {what}: {e}");
                    failures.push(format!("{name}: {what}: {e}"));
                }
            }
        }
    }
    eprintln!(
        "{} ROMs, {points} boundaries, {} differences",
        roms.len(),
        failures.len()
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Run to the `hit`-th arrival on `label`, before its first instruction.
fn reach_arrival(em: &mut Emulator, label: &str, hit: u64) -> bool {
    let Ok(pc) = em.resolve_address(label) else {
        return false;
    };
    let (mut seen, mut skip) = (0, false);
    for _ in 0..4_000 {
        match em.run_to_pc_or_frame(&[pc], BUDGET, skip) {
            Ok(luna_api::PcStop::Pc(_)) => {
                seen += 1;
                skip = true;
                if seen == hit {
                    return true;
                }
            }
            Ok(luna_api::PcStop::Frame) => skip = false,
            Ok(luna_api::PcStop::Budget) => {
                skip = false;
            }
            Err(_) => return false,
        }
    }
    false
}
