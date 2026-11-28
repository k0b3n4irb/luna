//! Tom Harte `ProcessorTests` integration for the 65C816.
//!
//! Dataset: <https://github.com/SingleStepTests/65816> (~5 M cases, ~600 MB
//! uncompressed). Not committed to this repo; fetch with:
//!
//! ```bash
//! tools/fetch-tom-harte.sh
//! ```
//!
//! or set `LUNA_TOM_HARTE_DIR` to point elsewhere (it must point to the
//! `v1` subdirectory containing the `.json.gz` files).
//!
//! Marked `#[ignore]` because it depends on a sizeable external dataset
//! and takes minutes to run. Invoke explicitly with:
//!
//! ```bash
//! cargo test -p luna-cpu-65c816 --test tom_harte -- --ignored --nocapture
//! ```
//!
//! Set `LUNA_TOM_HARTE_REQUIRE=1` to make the run a gate. It then fails on:
//! a state mismatch outside [`CONTESTED_STATE`]; a cycle-count mismatch; a per-cycle bus-trace
//! divergence outside [`TRACE_RESIDUAL`] (or an entry of that list that no
//! longer diverges); a core that panics; a missing dataset; a dataset with
//! fewer files or cases than [`EXPECTED_FILES`] × [`CASES_PER_FILE`]. Without
//! this env var the test always passes and just prints a report.
//!
//! Measured 2026-10-04 on the full dataset: state 5,080,000 / 5,080,000;
//! cycle count 5,040,000 / 5,040,000 (WAI and STP have no finite count);
//! bus trace 4,740,000 / 5,040,000 (94.0 %), the rest being exactly the 30
//! files of [`TRACE_RESIDUAL`], 10,000 cases each.

use luna_bus::testing::{RamBus, TraceKind};
use luna_cpu_65c816::{Cpu, StatusFlags};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

// =============================================================================
// JSON schema (Tom Harte format)
// =============================================================================

#[derive(Debug, Deserialize)]
struct State {
    pc: u16,
    s: u16,
    p: u8,
    a: u16,
    x: u16,
    y: u16,
    dbr: u8,
    d: u16,
    pbr: u8,
    e: u8,
    /// Each entry is `[address, value]`.
    ram: Vec<[u32; 2]>,
}

#[derive(Debug, Deserialize)]
struct TestCase {
    name: String,
    initial: State,
    #[serde(rename = "final")]
    final_: State,
    /// Per-bus-cycle activity trace (`[addr, value, state-flags]` per
    /// entry; internal cycles appear as entries with `addr`/`value` null).
    /// Its **length** is the instruction's exact hardware cycle count,
    /// which (Phase 3) we assert against the number of `io_cycle`
    /// invocations the core emits — the cycle backstop.
    cycles: Vec<serde_json::Value>,
}

// =============================================================================
// Discovery
// =============================================================================

fn dataset_path() -> Option<PathBuf> {
    if let Ok(s) = std::env::var("LUNA_TOM_HARTE_DIR") {
        let p = PathBuf::from(s);
        return p.is_dir().then_some(p);
    }
    // Walk up from CARGO_MANIFEST_DIR (= crates/luna-cpu-65c816) to the
    // workspace root, then into tests/tom-harte/v1.
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.pop(); // crates/luna-cpu-65c816 -> crates
    p.pop(); // crates -> workspace root
    p.push("tests");
    p.push("tom-harte");
    p.push("v1");
    p.is_dir().then_some(p)
}

/// Files in the dataset: 256 opcodes × emulation (`.e`) and native (`.n`).
const EXPECTED_FILES: usize = 512;
/// Of those, the MVN/MVP files the run cannot gate (see [`tom_harte`]).
const UNGATEABLE_FILES: usize = 4;
/// Cases per file. (512 − 4) × 10,000 = the 5,080,000 cases
/// `docs/test_corpora.md` quotes. Under `LUNA_TOM_HARTE_REQUIRE` a smaller
/// dataset is a failure, not a shorter run.
const CASES_PER_FILE: usize = 10_000;

/// Files whose per-cycle bus trace is known to differ from the dataset on
/// EVERY case, while their state and cycle COUNT match. These are places
/// where luna follows ares and the dataset records what the chip's pins do
/// (see `docs/accuracy_scorecard.md`, 65c816 row: "the residual ~30 opcodes
/// are ares-faithful — don't chase"). Enumerated from the full run of
/// 2026-10-04; under `LUNA_TOM_HARTE_REQUIRE` the list is exact in both
/// directions — a divergence in any other file fails, and so does a listed
/// file that stops diverging (remove it from the list then).
///
/// - The read-modify-write opcodes, **emulation mode only** (ASL, LSR, ROL,
///   ROR, INC, DEC, TSB, TRB on direct / direct,X / absolute / absolute,X):
///   the dataset shows a WRITE on the modify cycle (the 6502-style dummy
///   write-back of the unmodified value), luna emits an internal cycle
///   there (`kind Internal != Write`). In native mode both agree.
/// - `$42` WDM, both modes: luna reads its operand byte on cycle 1, the
///   dataset flags that cycle as neither VDA nor VPA (`kind Read !=
///   Internal`).
const TRACE_RESIDUAL: [&str; 30] = [
    "04.e", "06.e", "0c.e", "0e.e", "14.e", "16.e", "1c.e", "1e.e", "26.e", "2e.e", "36.e", "3e.e",
    "42.e", "42.n", "46.e", "4e.e", "56.e", "5e.e", "66.e", "6e.e", "76.e", "7e.e", "c6.e", "ce.e",
    "d6.e", "de.e", "e6.e", "ee.e", "f6.e", "fe.e",
];

/// State failures and per-cycle trace divergences (`state`, `trace`) this run
/// accepts, per file, exactly (2026-11-04, 246 and 264 of 5,080,000 cases): `(dp,X)` in emulation mode with `D.l != 0`, when the
/// pointer's low byte sits at the end of a page. luna wraps the high byte
/// within that page, as ares (`readDirectX`), Mesen2 and gilyon/snes-tests
/// do; gilyon's cputest ROM (test 0027, passed on console) checks exactly
/// this and fails on the linear read the dataset records (`61.e` 354:
/// `$6FFF` then `$7000`). Under `LUNA_TOM_HARTE_REQUIRE` a full run must
/// fail on these counts exactly; a sampled run on at most these counts.
const CONTESTED_STATE: [(&str, u32, u32); 8] = [
    ("01.e", 24, 30),
    ("21.e", 34, 35),
    ("41.e", 32, 32),
    ("61.e", 45, 46),
    ("81.e", 32, 32),
    ("a1.e", 28, 28),
    ("c1.e", 20, 30),
    ("e1.e", 31, 31),
];

/// `ea.n` for a case file `ea.n.json` or `ea.n.json.gz`; `None` for
/// anything else.
fn case_file_stem(path: &std::path::Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let name = name.strip_suffix(".gz").unwrap_or(name);
    name.strip_suffix(".json").map(str::to_string)
}

/// A case file's JSON, inflated if it is stored compressed.
fn read_cases(path: &std::path::Path) -> Vec<u8> {
    let bytes = fs::read(path).expect("read case file");
    if path.extension().is_none_or(|e| e != "gz") {
        return bytes;
    }
    // The gzip trailer ends with the inflated size: allocate once and fill.
    // Growing a Vec through `read_to_end` on the pinned toolchain tripled
    // the 65C816 run in CI.
    let size = bytes
        .last_chunk::<4>()
        .map(|t| u32::from_le_bytes(*t) as usize)
        .expect("gzip trailer");
    let mut json = vec![0; size];
    std::io::Read::read_exact(&mut flate2::read::GzDecoder::new(&bytes[..]), &mut json)
        .expect("inflate case file");
    json
}

/// Parse an opcode from a Tom Harte filename like `ea.n.json` or
/// `00 e.json`. Returns the leading 2-hex-digit byte if present.
fn opcode_from_filename(stem: &str) -> Option<u8> {
    let hex: String = stem.chars().take_while(char::is_ascii_hexdigit).collect();
    if hex.len() == 2 {
        u8::from_str_radix(&hex, 16).ok()
    } else {
        None
    }
}

// =============================================================================
// Per-case runner
// =============================================================================

#[derive(Debug, Clone, Copy)]
enum CaseResult {
    Pass,
    /// The core panicked: a failure under `LUNA_TOM_HARTE_REQUIRE`.
    Panicked,
}

/// Cycle-backstop outcome for one executed case: the number of `io_cycle`
/// invocations the core emitted vs. the authoritative bus-cycle count.
#[derive(Debug, Clone, Copy)]
struct CycleCheck {
    got: u64,
    want: usize,
}

type RunResult = (
    Result<CaseResult, String>,
    Option<CycleCheck>,
    Option<Result<(), String>>,
);

fn run_case(case: &TestCase, opcode: u8) -> RunResult {
    let mut cpu = Cpu::new();
    let mut bus = RamBus::new();
    apply_state(&mut cpu, &mut bus, &case.initial);
    bus.reset_cycle_counter();
    bus.enable_trace();

    // All 256 opcodes are dispatched, so a panic here is a defect. It is
    // counted (and fails the gate) instead of aborting the run, so the report
    // still covers every file.
    if catch_unwind(AssertUnwindSafe(|| cpu.step(&mut bus))).is_err() {
        return (Ok(CaseResult::Panicked), None, None);
    }

    // WAI (0xCB) / STP (0xDB) halt the CPU: their Tom Harte trace is a
    // fixed halt-window (4 entries), not a completing instruction cost, so
    // there is no meaningful single-total to match. Skip the cycle check
    // (state is still validated).
    let cyc = (opcode != 0xCB && opcode != 0xDB).then(|| CycleCheck {
        got: bus.io_cycle_calls(),
        want: case.cycles.len(),
    });
    // Entry-for-entry per-cycle bus-trace check (the faithful cycle-grammar
    // oracle): compares luna's recorded read/write/internal sequence to the
    // Tom Harte `cycles[]` order/addr/value. The files known to diverge are
    // listed in `TRACE_RESIDUAL`; anything else is a regression.
    let trace =
        (opcode != 0xCB && opcode != 0xDB).then(|| compare_trace(&bus.take_trace(), &case.cycles));
    match compare_state(&cpu, &bus, &case.final_) {
        Ok(()) => (Ok(CaseResult::Pass), cyc, trace),
        Err(e) => (Err(e), cyc, trace),
    }
}

/// Classify one Tom Harte cycle entry `[addr, value, flags]` into
/// (kind, addr, value). Flags: char 0 = `d` (VDA), char 1 = `p` (VPA),
/// `w` anywhere = write. A write is a Write; a valid-address read is a
/// Read; everything else (no VDA/VPA, value usually null) is Internal.
fn classify(entry: &serde_json::Value) -> (TraceKind, Option<u32>, Option<u8>) {
    let arr = entry.as_array().expect("cycle entry is array");
    let addr = arr
        .first()
        .and_then(serde_json::Value::as_u64)
        .map(|a| a as u32);
    let value = arr
        .get(1)
        .and_then(serde_json::Value::as_u64)
        .map(|v| v as u8);
    let flags = arr.get(2).and_then(serde_json::Value::as_str).unwrap_or("");
    let kind = if flags.contains('w') {
        TraceKind::Write
    } else if flags.starts_with('d') || flags.get(1..2) == Some("p") {
        TraceKind::Read
    } else {
        TraceKind::Internal
    };
    (kind, addr, value)
}

/// Compare luna's recorded per-cycle bus trace to the Tom Harte `cycles[]`
/// entry-for-entry: kind for every cycle, plus addr+value for reads/writes.
fn compare_trace(
    got: &[(TraceKind, Option<u32>, Option<u8>)],
    want: &[serde_json::Value],
) -> Result<(), String> {
    if got.len() != want.len() {
        return Err(format!("trace length {} != {}", got.len(), want.len()));
    }
    for (i, (entry, &(gk, ga, gv))) in want.iter().zip(got).enumerate() {
        let (wk, wa, wv) = classify(entry);
        if gk != wk {
            return Err(format!("cycle {i}: kind {gk:?} != {wk:?}"));
        }
        if matches!(wk, TraceKind::Read | TraceKind::Write) {
            if ga != wa {
                return Err(format!("cycle {i} {wk:?}: addr {ga:06X?} != {wa:06X?}"));
            }
            if gv != wv {
                return Err(format!("cycle {i} {wk:?}: value {gv:02X?} != {wv:02X?}"));
            }
        }
    }
    Ok(())
}

fn apply_state(cpu: &mut Cpu, bus: &mut RamBus, s: &State) {
    cpu.a = s.a;
    cpu.x = s.x;
    cpu.y = s.y;
    cpu.sp = s.s;
    cpu.pc = s.pc;
    cpu.pb = s.pbr;
    cpu.db = s.dbr;
    cpu.dp = s.d;
    cpu.p = StatusFlags(s.p);
    cpu.e = s.e != 0;
    for entry in &s.ram {
        bus.poke(entry[0], entry[1] as u8);
    }
}

fn compare_state(cpu: &Cpu, bus: &RamBus, expected: &State) -> Result<(), String> {
    macro_rules! check {
        ($got:expr, $want:expr, $name:literal) => {
            if $got != $want {
                return Err(format!("{}: got {:?}, want {:?}", $name, $got, $want));
            }
        };
    }
    check!(cpu.a, expected.a, "A");
    check!(cpu.x, expected.x, "X");
    check!(cpu.y, expected.y, "Y");
    check!(cpu.sp, expected.s, "SP");
    check!(cpu.pc, expected.pc, "PC");
    check!(cpu.pb, expected.pbr, "PB");
    check!(cpu.db, expected.dbr, "DB");
    check!(cpu.dp, expected.d, "DP");
    check!(cpu.p.bits(), expected.p, "P");
    check!(u8::from(cpu.e), expected.e, "E");

    for entry in &expected.ram {
        let addr = entry[0];
        let want = entry[1] as u8;
        let got = bus.peek(addr);
        if got != want {
            return Err(format!(
                "RAM[${addr:06X}]: got ${got:02X}, want ${want:02X}"
            ));
        }
    }
    Ok(())
}

// =============================================================================
// Aggregation
// =============================================================================

#[derive(Default)]
struct OpStats {
    passed: u32,
    failed: u32,
    panicked: u32,
    first_failure: Option<String>,
    /// Cycle backstop: executed cases whose emitted `io_cycle` count
    /// matched the bus-cycle trace length, vs. those that didn't.
    cycle_passed: u32,
    cycle_failed: u32,
    first_cycle_failure: Option<String>,
    /// Entry-for-entry per-cycle bus-trace oracle: cases whose recorded
    /// read/write/internal sequence matched the Tom Harte `cycles[]`
    /// order/addr/value, vs. those that diverged (the dummy-read /
    /// instruction-atomic work-list).
    trace_passed: u32,
    trace_failed: u32,
    first_trace_failure: Option<String>,
}

#[test]
#[ignore = "requires Tom Harte dataset; run with --ignored"]
fn tom_harte() {
    let Some(dir) = dataset_path() else {
        eprintln!("Tom Harte dataset not found.");
        eprintln!("Run `tools/fetch-tom-harte.sh` from the workspace root");
        eprintln!("or set LUNA_TOM_HARTE_DIR to point at the `v1/` directory.");
        assert!(
            !require(),
            "Tom Harte 65C816 dataset not found (tests/tom-harte/v1, or \
             LUNA_TOM_HARTE_DIR) — and LUNA_TOM_HARTE_REQUIRE is set"
        );
        return;
    };

    // Cap cases per opcode file. The full dataset is ~10k cases/file × 512
    // files (minutes to run); `LUNA_TOM_HARTE_SAMPLE=N` runs only the first
    // N per file for fast iteration on the cycle backstop. Default: all.
    let sample = std::env::var("LUNA_TOM_HARTE_SAMPLE")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(usize::MAX);

    eprintln!("Reading Tom Harte tests from {}", dir.display());
    if sample != usize::MAX {
        eprintln!("Sampling first {sample} case(s) per opcode file");
    }
    let mut stats: BTreeMap<String, OpStats> = BTreeMap::new();
    let mut files_with_unknown_opcode = 0;

    let entries: Vec<_> = fs::read_dir(&dir)
        .expect("read tom-harte dir")
        .filter_map(Result::ok)
        .filter(|e| case_file_stem(&e.path()).is_some())
        .collect();
    let total_files = entries.len();
    eprintln!("Found {total_files} JSON files");

    for (idx, entry) in entries.iter().enumerate() {
        let path = entry.path();
        let stem = case_file_stem(&path).unwrap_or_else(|| "?".to_string());

        if idx % 32 == 0 {
            eprintln!("  [{idx:>3}/{total_files}] {stem}");
        }

        let Some(opcode) = opcode_from_filename(&stem) else {
            files_with_unknown_opcode += 1;
            continue;
        };

        // MVN ($54) / MVP ($44): every SingleStepTests case runs under a
        // fixed 100-cycle budget, so each records a PARTIAL ~14-byte
        // transfer (Adec = Xdec = Ydec = 14 regardless of the initial
        // count), not one-instruction semantics. An instruction-atomic
        // core cannot reproduce that without cycle-stepping. luna's
        // per-byte interruptible MVN/MVP is hardware-correct (ares
        // `instructionBlockMove`) and is gated by the unit test
        // `mvn_moves_one_byte_per_step_and_rewinds_pc` instead — so we
        // skip these here rather than counting an un-gateable "failure".
        if matches!(opcode, 0x44 | 0x54) {
            eprintln!(
                "  [skip] {stem}: MVN/MVP not gateable on an atomic core (100-cycle-budget artifact)"
            );
            continue;
        }

        let bytes = read_cases(&path);
        let cases: Vec<TestCase> = serde_json::from_slice(&bytes).expect("parse Tom Harte json");

        let op = stats.entry(stem.clone()).or_default();
        for case in cases.iter().take(sample) {
            let (state, cycle, trace) = run_case(case, opcode);
            match state {
                Ok(CaseResult::Pass) => op.passed += 1,
                Ok(CaseResult::Panicked) => op.panicked += 1,
                Err(reason) => {
                    op.failed += 1;
                    if op.first_failure.is_none() {
                        op.first_failure = Some(format!("{}: {reason}", case.name));
                    }
                }
            }
            if let Some(c) = cycle {
                if u64::try_from(c.want) == Ok(c.got) {
                    op.cycle_passed += 1;
                } else {
                    op.cycle_failed += 1;
                    if op.first_cycle_failure.is_none() {
                        op.first_cycle_failure = Some(format!(
                            "{}: emitted {} io_cycles, trace has {}",
                            case.name, c.got, c.want
                        ));
                    }
                }
            }
            if let Some(t) = trace {
                match t {
                    Ok(()) => op.trace_passed += 1,
                    Err(reason) => {
                        op.trace_failed += 1;
                        if op.first_trace_failure.is_none() {
                            op.first_trace_failure = Some(format!("{}: {reason}", case.name));
                        }
                    }
                }
            }
        }
    }

    print_report(&stats, files_with_unknown_opcode);
    enforce_baseline(&stats, total_files, CASES_PER_FILE.min(sample));
}

/// `LUNA_TOM_HARTE_REQUIRE` is set: the run is a gate, not a report.
fn require() -> bool {
    std::env::var_os("LUNA_TOM_HARTE_REQUIRE").is_some()
}

fn print_report(stats: &BTreeMap<String, OpStats>, unknown: usize) {
    let total_files = stats.len();
    let (pass, fail, skip): (u64, u64, u64) = stats.values().fold((0, 0, 0), |(p, f, s), o| {
        (
            p + u64::from(o.passed),
            f + u64::from(o.failed),
            s + u64::from(o.panicked),
        )
    });

    eprintln!();
    eprintln!("============================================");
    eprintln!("  Tom Harte 65C816 — results");
    eprintln!("============================================");
    eprintln!("  Files processed: {total_files}");
    if unknown > 0 {
        eprintln!("  Files skipped (unknown opcode in name): {unknown}");
    }
    eprintln!("  Pass:    {pass}");
    eprintln!("  Fail:    {fail}");
    eprintln!("  Panicked: {skip}");

    let (cyc_pass, cyc_fail): (u64, u64) = stats.values().fold((0, 0), |(p, f), o| {
        (p + u64::from(o.cycle_passed), f + u64::from(o.cycle_failed))
    });
    eprintln!();
    eprintln!("  Cycle-count backstop (io_cycle invocations == bus-cycle trace length):");
    eprintln!("    Match:    {cyc_pass}");
    eprintln!("    Mismatch: {cyc_fail}");
    eprintln!();

    let mut failing: Vec<(&String, &OpStats)> =
        stats.iter().filter(|(_, s)| s.failed > 0).collect();
    failing.sort_by_key(|(_, s)| std::cmp::Reverse(s.failed));

    if !failing.is_empty() {
        eprintln!("Files with state failures (top 20 by count):");
        for (name, s) in failing.iter().take(20) {
            eprintln!("  {name:>12} : {} fail / {} pass", s.failed, s.passed);
            if let Some(ref f) = s.first_failure {
                eprintln!("                  first: {f}");
            }
        }
        eprintln!();
    }

    let mut cyc_failing: Vec<(&String, &OpStats)> =
        stats.iter().filter(|(_, s)| s.cycle_failed > 0).collect();
    cyc_failing.sort_by_key(|(_, s)| std::cmp::Reverse(s.cycle_failed));

    if !cyc_failing.is_empty() {
        eprintln!(
            "Files with cycle mismatches ({} opcodes; showing up to 40):",
            cyc_failing.len()
        );
        for (name, s) in cyc_failing.iter().take(40) {
            eprint!("  {name:>12} : {} mismatch", s.cycle_failed);
            if let Some(ref f) = s.first_cycle_failure {
                eprintln!("  ({f})");
            } else {
                eprintln!();
            }
        }
        eprintln!();
    }

    let (tr_pass, tr_fail): (u64, u64) = stats.values().fold((0, 0), |(p, f), o| {
        (p + u64::from(o.trace_passed), f + u64::from(o.trace_failed))
    });
    eprintln!("  Per-cycle bus-trace oracle (entry-for-entry kind+addr+value):");
    eprintln!("    Match:    {tr_pass}");
    eprintln!("    Diverge:  {tr_fail}   (expected: the TRACE_RESIDUAL files, every case)");
    eprintln!();
    let mut tr_failing: Vec<(&String, &OpStats)> =
        stats.iter().filter(|(_, s)| s.trace_failed > 0).collect();
    tr_failing.sort_by_key(|(_, s)| std::cmp::Reverse(s.trace_failed));
    if !tr_failing.is_empty() {
        eprintln!(
            "Opcodes with per-cycle trace divergences ({} opcodes; showing up to 60):",
            tr_failing.len()
        );
        for (name, s) in tr_failing.iter().take(60) {
            eprint!("  {name:>12} : {} diverge", s.trace_failed);
            if let Some(ref f) = s.first_trace_failure {
                eprintln!("  ({f})");
            } else {
                eprintln!();
            }
        }
        eprintln!();
    }
}

/// The gate. `total_files` is the number of JSON files found, `cases` the
/// number each file must have run (`CASES_PER_FILE`, or the
/// `LUNA_TOM_HARTE_SAMPLE` cap when smaller).
fn enforce_baseline(stats: &BTreeMap<String, OpStats>, total_files: usize, cases: usize) {
    if !require() {
        return;
    }
    // A dataset that is absent, empty, renamed or truncated must not read
    // as "no regression".
    assert!(
        total_files >= EXPECTED_FILES && stats.len() >= EXPECTED_FILES - UNGATEABLE_FILES,
        "Tom Harte: {total_files} JSON files found, {} run; {EXPECTED_FILES} expected \
         ({UNGATEABLE_FILES} of them MVN/MVP, not run)",
        stats.len()
    );
    let short: Vec<&String> = stats
        .iter()
        .filter(|(_, s)| ((s.passed + s.failed + s.panicked) as usize) < cases)
        .map(|(name, _)| name)
        .collect();
    assert!(
        short.is_empty(),
        "Tom Harte: files with fewer than {cases} cases: {short:?}"
    );
    let panicked: Vec<&String> = stats
        .iter()
        .filter(|(_, s)| s.panicked > 0)
        .map(|(name, _)| name)
        .collect();
    assert!(
        panicked.is_empty(),
        "Tom Harte: the core panicked on: {panicked:?}"
    );
    let contested = |name: &str| {
        CONTESTED_STATE
            .iter()
            .find(|(n, ..)| *n == name)
            .map(|&(_, c, _)| c)
    };
    let regressions: Vec<&String> = stats
        .iter()
        .filter(|(name, s)| match contested(name) {
            Some(c) if cases == CASES_PER_FILE => s.failed != c,
            Some(c) => s.failed > c,
            None => s.failed > 0,
        })
        .map(|(name, _)| name)
        .collect();
    assert!(
        regressions.is_empty(),
        "Tom Harte: state regressions: {regressions:?}\n\
         (run without LUNA_TOM_HARTE_REQUIRE to see the full report)"
    );
    // Cycle count: zero mismatches on the full dataset (2026-10-04), so it
    // is part of the gate. (It used to hide behind a second variable,
    // LUNA_TOM_HARTE_CYCLES, that no workflow set.)
    let cycle_regressions: Vec<&String> = stats
        .iter()
        .filter(|(_, s)| s.cycle_failed > 0)
        .map(|(name, _)| name)
        .collect();
    assert!(
        cycle_regressions.is_empty(),
        "Tom Harte: cycle-count mismatches: {cycle_regressions:?}\n\
         (run without LUNA_TOM_HARTE_REQUIRE to see the full report)"
    );
    // Per-cycle bus trace: exactly the residual list, no more, no less.
    let trace_regressions: Vec<&String> = stats
        .iter()
        .filter(|(name, s)| {
            let limit = CONTESTED_STATE
                .iter()
                .find(|(n, ..)| *n == name.as_str())
                .map_or(0, |&(_, _, t)| t);
            s.trace_failed > limit && !TRACE_RESIDUAL.contains(&name.as_str())
        })
        .map(|(name, _)| name)
        .collect();
    assert!(
        trace_regressions.is_empty(),
        "Tom Harte: per-cycle bus-trace divergences outside TRACE_RESIDUAL: \
         {trace_regressions:?}"
    );
    let stale: Vec<&&str> = TRACE_RESIDUAL
        .iter()
        .filter(|name| stats.get(**name).is_none_or(|s| s.trace_passed > 0))
        .collect();
    assert!(
        stale.is_empty(),
        "Tom Harte: TRACE_RESIDUAL lists files that no longer diverge on every case \
         (or were not run): {stale:?} — update the list"
    );
}
