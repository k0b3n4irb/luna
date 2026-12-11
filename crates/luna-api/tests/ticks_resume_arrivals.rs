//! A record resumed from a state saved at a tick, with the arrival counts
//! the save wrote beside it (`FILE.arrivals`), is the tail of the record of
//! the whole run.
//!
//! The ROM is synthetic: a loop whose routines are entered at different
//! rates, whatever the speed of the machine. Per iteration `iter` is
//! counted, `tick` is entered once, `routine_a` twice, `routine_b` once
//! every fourth iteration. The spec combines what a state alone cannot
//! carry: `on` pokes at several arrivals before and after the cut (and on
//! the saved arrival itself), `until.hit`, an input clocked on
//! `routine_a`, a `start`, a `tick.if` and pokes by tick.
//!
//! For several cuts the whole run from power-on is the reference; the run
//! saving at tick `N`, resumed, must write the reference's lines from `N` on
//! byte for byte. The negative controls show the comparison can fail: a
//! missing sidecar, an edited count, a spec that names what the saving spec
//! did not.

use std::path::{Path, PathBuf};

use luna_api::{Emulator, TickArrivals, TickRecordOptions, TickResume, TickSpec, arrivals_path};
use serde_json::{Value, json};

const SYMBOLS: &str = "[labels]\n00:8020 tick\n00:8023 routine_a\n00:8026 routine_b\n\
                       7e:0010 iter\n7e:0020 marks\n";

/// A 32 KB `LoROM`.
fn rom() -> Vec<u8> {
    let code: &[(u16, &[u8])] = &[
        (
            0x8000,
            &[
                0x78, // SEI
                0x64, 0x10, // STZ $10   iter
                0x64, 0x11, // STZ $11   tick routine count
                0x64, 0x12, // STZ $12   routine A count
                0x64, 0x13, // STZ $13   routine B count
                0xE6, 0x10, // 8009 loop: INC $10
                0x20, 0x20, 0x80, // JSR tick
                0x20, 0x23, 0x80, // JSR routine_a
                0x20, 0x23, 0x80, // JSR routine_a
                0xA5, 0x10, // LDA $10
                0x29, 0x03, // AND #3
                0xD0, 0x03, // BNE +3
                0x20, 0x26, 0x80, // JSR routine_b (every fourth iteration)
                0x80, 0xEA, // BRA loop
                0xEA, // padding
            ],
        ),
        (0x8020, &[0xE6, 0x11, 0x60]), // tick: INC $11, RTS
        (0x8023, &[0xE6, 0x12, 0x60]), // routine_a: INC $12, RTS
        (0x8026, &[0xE6, 0x13, 0x60]), // routine_b: INC $13, RTS
    ];
    let mut rom = vec![0u8; 0x8000];
    for (addr, bytes) in code {
        let off = usize::from(*addr) - 0x8000;
        rom[off..off + bytes.len()].copy_from_slice(bytes);
    }
    rom[0x7FFC] = 0x00;
    rom[0x7FFD] = 0x80;
    let title = b"LUNA ARRIVALS PROOF  ";
    rom[0x7FC0..0x7FC0 + title.len()].copy_from_slice(title);
    rom[0x7FD5] = 0x20;
    rom[0x7FD7] = 0x05;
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

fn boot() -> Emulator {
    let mut em = Emulator::new();
    em.load_rom_bytes(rom()).expect("load rom");
    assert!(em.load_symbols_str(SYMBOLS) >= 5);
    em
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("luna-arrivals-proof-{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The joypad script on `routine_a`: a different mask every third arrival.
fn pad_script() -> String {
    (1..=400u32)
        .step_by(3)
        .map(|a| format!("{a}:0x{:04x}", (a * 0x0731) & 0xFFF0))
        .collect::<Vec<_>>()
        .join(",")
}

fn poke(on: &Value, at: &str, bytes: &str) -> Value {
    json!({ "on": on, "at": at, "bytes": bytes })
}

/// What the spec says about the cut at tick `n` (see the module doc for the
/// arrivals: tick `n` is the `2(n+1)`-th arrival on `tick`, with `routine_a`
/// at `4n+2` and `routine_b` at `(2n+1)/4`).
struct Cut {
    n: u64,
    /// Raw arrivals on `tick`, on `routine_a` and on `routine_b` when the
    /// state is saved.
    r: u64,
    a: u64,
    b: u64,
}

fn cut(n: u64) -> Cut {
    Cut {
        n,
        r: 2 * (n + 1),
        a: 4 * n + 2,
        b: ((2 * n + 1) / 4).max(1),
    }
}

/// The spec: `with_b` adds what names `routine_b`; `until_hit` ends the
/// record on the arrival of that rank on `routine_b`.
fn spec(c: &Cut, ticks: u64, until_hit: Option<u64>, with_b: bool) -> TickSpec {
    let t = |hit: u64| json!({ "symbol": "tick", "hit": hit });
    let a = |hit: u64| json!({ "symbol": "routine_a", "hit": hit });
    let b = |hit: u64| json!({ "symbol": "routine_b", "hit": hit });
    let mut pokes = vec![
        // On `tick`: one arrival before the saved one, the saved one, after.
        poke(&t(c.r - 1), "7e:0020", "11"),
        poke(&t(c.r), "7e:0021", "12"),
        poke(&t(c.r + 1), "7e:0022", "13"),
        poke(&t(c.r + 2), "7e:0023", "14"),
        // On `routine_a`: long before, at the cut, just after, later; one
        // that moves a counter the program keeps.
        poke(&a(3), "7e:0027", "17"),
        poke(&a(c.a), "7e:0024", "21"),
        poke(&a(c.a + 1), "7e:0025", "22"),
        poke(&a(c.a + 6), "7e:0026", "23"),
        poke(&a(c.a + 3), "7e:0011", "70"),
        // By tick: before the cut, on it, after it.
        json!({ "tick": c.n - 1, "at": "7e:002c", "bytes": "31" }),
        json!({ "tick": c.n, "at": "7e:002d", "bytes": "32" }),
        json!({ "tick": c.n + 1, "at": "7e:002e", "bytes": "33" }),
    ];
    if with_b {
        pokes.extend([
            poke(&b(c.b), "7e:0028", "41"),
            poke(&b(c.b + 1), "7e:0013", "40"),
            poke(&b(c.b + 2), "7e:002a", "43"),
        ]);
    }
    let mut v = json!({
        "format": 1,
        "tick": { "symbol": "tick", "if": "([iter] & 1) == 0" },
        "start": { "symbol": "routine_a", "hit": 3 },
        "ticks": ticks,
        "input": { "script": pad_script(), "port": 1, "at": "routine_a" },
        "poke": pokes,
        "zone": [
            { "name": "counters", "at": "iter", "length": 4 },
            { "name": "marks", "at": "marks", "length": 16 },
        ],
    });
    if let Some(h) = until_hit {
        v["until"] = json!({ "symbol": "routine_b", "hit": h });
    }
    serde_json::from_value(v).expect("a spec")
}

/// What a call to `record_ticks` came back with.
struct Run {
    lines: Vec<String>,
    outcome: Result<luna_api::TickOutcome, String>,
}

impl Run {
    /// The outcome as text, failures included: a resumed record must fall
    /// short of nothing the whole run did not.
    fn verdict(&self) -> String {
        format!("{:?}", self.outcome.as_ref().expect("a record"))
    }

    fn ok(&self) -> &[String] {
        match &self.outcome {
            Ok(o) => assert!(o.complete(), "{:?}", o.failures),
            Err(e) => panic!("refused: {e}"),
        }
        &self.lines
    }
}

fn record(
    em: &mut Emulator,
    spec: &TickSpec,
    save: Option<(u64, &Path)>,
    resume: Option<(u64, Option<&TickArrivals>)>,
) -> Run {
    let mut out = Vec::new();
    let options = TickRecordOptions {
        base_dir: Path::new("."),
        shots_dir: None,
        audio_out: None,
        save_state_at: save,
        resume: resume.map(|(first_tick, arrivals)| TickResume {
            first_tick,
            arrivals,
        }),
    };
    let outcome = em.record_ticks(spec, &options, &mut out);
    Run {
        lines: String::from_utf8(out)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect(),
        outcome,
    }
}

/// The whole run from power-on.
fn whole(spec: &TickSpec) -> Run {
    record(&mut boot(), spec, None, None)
}

/// Save at tick `n` (a run from power-on), return the record of that run.
fn save_at(spec: &TickSpec, n: u64, state: &Path) -> Run {
    record(&mut boot(), spec, Some((n, state)), None)
}

/// Resume from `state` as tick `n`, saving again when asked.
fn resume(
    spec: &TickSpec,
    n: u64,
    state: &Path,
    side: Option<&TickArrivals>,
    save: Option<(u64, &Path)>,
) -> Run {
    let mut em = boot();
    em.load_state(&std::fs::read(state).unwrap()).expect("load");
    record(&mut em, spec, save, Some((n, side)))
}

fn sidecar(state: &Path) -> TickArrivals {
    TickArrivals::read(&arrivals_path(state)).expect("the arrivals file")
}

fn pc(text: &str) -> u32 {
    u32::from_str_radix(text, 16).unwrap()
}

/// The reference's lines from tick `n` on, with the header, as the resumed
/// record has them.
fn tail(reference: &[String], n: u64) -> Vec<String> {
    let mut v = vec![reference[0].clone()];
    v.extend_from_slice(&reference[usize::try_from(n).unwrap()..]);
    v
}

#[test]
fn a_resumed_record_is_the_tail_of_the_whole_run() {
    let d = dir("tail");
    // Without `until`: cuts early and late. With `until.hit` 3 on
    // `routine_b`: the cuts before it.
    let cases: &[(Option<u64>, &[u64])] = &[(None, &[2, 3, 6, 11, 20]), (Some(3), &[2, 3, 4])];
    for &(until, cuts) in cases {
        for &n in cuts {
            let c = cut(n);
            let sp = spec(&c, 30, until, true);
            let whole = whole(&sp);
            let reference = &whole.lines;
            // `until` ends the record before its last pokes: same shortfall.
            assert!(whole.outcome.is_ok());
            // The zone really shows the pokes: this is not a vacuous run.
            let last = reference.iter().rev().nth(1).unwrap();
            assert!(last.contains("\"marks\":\"11"), "{last}");
            let state = d.join(format!("t{n}.luna"));

            let saved = save_at(&sp, n, &state);
            assert_eq!(
                &saved.lines, reference,
                "saving changes the record (cut {n})"
            );
            let side = sidecar(&state);
            assert_eq!(side.tick, n);
            // The formulas of the module doc, against what was counted.
            assert_eq!(side.arrivals["008020"], c.r, "tick arrivals, cut {n}");
            assert_eq!(side.arrivals["008023"], c.a, "routine_a arrivals, cut {n}");
            assert_eq!(
                side.arrivals["008026"],
                (2 * n + 1) / 4,
                "routine_b, cut {n}"
            );
            assert_eq!(pc(&side.at), 0x8020);

            let resumed = resume(&sp, n, &state, Some(&side), None);
            assert_eq!(
                resumed.lines,
                tail(reference, n),
                "until {until:?}, resumed at tick {n}"
            );
            assert_eq!(
                resumed.verdict(),
                whole.verdict(),
                "until {until:?}, tick {n}"
            );
        }
    }
}

/// A resumed record that saves again, resumed a third time; the sidecar it
/// writes is the one a run from power-on writes at the same tick.
#[test]
fn a_resumed_record_that_saves_again_resumes_a_third_time() {
    let d = dir("chain");
    let (n1, n2) = (4u64, 9u64);
    let c = cut(n1);
    // Pokes are laid out around the first cut; the later cut sees them all
    // behind it, and the `tick = n` ones included.
    let sp = spec(&c, 24, None, true);
    let reference = whole(&sp);
    let reference = reference.ok();

    let s1 = d.join("s1.luna");
    let s2 = d.join("s2.luna");
    let s2_direct = d.join("s2-direct.luna");
    save_at(&sp, n1, &s1).ok();
    let side1 = sidecar(&s1);

    let second = resume(&sp, n1, &s1, Some(&side1), Some((n2, &s2)));
    assert_eq!(second.ok(), tail(reference, n1));
    let side2 = sidecar(&s2);
    save_at(&sp, n2, &s2_direct).ok();
    assert_eq!(
        side2,
        sidecar(&s2_direct),
        "the counts continue, not restart"
    );
    assert_eq!(
        std::fs::read(&s2).unwrap(),
        std::fs::read(&s2_direct).unwrap(),
        "the same machine"
    );

    let third = resume(&sp, n2, &s2, Some(&side2), None);
    assert_eq!(third.ok(), tail(reference, n2));
}

#[test]
fn a_resume_without_its_arrivals_refuses_what_needs_them() {
    let d = dir("missing");
    let c = cut(3);
    let sp = spec(&c, 12, None, true);
    let state = d.join("s.luna");
    save_at(&sp, 3, &state).ok();
    // No `TickArrivals` handed over: an old state.
    let run = resume(&sp, 3, &state, None, None);
    let e = run.outcome.expect_err("refused");
    assert!(
        e.contains("arrivals") && e.contains("--save-state-at"),
        "the refusal says the file is missing and how to make one: {e}"
    );
}

#[test]
fn a_count_edited_in_the_arrivals_changes_the_record() {
    let d = dir("edited");
    let n = 6;
    let c = cut(n);
    let sp = spec(&c, 20, None, true);
    let reference = whole(&sp);
    let reference = reference.ok();
    let state = d.join("s.luna");
    save_at(&sp, n, &state).ok();
    let good = sidecar(&state);
    assert_eq!(
        resume(&sp, n, &state, Some(&good), None).ok(),
        tail(reference, n)
    );

    // `routine_a` counted nine arrivals too many: its pokes fire early.
    let mut bad = good.clone();
    *bad.arrivals.get_mut("008023").unwrap() += 9;
    let run = resume(&sp, n, &state, Some(&bad), None);
    assert_ne!(run.lines, tail(reference, n), "the comparison can fail");

    // `routine_b` too many: the pokes on it are lost or early.
    let mut bad = good;
    *bad.arrivals.get_mut("008026").unwrap() += 1;
    let run = resume(&sp, n, &state, Some(&bad), None);
    assert_ne!(run.lines, tail(reference, n), "an edited count must show");
}

#[test]
fn a_resume_naming_what_the_saving_spec_did_not_is_refused_by_name() {
    let d = dir("named");
    let n = 4;
    let c = cut(n);
    let state = d.join("s.luna");
    // Saved by a spec that never names `routine_b`.
    save_at(&spec(&c, 12, None, false), n, &state).ok();
    let side = sidecar(&state);
    assert!(!side.arrivals.contains_key("008026"));

    let e = resume(&spec(&c, 12, None, true), n, &state, Some(&side), None)
        .outcome
        .expect_err("a poke on routine_b was not counted");
    assert!(e.contains("poke on `routine_b`"), "{e}");
    let e = resume(&spec(&c, 12, Some(3), false), n, &state, Some(&side), None)
        .outcome
        .expect_err("an until was not counted");
    assert!(e.contains("until"), "{e}");

    // A fragment that says otherwise: another `tick.if`.
    let mut other = spec(&c, 12, None, false);
    other.tick.cond = Some("([iter] & 1) == 1".to_string());
    let e = resume(&other, n, &state, Some(&side), None)
        .outcome
        .expect_err("another tick.if");
    assert!(e.starts_with("tick:"), "{e}");

    // Another tick number than the file's.
    let e = resume(&spec(&c, 12, None, false), n + 1, &state, Some(&side), None)
        .outcome
        .expect_err("another tick");
    assert!(e.contains("tick 4"), "{e}");

    // A poke whose arrival is behind the state, which the saving spec did
    // not have: it is not in the state, and not guessed.
    let mut sp = spec(&c, 12, None, false);
    let extra: TickSpec = serde_json::from_value(json!({
        "format": 1,
        "tick": { "symbol": "tick" },
        "poke": [poke(&json!({ "symbol": "routine_a", "hit": 2 }), "7e:002f", "99")],
    }))
    .unwrap();
    sp.poke.extend(extra.poke);
    let e = resume(&sp, n, &state, Some(&side), None)
        .outcome
        .expect_err("a poke behind the state, not in it");
    assert!(e.contains("behind the state"), "{e}");
}

/// What a state cannot give even with the counts stays refused.
#[test]
fn an_input_clocked_by_frame_or_by_n_plus_k_stays_refused() {
    let d = dir("refused");
    let c = cut(3);
    let sp = spec(&c, 12, None, true);
    let state = d.join("s.luna");
    save_at(&sp, 3, &state).ok();
    let side = sidecar(&state);

    let mut by_frame = spec(&c, 12, None, true);
    by_frame.input =
        serde_json::from_value(json!({ "script": "1:0x0010", "port": 1, "at": "frame" })).unwrap();
    let e = resume(&by_frame, 3, &state, Some(&side), None)
        .outcome
        .expect_err("frame clock");
    assert!(e.contains("clocked by frame"), "{e}");

    let mut after = spec(&c, 12, None, true);
    after.input =
        serde_json::from_value(json!({ "script": "1+2:0x0010", "port": 1, "at": "routine_a" }))
            .unwrap();
    let e = resume(&after, 3, &state, Some(&side), None)
        .outcome
        .expect_err("N+K");
    assert!(e.contains("`N+K`"), "{e}");
}
