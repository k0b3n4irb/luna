//! `luna test` — the manifest-driven homebrew test runner (issue #181;
//! asserts v2 in issue #205).
//!
//! One TOML manifest per test describes a ROM, an optional input script,
//! a run bound, and a set of asserts; `luna test` runs each in-process
//! against `luna_api::Emulator` (API-first — no shelling out, no output
//! parsing) and reports PASS/FAIL with the CI exit-code contract:
//! `0` all tests passed, `1` at least one assert failed, `2` manifest /
//! usage errors.
//!
//! ```toml
//! # tests/attract.toml
//! rom = "../game.sfc"            # relative to this manifest
//! frames = 600                   # run bound: `frames` or `steps`
//! input = "300:0x1000,310:0"     # optional --input script (or "@file")
//! input2 = "300:0x0080"          # joypad 2, same grammar
//! power_on = "random"            # zero (default) | ones | random (+ seed, default 1)
//! seed = 12345
//! region = "pal"                 # ntsc | pal — overrides the cartridge header
//! render = false                 # leave the picture uncomputed (no fbhash / screenshot)
//!
//! [asserts]
//! wdm_empty = true               # SNES_ASSERT never fired
//! nocash_contains = "BOOT OK"    # the $21FC TTY printed this
//! fbhash = "7429bf441a1c7d6c"    # displayed-frame hash (--update refreshes)
//! audio_rms_min = 100.0          # captured audio is non-silent (#205)
//!
//! [asserts.values]               # symbol (or "BANK:OFFSET") = expected
//! r_done = 0xBEEF                # bare int = eq; ≤0xFF is 1 byte, else 2 (LE)
//! r_score = { ge = 0x1000 }      # eq/ne/ge/gt/le/lt (+ optional width = 1|2)
//!
//! [asserts.blocks]               # arbitrary-length byte-range equality
//! "00:00AC" = "000001fe40"       # cpu space: symbol or BANK:OFFSET = hex
//! "0000" = { space = "vram", hex = "ffff" }   # wram|vram|cgram|oam|aram
//!
//! [asserts.trace]                # the trace recorded ≥ min events
//! superfx = { min = 1 }          # dma|dsp|mailbox|sa1|superfx|dsp1|spc
//!
//! [asserts.ppu]                  # PPU registers, named as the state JSON
//! inidisp = 0x0F                 # prints them (`luna state --out -`)
//! bgmode = { eq = 5 }            # same comparator grammar as values
//! "windows.0" = 0x20             # `.` indexes arrays and nested tables
//! "bgs.1.h_scroll" = { le = 64 } # …so every printed field is reachable
//!
//! [asserts.dsp]                  # S-DSP registers (names V0_ENVX…, or hex);
//!                                # also `[checkpoint.dsp]`, read at the checkpoint
//!
//! [[checkpoint]]                 # stop on a routine, not a frame (#269)
//! at_symbol = "tickEnd"          # symbol, symbol+N or BANK:OFFSET
//! hit = 120                      # its 120th arrival since power-on (default 1)
//! fbhash = "7429bf441a1c7d6c"    # the first frame that begins after the arrival
//! [checkpoint.values]            # read just before its first instruction
//! cam_x = 384
//!
//! [[checkpoint]]                 # before/after checks along the run (#205)
//! at_frame = 60
//! input = "60:0x0100,63:0"       # this leg's presses (absolute frames)
//! [checkpoint.values]            # evaluated when frame 60 is reached
//! r_state = 2
//! [checkpoint.delta]             # vs the previous checkpoint (or the start)
//! xloc = "increased"             # increased|decreased|changed|unchanged
//! r_mode = { dir = "unchanged", width = 1 }
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde::Deserialize;

use crate::parsers::add_pad_events;
use crate::render_plan::RenderPlan;
use crate::rom::load_rom_into;

/// Instruction budget granted per frame of `frames` bound (matches the
/// `--input` replay budget) and per whole `steps` run's frame chase.
use luna_api::FRAME_STEP_BUDGET as FRAME_BUDGET;

/// Ring size for the `[asserts.dma]` trace (issue #212). The trace is
/// drained into counters after every frame, so this only has to hold one
/// frame's (H)DMA writes — a full 64 KB VRAM upload in a single frame fits.
/// A drain that fills it is reported rather than silently under-counted.
const DMA_TRACE_CAP: usize = 1_000_000;

/// One parsed manifest.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    /// ROM path, relative to the manifest file.
    rom: PathBuf,
    /// Optional explicit `.sym` (beside-ROM auto-detection applies anyway).
    sym: Option<PathBuf>,
    /// Optional forced mapper (the `--force-mapper` vocabulary).
    force_mapper: Option<String>,
    /// Optional video standard (`ntsc` / `pal`), overriding the cartridge
    /// header — the CLI's `--force-region`. `force_region` is the older
    /// spelling of the same key.
    #[serde(alias = "force_region")]
    region: Option<String>,
    /// Power-on RAM state (issue #224): `zero` (default), `ones` or
    /// `random`. With `random`, `seed` fixes the machine (default 1) so
    /// the run is reproducible in CI.
    power_on: Option<String>,
    /// Seed for `power_on = "random"` (default 1).
    seed: Option<u64>,
    /// `false` leaves the picture uncomputed, the CLI's `--no-render`: the
    /// same machine in about half the time, for a test that reads memory.
    /// Refused with `asserts.fbhash` or `screenshot`.
    render: Option<bool>,
    /// Run bound: whole frames…
    frames: Option<u64>,
    /// …or raw instructions. One is required unless `[[checkpoint]]`s
    /// define the run (then `frames` may still extend past the last one).
    steps: Option<u64>,
    /// Optional joypad script (`frame:mask` entries or `@file`).
    input: Option<String>,
    /// Joypad-2 script, same `frame:hex` grammar as `input` (`OpenSNES` R-D).
    input2: Option<String>,
    /// Index every input script of the manifest — top level and
    /// checkpoints — by arrivals on this routine instead of by frame
    /// (`luna state --input-at`): the presses then land in the same game
    /// ticks whatever the speed of the code. Needs `frames`.
    input_at: Option<String>,
    /// Optional SNES Mouse script (`frame:dx,dy,buttons`, `;`-separated
    /// — the `--mouse` grammar). Plugs a mouse into port 1 (issue #212).
    mouse: Option<String>,
    /// Optional Super Scope script (`frame:x,y,buttons` — the
    /// `--superscope` grammar). Plugs a scope into port 2 (issue #212).
    superscope: Option<String>,
    /// Controller port-1 device, the `--port1` vocabulary: `pad`, `mouse`,
    /// `superscope`, `multitap` or `none` (`OpenSNES` ask, 2026-09-26).
    /// Unset, a `mouse` script still plugs a mouse here as before; set, it
    /// wins — which is what lets a manifest *unplug* a port at all.
    port1: Option<String>,
    /// Controller port-2 device, same vocabulary. Unset, a `superscope`
    /// script still plugs a scope here.
    port2: Option<String>,
    /// Seed battery SRAM from this `.srm` before the run (issue #212;
    /// relative to the manifest) — the read half of a power-cycle test.
    srm_in: Option<PathBuf>,
    /// Write battery SRAM to this `.srm` after the run (issue #212) —
    /// the write half; a later manifest reloads it via `srm_in`.
    srm_out: Option<PathBuf>,
    /// SKIP (not fail) this test when the named coprocessor firmware
    /// (e.g. `dsp1b.rom`) is absent from luna's firmware folder — CI
    /// machines can't ship Sony blobs (issue #212).
    firmware: Option<String>,
    /// Optional screenshot artifact path (relative to the manifest),
    /// written after the run completes.
    screenshot: Option<PathBuf>,
    /// Ordered mid-run checkpoints (issue #205): each runs to
    /// `at_frame`, then evaluates its `values` and `delta` asserts.
    #[serde(default)]
    checkpoint: Vec<Checkpoint>,
    /// Bytes written into memory when execution reaches a routine: puts
    /// the game in a state it does not reach by itself.
    #[serde(default)]
    poke: Vec<Poke>,
    /// Force an NMI just before the instruction at a routine, `"SYM"` or
    /// `"SYM:N"` (the N-th arrival, default 1; `luna state
    /// --inject-nmi-at`), one string or a list. A synthetic extra edge,
    /// not hardware. Needs `frames`. Unlike the CLI, a refusal (`NMITIMEN.7`
    /// clear) fails the test: the scenario was not played.
    inject_nmi_at: Option<OneOrMany>,
    /// Force an IRQ the same way (refused while the I flag is set).
    inject_irq_at: Option<OneOrMany>,
    #[serde(default)]
    asserts: Asserts,
}

/// A manifest value given as one string or a list of strings.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    fn to_vec(&self) -> Vec<String> {
        match self {
            Self::One(s) => vec![s.clone()],
            Self::Many(v) => v.clone(),
        }
    }
}

/// One `[[poke]]`: values written at the `hit`-th arrival on `at_symbol`,
/// just before its first instruction.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Poke {
    /// The routine: a loaded symbol, `symbol+N` or `BANK:OFFSET`.
    at_symbol: String,
    /// Which arrival, counted from power-on (default 1). With `until_if`,
    /// which arrival where the condition held.
    hit: Option<u64>,
    /// Write only at an arrival where this expression, in Mesen2's
    /// debugger language, is non-zero (`luna state --until-if`).
    until_if: Option<String>,
    /// `key = value`, the keys and widths of `[asserts.values]`: two
    /// bytes, little-endian, when the `.sym` records the symbol as two or
    /// the value needs them; one byte otherwise.
    values: BTreeMap<String, i64>,
}

/// A `[[poke]]` resolved against the loaded symbols.
struct PendingPoke {
    /// Index of its routine in the watch.
    pc: usize,
    hit: u64,
    /// `until_if`, compiled, and the arrivals where it held so far.
    condition: Option<luna_api::Expression>,
    matches: u64,
    /// `poke@symbol#hit`, for the failure line.
    label: String,
    writes: Vec<(u32, Vec<u8>)>,
    /// An interrupt forced at the arrival instead of `writes`.
    inject: Option<luna_api::InterruptKind>,
    done: bool,
}

/// One `[[checkpoint]]` (issue #205): a mid-run measurement point.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    /// Absolute frame this checkpoint fires at (must be increasing).
    /// One of `at_frame` / `at_symbol` is required.
    at_frame: Option<u64>,
    /// Fire when execution reaches this routine instead (issue #269): a
    /// loaded symbol, `symbol+N` or `BANK:OFFSET`. The asserts read the
    /// machine just before its first instruction — a state a frame
    /// boundary cannot give once a game tick spans more than one frame.
    at_symbol: Option<String>,
    /// With `at_symbol`: which arrival, counted from power-on (default 1).
    /// With `until_if`, which arrival where the condition held.
    hit: Option<u64>,
    /// With `at_symbol`: fire at the first arrival after the checkpoint
    /// before it where this expression, in Mesen2's debugger language, is
    /// non-zero (`hit = N`: the N-th such arrival of that stretch). The
    /// report's `arrival` is the arrival it fired on, from power-on.
    until_if: Option<String>,
    /// This leg's joypad entries (absolute frames, same grammar as the
    /// top-level `input`).
    input: Option<String>,
    /// Joypad-2 script, same `frame:hex` grammar as `input` (`OpenSNES` R-D).
    input2: Option<String>,
    /// This leg's SNES Mouse entries (issue #212).
    mouse: Option<String>,
    /// This leg's Super Scope entries (issue #212).
    superscope: Option<String>,
    /// Point-in-time value asserts, same grammar as `[asserts.values]`.
    #[serde(default)]
    values: BTreeMap<String, ValueAssert>,
    /// Point-in-time PPU register asserts, same grammar and vocabulary
    /// as `[asserts.ppu]` — the registers as of this leg's frame.
    #[serde(default)]
    ppu: BTreeMap<String, ValueAssert>,
    /// Point-in-time Super FX asserts, same grammar as `[asserts.gsu]`.
    #[serde(default)]
    gsu: BTreeMap<String, ValueAssert>,
    /// Point-in-time S-DSP register asserts, same names and grammar as
    /// `[asserts.dsp]`, read at the instant of the checkpoint.
    #[serde(default)]
    dsp: BTreeMap<String, ValueAssert>,
    /// Directional asserts vs the previous checkpoint (or the run start
    /// for the first one): `increased | decreased | changed | unchanged`.
    #[serde(default)]
    delta: BTreeMap<String, DeltaAssert>,
    /// The displayed-frame hash at this checkpoint (`--update` refreshes
    /// it). With `at_frame`, the picture `frames = N` would hash. With
    /// `at_symbol`, the picture of the first frame that begins after the
    /// arrival: every line of it is drawn after the routine was reached,
    /// wherever in the frame that was, so the hash follows the game's
    /// state and not the frame its computing time lands it on.
    fbhash: Option<String>,
}

/// The frames whose picture a manifest reads, or `AsIs` when that cannot be
/// told in advance (a picture read at a frame found by the run itself, a
/// run bounded in instructions, a picture read before any frame has run)
/// or when the manifest turned the picture off itself. The frame `final_frame`
/// is always in the set: the report carries its hash, and `screenshot` and
/// `asserts.fbhash` read it. When in doubt, compose.
fn picture_plan(m: &Manifest, final_frame: u64) -> RenderPlan {
    if m.render == Some(false)
        || m.steps.is_some()
        || final_frame == 0
        || m.checkpoint
            .iter()
            .any(|c| c.fbhash.is_some() && (c.at_symbol.is_some() || c.at_frame == Some(0)))
    {
        return RenderPlan::AsIs;
    }
    let mut set: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
    set.insert(final_frame);
    set.extend(
        m.checkpoint
            .iter()
            .filter(|c| c.fbhash.is_some())
            .filter_map(|c| c.at_frame),
    );
    RenderPlan::Frames(set)
}

/// The frame hash a `[[checkpoint]]` asks for: read at once at a frame,
/// or when frame `due` begins after an arrival on a routine.
struct CheckpointHash {
    /// Index of the checkpoint in the manifest.
    cp: usize,
    /// `checkpoint@…`, for the failure and `--update` lines.
    label: String,
    want: String,
    /// The frame count at which the picture is complete.
    due: u64,
    got: Option<String>,
    /// Its failure line, when the hash did not match.
    failure: Option<String>,
}

impl CheckpointHash {
    /// Read the picture once it is complete.
    fn measure(&mut self, em: &luna_api::Emulator) {
        if self.got.is_none() && em.frame_count().is_ok_and(|now| now >= self.due) {
            self.got = em.frame_hash(false).map(|h| format!("{h:016x}")).ok();
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asserts {
    /// The WDM assert channel must have stayed silent.
    #[serde(default)]
    wdm_empty: Option<bool>,
    /// The nocash TTY output must contain this text.
    #[serde(default)]
    nocash_contains: Option<String>,
    /// The displayed-frame hash (16 hex chars — `--update` refreshes it).
    #[serde(default)]
    fbhash: Option<String>,
    /// Captured audio RMS (over the drained sample ring) must be ≥ this
    /// — the "music is actually playing" oracle (issue #205).
    #[serde(default)]
    audio_rms_min: Option<f64>,
    /// `symbol` (or `"BANK:OFFSET"`) → expected value: a bare integer
    /// (`eq`) or a `{eq|ne|ge|gt|le|lt, width?}` comparator table.
    #[serde(default)]
    values: BTreeMap<String, ValueAssert>,
    /// Arbitrary-length byte-range equality, any memory space
    /// (issue #205).
    #[serde(default)]
    blocks: BTreeMap<String, BlockAssert>,
    /// Per-trace minimum event counts — proves a coprocessor/driver
    /// actually executed (issue #205).
    #[serde(default)]
    trace: BTreeMap<String, TraceAssert>,
    /// S-DSP register asserts (issue #212): register name (`FLG`,
    /// `EDL`, `V0_VOLL`, …) or raw hex index → the `[asserts.values]`
    /// comparator grammar (registers are bytes; `width` is ignored).
    #[serde(default)]
    dsp: BTreeMap<String, ValueAssert>,
    /// PPU register asserts (`OpenSNES` ask, 2026-09-17): the field
    /// names the state JSON prints under `ppu`, compared with the
    /// `[asserts.values]` grammar. See [`ppu_field`] for the key form.
    #[serde(default)]
    ppu: BTreeMap<String, ValueAssert>,
    /// Super FX asserts (`OpenSNES` ask, 2026-09-24): the field names the
    /// state JSON prints under `gsu`, same grammar as `[asserts.ppu]`.
    /// `r.15` addresses the GSU program counter; `scmr_ron` / `scmr_ran`
    /// say who owns the cartridge bus. A cart with no GSU fails the
    /// assert rather than passing it vacuously.
    #[serde(default)]
    gsu: BTreeMap<String, ValueAssert>,
    /// Non-zero-byte floors per space (issue #212): proof an upload
    /// happened without pinning exact bytes.
    #[serde(default)]
    footprint: BTreeMap<String, FootprintAssert>,
    /// DMA-discipline ceilings (issue #212), classified from the DMA
    /// trace luna already records.
    #[serde(default)]
    dma: Option<DmaAssert>,
    /// Decoded-sprite asserts (issue #218): visible count + per-sprite
    /// fields over the `assets-dump` OAM decode.
    #[serde(default)]
    oam: Option<OamAssert>,
}

/// A `[asserts.footprint]` entry.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FootprintAssert {
    /// The space must contain at least this many non-zero bytes.
    nonzero_min: u64,
}

/// The `[asserts.dma]` ceilings — both are maxima, both count only the
/// VRAM data ports (`$2118`/`$2119`), exactly like the `--dma-trace`
/// CSV the probes bucket (issue #217): the trace also records OAM /
/// CGRAM / scroll-register DMA-and-HDMA writes, which are not VRAM
/// bytes and never race the VRAM deadline.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DmaAssert {
    /// Max DMA→VRAM bytes written during active display — outside both
    /// `VBlank` and forced blank (`0` = every VRAM write was
    /// display-safe).
    unsafe_writes: Option<u64>,
    /// Max DMA→VRAM bytes in any single frame's burst window,
    /// **excluding forced-blank bytes**: the ~4 KB budget exists
    /// because of the `VBlank` deadline with the screen on, and forced
    /// blank has no deadline (that is exactly why big boot uploads use
    /// it) — issue #217.
    max_vblank_bytes: Option<u64>,
}

/// The `[asserts.oam]` decoded-sprite asserts (issue #218) — a thin
/// wrapper over `Emulator::decode_sprites()` (the same decode the
/// sprite viewer and MCP `decode_sprites` expose), so sprite structure
/// is assertable without a brittle raw-OAM golden.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct OamAssert {
    /// Count of on-screen sprites — the standard predicate
    /// `0 <= y < 224` and `-32 < x < 256` — with the
    /// `[asserts.values]` comparator grammar (`visible = 1` or
    /// `visible = { ge = 1 }`).
    #[serde(default)]
    visible: Option<ValueAssert>,
    /// Per-sprite field asserts by hardware OAM index (`0`-`127`):
    /// `x`, `y`, `tile`, `palette`, `priority`, `w`, `h` (comparator
    /// grammar) and `hflip`/`vflip` (booleans, or 0/1).
    #[serde(default)]
    sprites: BTreeMap<String, BTreeMap<String, OamFieldAssert>>,
}

/// One sprite-field assert: a bare boolean for the flip flags, else
/// the `[asserts.values]` comparator grammar.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum OamFieldAssert {
    Flag(bool),
    Val(ValueAssert),
}

/// A `[asserts.values]` entry: bare integer = exact match, or a
/// comparator table.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ValueAssert {
    Exact(i64),
    Cmp(CmpSpec),
}

/// The comparator-table form of a value assert.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct CmpSpec {
    eq: Option<i64>,
    ne: Option<i64>,
    ge: Option<i64>,
    gt: Option<i64>,
    le: Option<i64>,
    lt: Option<i64>,
    /// Read width in bytes (1 or 2). Default: 1 if every bound fits in
    /// a byte, else 2 (little-endian).
    width: Option<u8>,
}

/// A `[checkpoint.delta]` entry: a bare direction string, or a table
/// with an explicit read width.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum DeltaAssert {
    Dir(String),
    Spec {
        dir: String,
        #[serde(default)]
        width: Option<u8>,
    },
}

impl DeltaAssert {
    fn dir(&self) -> &str {
        match self {
            Self::Dir(d) => d,
            Self::Spec { dir, .. } => dir,
        }
    }
    fn width(&self) -> u8 {
        match self {
            Self::Dir(_) => 2,
            Self::Spec { width, .. } => width.unwrap_or(2),
        }
    }
}

/// A `[asserts.blocks]` entry: a bare hex string (CPU space), or a
/// table selecting another memory space.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum BlockAssert {
    Hex(String),
    Spec {
        /// `wram` (alias of cpu addressing) | `vram` | `cgram` | `oam`
        /// | `aram`.
        space: String,
        /// Explicit location (issue #210): with it, the TOML key becomes
        /// a free label — so two spaces at the same offset can share a
        /// manifest. Same grammar as a key: symbol / `BANK:OFFSET` for
        /// `wram`, a hex offset for the PPU/APU spaces. Without it, the
        /// key is the location (the v1.15.0 form).
        #[serde(default)]
        offset: Option<String>,
        hex: String,
    },
}

/// A `[asserts.trace]` entry.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TraceAssert {
    /// The trace must have recorded at least this many events.
    min: u64,
}

/// Outcome of one test.
struct TestOutcome {
    name: String,
    path: PathBuf,
    /// Empty = pass. Manifest-level errors surface separately as exit 2.
    failures: Vec<String>,
    /// The measured fbhash (for `--update` and the JSON report).
    fbhash: Option<String>,
    /// Every `[asserts.blocks]` entry that did not match, with the bytes
    /// the machine held (for `--update` and the JSON report).
    block_mismatches: Vec<BlockMismatch>,
    /// The power-on state the run used, and its seed when random — echoed
    /// in the JSON report so a failing manifest is reproducible (`OpenSNES`
    /// R-A: the `power_on` / `seed` pair, as the manifest says it).
    power_on: String,
    seed: Option<u64>,
    /// The `region` the manifest forced (`ntsc` / `pal`), echoed in the
    /// JSON report; `None` when the cartridge header decided.
    region: Option<String>,
    /// `Some(reason)` when the test was skipped (firmware gate, issue
    /// #212) — neither passed nor failed.
    skipped: Option<String>,
    /// Where each `at_symbol` checkpoint fired (issue #269), for the JSON
    /// report: "does this routine still run inside `VBlank`".
    symbol_checkpoints: Vec<SymbolCheckpoint>,
    /// The frame hash of every `[[checkpoint]]` that asserts one (for
    /// `--update` and the JSON report).
    checkpoint_hashes: Vec<CheckpointHash>,
}

/// Where an `at_symbol` checkpoint fired.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
struct SymbolCheckpoint {
    at_symbol: String,
    hit: u64,
    /// `until_if`, verbatim.
    #[serde(skip_serializing_if = "Option::is_none")]
    until_if: Option<String>,
    /// The arrival on `at_symbol` it fired on, counted from power-on (the
    /// last one seen when not reached).
    arrival: u64,
    /// `false` = the run's horizon came first.
    reached: bool,
    /// PPU frame and scanline of the stop (where the run ended, if not
    /// reached).
    frame: u64,
    line: u16,
}

/// The routines a manifest's `at_symbol` checkpoints watch, and how many
/// times execution reached each since power-on.
struct SymbolWatch {
    pcs: Vec<u32>,
    counts: Vec<u64>,
    pokes: Vec<PendingPoke>,
    /// Per checkpoint with `until_if`: its routine's index, the compiled
    /// condition and the arrivals where it held so far — counted only while
    /// that checkpoint is the one being driven to, i.e. after the
    /// checkpoint before it.
    conditions: Vec<Option<(usize, luna_api::Expression, u64)>>,
    /// The first write the machine refused.
    poke_error: Option<String>,
    /// The checkpoint frame hashes, read as their picture completes.
    hashes: Vec<CheckpointHash>,
}

impl SymbolWatch {
    /// The index of `addr` in the watch, added if new.
    fn index_of(&mut self, addr: u32) -> usize {
        self.pcs.iter().position(|&p| p == addr).unwrap_or_else(|| {
            self.pcs.push(addr);
            self.counts.push(0);
            self.pcs.len() - 1
        })
    }
}

/// How the failure line of a frame hash that did not match begins.
const FBHASH_MISMATCH: &str = "fbhash: expected";

impl TestOutcome {
    /// What `--update` rewrote in this test's manifest, one line each: the
    /// frame hash and the blocks that did not match.
    fn updated(&self) -> Vec<String> {
        let hash = self
            .failures
            .iter()
            .any(|f| f.starts_with(FBHASH_MISMATCH))
            .then(|| format!("fbhash -> {}", self.fbhash.as_deref().unwrap_or("?")));
        let at_checkpoints = self
            .checkpoint_hashes
            .iter()
            .filter(|h| h.failure.is_some())
            .map(|h| format!("{} fbhash -> {}", h.label, h.got.as_deref().unwrap_or("?")));
        let blocks = self.block_mismatches.iter().map(|b| {
            format!(
                "blocks.{} -> {} ({} byte(s))",
                b.key,
                hex_string(&b.actual, false),
                b.actual.len()
            )
        });
        hash.into_iter()
            .chain(at_checkpoints)
            .chain(blocks)
            .collect()
    }

    /// The failures `--update` does not rewrite: every assertion but the
    /// frame hash and the blocks.
    fn not_updated(&self) -> Vec<&String> {
        self.failures
            .iter()
            .filter(|f| {
                !f.starts_with(FBHASH_MISMATCH)
                    && !self.block_mismatches.iter().any(|b| b.to_string() == **f)
                    && !self
                        .checkpoint_hashes
                        .iter()
                        .any(|h| h.failure.as_ref() == Some(*f))
            })
            .collect()
    }
}

/// `luna test` entry point.
pub(crate) fn run_tests(
    paths: &[PathBuf],
    update: bool,
    only: Option<&str>,
    report_json: bool,
    jobs: usize,
    render_all: bool,
    share: bool,
) -> ExitCode {
    // Collect manifests: explicit files verbatim, directories scanned
    // recursively for `*.toml`.
    let mut manifests: Vec<PathBuf> = Vec::new();
    let roots: Vec<PathBuf> = if paths.is_empty() {
        vec![PathBuf::from("tests")]
    } else {
        paths.to_vec()
    };
    for root in &roots {
        if root.is_file() {
            manifests.push(root.clone());
        } else if root.is_dir() {
            collect_tomls(root, &mut manifests);
        } else {
            eprintln!("error: no such file or directory: {}", root.display());
            return ExitCode::from(2);
        }
    }
    manifests.sort();
    if let Some(filter) = only {
        manifests.retain(|p| p.to_string_lossy().contains(filter));
    }
    if manifests.is_empty() {
        eprintln!(
            "error: no test manifests found under {:?} (looked for *.toml)",
            roots
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
        );
        return ExitCode::from(2);
    }

    // A manifest-level error no longer hides the others: every outcome
    // computed is reported, each error is named, and the exit code is 2.
    let mut outcomes: Vec<TestOutcome> = Vec::new();
    let mut errors: Vec<(PathBuf, String)> = Vec::new();
    let mut not_run = 0usize;
    let (results, shared) = run_all_with(&manifests, jobs, render_all, share);
    for (path, result) in manifests.iter().zip(results) {
        match result {
            Some(Ok(outcome)) => outcomes.push(outcome),
            Some(Err(e)) => {
                // A malformed manifest is a usage error, not a test failure.
                eprintln!("ERROR {}: {e}", path.display());
                errors.push((path.clone(), e));
            }
            None => not_run += 1,
        }
    }

    // --update: rewrite each manifest's asserts.fbhash, and the hex of
    // every block that did not match, with the measured values, preserving
    // formatting and comments (toml_edit).
    if update {
        let (mut rewritten, mut blocks) = (0usize, 0usize);
        for o in &outcomes {
            match update_manifest(
                &o.path,
                o.fbhash.as_deref(),
                &o.checkpoint_hashes,
                &o.block_mismatches,
            ) {
                Ok(changed) => rewritten += usize::from(changed),
                Err(e) => {
                    eprintln!("error: updating {}: {e}", o.path.display());
                    return ExitCode::from(2);
                }
            }
            blocks += o.block_mismatches.len();
        }
        eprintln!("rewrote {rewritten} manifest(s), {blocks} block(s)");
    }

    // After `--update` a test whose only failures were just rewritten is
    // neither passed nor failed: it is UPDATED, and says what changed. A
    // failure `--update` does not rewrite is still a failure.
    let remaining = |o: &TestOutcome| -> Vec<String> {
        if update {
            o.not_updated().into_iter().cloned().collect()
        } else {
            o.failures.clone()
        }
    };
    let failed = outcomes.iter().filter(|o| !remaining(o).is_empty()).count();
    let updated = outcomes
        .iter()
        .filter(|o| update && !o.failures.is_empty() && remaining(o).is_empty())
        .count();
    let skipped = outcomes.iter().filter(|o| o.skipped.is_some()).count();
    for o in &outcomes {
        let left = remaining(o);
        let rewritten = if update { o.updated() } else { Vec::new() };
        if let Some(reason) = &o.skipped {
            println!("SKIP {} ({reason})", o.name);
        } else if o.failures.is_empty() {
            println!("PASS {}", o.name);
        } else if left.is_empty() {
            println!("UPDATED {}", o.name);
        } else {
            println!("FAIL {}", o.name);
        }
        for f in &left {
            println!("     {f}");
        }
        for u in &rewritten {
            println!("     updated: {u}");
        }
    }
    let passed = outcomes.len() - failed - updated - skipped;
    let updated_part = if update {
        format!("{updated} updated, ")
    } else {
        String::new()
    };
    let total = outcomes.len() + errors.len() + not_run;
    let errored_part = if errors.is_empty() {
        String::new()
    } else {
        format!(", {} errored", errors.len())
    };
    let not_run_part = if not_run == 0 {
        String::new()
    } else {
        format!(", {not_run} not run")
    };
    println!(
        "{passed} passed, {updated_part}{failed} failed, {skipped} skipped{errored_part}{not_run_part}, {total} total"
    );

    if report_json {
        let report = serde_json::json!({
            "passed": passed,
            "failed": failed,
            "updated": updated,
            "skipped": skipped,
            "errored": errors.len(),
            "not_run": not_run,
            "total": total,
            "errors": errors.iter().map(|(path, e)| serde_json::json!({
                "manifest": path.display().to_string(),
                "error": e,
            })).collect::<Vec<_>>(),
            "tests": outcomes.iter().map(|o| serde_json::json!({
                "name": o.name,
                "manifest": o.path.display().to_string(),
                "passed": o.failures.is_empty() && o.skipped.is_none(),
                "skipped": o.skipped,
                "failures": o.failures,
                "updated": if update { o.updated() } else { Vec::new() },
                "fbhash": o.fbhash,
                "block_mismatches": o.block_mismatches.iter()
                    .map(BlockMismatch::to_json).collect::<Vec<_>>(),
                "power_on": o.power_on,
                "seed": o.seed,
                "region": o.region,
                "symbol_checkpoints": o.symbol_checkpoints,
                "checkpoint_fbhashes": o.checkpoint_hashes.iter().map(|h| serde_json::json!({
                    "checkpoint": h.label,
                    "fbhash": h.got,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    }

    // One additive line: the report above is the same with or without.
    if shared.resumed > 0 {
        eprintln!(
            "prefix sharing: {} manifest(s) resumed from a shared state, {} frame(s) not \
             replayed, {} manifest(s) alone",
            shared.resumed, shared.frames, shared.alone
        );
    }

    if !errors.is_empty() {
        ExitCode::from(2)
    } else if update || failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// How many manifests resumed from a shared state and how many frames that
/// saved: what the `prefix sharing` line reports.
#[derive(Default)]
struct ShareStats {
    resumed: std::sync::atomic::AtomicUsize,
    frames: std::sync::atomic::AtomicU64,
}

/// What a run of manifests shared (see [`run_all_with`]).
struct Shared {
    /// Manifests that resumed from a state a predecessor took.
    resumed: usize,
    /// Frames they did not replay.
    frames: u64,
    /// Manifests in no group of two or more, or not eligible.
    alone: usize,
}

/// Run every manifest, `jobs` at a time (0 = one per CPU), and return the
/// results in manifest order — so the report does not depend on `jobs`.
/// A manifest that errs stops the run: serially, the next ones are not
/// started; in parallel, no worker takes a new group (the groups running
/// finish). A manifest not run comes back `None`; every other result is
/// kept, so the caller reports what was computed.
///
/// Manifests chained through a battery file (one's `srm_out` is another's
/// `srm_in`, or two write the same `srm_out`) form a group that runs
/// serially in manifest order, as a serial run would; groups run in
/// parallel with each other.
#[cfg(test)]
fn run_all(
    manifests: &[PathBuf],
    jobs: usize,
    render_all: bool,
) -> Vec<Option<Result<TestOutcome, String>>> {
    run_all_with(manifests, jobs, render_all, false).0
}

/// [`run_all`], optionally sharing the common beginning of manifests that
/// start from the same machine (`share`, see [`plan_groups`]): such
/// manifests run one after another as a chain, each resuming from a state
/// its predecessor took, so the frames they have in common are played once.
/// The results are the same with or without.
fn run_all_with(
    manifests: &[PathBuf],
    jobs: usize,
    render_all: bool,
    share: bool,
) -> (Vec<Option<Result<TestOutcome, String>>>, Shared) {
    let jobs = match jobs {
        0 => std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
        n => n,
    }
    .min(manifests.len())
    .max(1);
    let groups = plan_groups(manifests, share);
    let chained = groups
        .iter()
        .any(|g| g.members.len() > 1 && g.cuts.iter().any(Option::is_some));
    let stats = ShareStats::default();
    let run_group =
        |group: &Group, put: &mut dyn FnMut(usize, Result<TestOutcome, String>) -> bool| {
            let mut carry: Option<Resume> = None;
            for (k, &i) in group.members.iter().enumerate() {
                let mut link = Link {
                    resume: carry.take(),
                    snapshot_at: group.cuts.get(k).copied().flatten(),
                    pool_dma: group.pool_dma,
                    pool_audio: group.pool_audio,
                    ..Link::default()
                };
                let result = run_linked(&manifests[i], render_all, &mut link);
                if let Some(frame) = link.resumed_from {
                    stats
                        .resumed
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    stats
                        .frames
                        .fetch_add(frame, std::sync::atomic::Ordering::Relaxed);
                }
                carry = link.taken.take();
                if !put(i, result) {
                    break;
                }
            }
        };
    let shared = |stats: &ShareStats| Shared {
        resumed: stats.resumed.load(std::sync::atomic::Ordering::Relaxed),
        frames: stats.frames.load(std::sync::atomic::Ordering::Relaxed),
        alone: groups.iter().filter(|g| g.members.len() == 1).count(),
    };
    if jobs == 1 {
        let mut out: Vec<Option<Result<TestOutcome, String>>> =
            (0..manifests.len()).map(|_| None).collect();
        if chained {
            // The chains run group by group, not in manifest order: stop at
            // the first error, then settle the results as a run in manifest
            // order would have left them.
            for group in &groups {
                let mut stop = false;
                run_group(group, &mut |i, r| {
                    stop = r.is_err();
                    out[i] = Some(r);
                    !stop
                });
                if stop {
                    break;
                }
            }
            let mut grouped = std::mem::take(&mut out);
            let mut settled: Vec<Option<Result<TestOutcome, String>>> =
                (0..manifests.len()).map(|_| None).collect();
            for (i, slot) in grouped.iter_mut().enumerate() {
                let result = slot
                    .take()
                    .unwrap_or_else(|| run_one(&manifests[i], render_all));
                let stop = result.is_err();
                settled[i] = Some(result);
                if stop {
                    break;
                }
            }
            return (settled, shared(&stats));
        }
        for (i, path) in manifests.iter().enumerate() {
            let result = run_one(path, render_all);
            let stop = result.is_err();
            out[i] = Some(result);
            if stop {
                break;
            }
        }
        return (out, shared(&stats));
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    // Set by the first worker to meet an error: no new group is taken.
    let stop = std::sync::atomic::AtomicBool::new(false);
    let slots: Vec<std::sync::Mutex<Option<Result<TestOutcome, String>>>> = manifests
        .iter()
        .map(|_| std::sync::Mutex::new(None))
        .collect();
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(groups.len()) {
            scope.spawn(|| {
                loop {
                    if stop.load(std::sync::atomic::Ordering::Relaxed) {
                        break;
                    }
                    let g = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(group) = groups.get(g) else { break };
                    run_group(group, &mut |i, result| {
                        let failed = result.is_err();
                        if let Ok(mut slot) = slots[i].lock() {
                            *slot = Some(result);
                        }
                        if failed {
                            // The rest of an ordered group depends on this
                            // one: it is not run either.
                            stop.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                        !failed
                    });
                }
            });
        }
    });
    let stopped = stop.load(std::sync::atomic::Ordering::Relaxed);
    let results = slots
        .into_iter()
        .map(|slot| {
            let result = slot.into_inner().ok().flatten();
            // Empty with no error raised: the worker panicked; empty after
            // one: the manifest was not run.
            if result.is_none() && !stopped {
                return Some(Err("worker thread panicked".to_string()));
            }
            result
        })
        .collect();
    (results, shared(&stats))
}

/// Union-find root, with path halving.
fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Partition manifest indices into groups that must run one after another:
/// connected through a shared battery file (`srm_out` → `srm_in`, or the same
/// `srm_out` twice). Each group keeps manifest order; the groups come back in
/// the order of their first manifest. A manifest that cannot be read or
/// parsed stands alone — `run_one` reports it.
fn srm_groups(manifests: &[PathBuf]) -> Vec<Vec<usize>> {
    let srm = |path: &Path| -> (Option<PathBuf>, Option<PathBuf>) {
        let Ok(text) = std::fs::read_to_string(path) else {
            return (None, None);
        };
        let Ok(m) = toml::from_str::<Manifest>(&text) else {
            return (None, None);
        };
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        let key = |p: &Path| {
            let joined = dir.join(p);
            // Compare where the file lands, however the manifests spell it.
            match (joined.parent(), joined.file_name()) {
                (Some(d), Some(f)) => d
                    .canonicalize()
                    .map_or_else(|_| joined.clone(), |d| d.join(f)),
                _ => joined,
            }
        };
        (m.srm_in.as_deref().map(key), m.srm_out.as_deref().map(key))
    };
    let files: Vec<_> = manifests.iter().map(|p| srm(p)).collect();
    // Union-find over manifest indices.
    let mut parent: Vec<usize> = (0..manifests.len()).collect();
    for (i, (_, out_i)) in files.iter().enumerate() {
        let Some(out_i) = out_i else { continue };
        for (j, (in_j, out_j)) in files.iter().enumerate() {
            if i != j && (in_j.as_ref() == Some(out_i) || out_j.as_ref() == Some(out_i)) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut group_of: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for i in 0..manifests.len() {
        let r = root(&mut parent, i);
        let g = *group_of.entry(r).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[g].push(i);
    }
    groups
}

/// Fewest frames worth a shared state: below it, saving and loading the
/// machine costs about what replaying them does.
const MIN_SHARED_FRAMES: u64 = 4;

/// What prefix sharing needs to know about one manifest.
#[derive(Debug, Clone)]
struct Shape {
    /// Index in the manifest list.
    index: usize,
    /// Everything that sets the machine before its first observation: the
    /// ROM's bytes, mapper, region, power-on RAM, firmware, symbols, ports,
    /// the picture switch. Two manifests share a prefix only on equal keys.
    key: String,
    /// The joypad-1 events, frame-sorted: `(frame, mask)`.
    events: Vec<(u64, u16)>,
    /// The first frame whose machine the manifest reads (a checkpoint, or
    /// the end of the run).
    first_read: u64,
    /// The frame the run ends on.
    last: u64,
    /// The manifest asserts the DMA tally / the pooled audio.
    needs_dma: bool,
    needs_audio: bool,
}

/// The shape of a manifest that may share a prefix, or `None`. Eligible: a
/// run bounded in frames whose past the manifest and its observers can say
/// completely, from a state and the copy of what was observed before it.
/// Out (they run as before, alone): `[[poke]]`, `inject_*_at`, `input_at`,
/// an `at_symbol` checkpoint (with `hit`, `until_if`) — the run is keyed on
/// a routine's arrivals, which a state does not count; a `steps` bound;
/// `srm_in` / `srm_out` — a battery file is a dependency of its own;
/// `[asserts.trace]` — a capped ring, whose count could not be added up;
/// `input2`, `mouse`, `superscope` (also in a checkpoint) — only the first
/// joypad's events are carried; an unreadable ROM or an invalid manifest,
/// which `run_one` reports.
fn shape_of(
    index: usize,
    path: &Path,
    rom_hashes: &mut std::collections::HashMap<PathBuf, Option<u64>>,
) -> Option<Shape> {
    let text = std::fs::read_to_string(path).ok()?;
    let m: Manifest = toml::from_str(&text).ok()?;
    let leg_free = |input2: &Option<String>, mouse: &Option<String>, scope: &Option<String>| {
        input2.is_none() && mouse.is_none() && scope.is_none()
    };
    if !m.poke.is_empty()
        || m.inject_nmi_at.is_some()
        || m.inject_irq_at.is_some()
        || m.input_at.is_some()
        || m.steps.is_some()
        || m.srm_in.is_some()
        || m.srm_out.is_some()
        || !m.asserts.trace.is_empty()
        || !leg_free(&m.input2, &m.mouse, &m.superscope)
        || m.checkpoint.iter().any(|c| {
            c.at_symbol.is_some()
                || c.hit.is_some()
                || c.until_if.is_some()
                || c.at_frame.is_none()
                || !leg_free(&c.input2, &c.mouse, &c.superscope)
        })
    {
        return None;
    }
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let rom = dir.join(&m.rom);
    let rom_hash = (*rom_hashes.entry(rom.clone()).or_insert_with(|| {
        let bytes = std::fs::read(&rom).ok()?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&bytes, &mut h);
        Some(std::hash::Hasher::finish(&h))
    }))?;
    let script = build_script(&m, dir).ok()?;
    let events = script
        .events()
        .iter()
        .map(|&(frame, ev)| match ev {
            luna_api::InputEvent::Pad { port: 0, mask } => Some((frame, mask)),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let last_checkpoint = m.checkpoint.iter().filter_map(|c| c.at_frame).max();
    let last = m.frames.unwrap_or(0).max(last_checkpoint.unwrap_or(0));
    // A checkpoint that only feeds inputs (no `values`, `ppu`, `gsu`, `dsp`,
    // `delta` or `fbhash`) reads nothing: the shared beginning may run past
    // it, its inputs being part of the event list that is compared. A
    // `delta` assert measures against the PREVIOUS checkpoint, input-only
    // ones included, so a manifest with any `delta` keeps every checkpoint
    // as a read.
    let reads = |c: &Checkpoint| {
        !c.values.is_empty()
            || !c.ppu.is_empty()
            || !c.gsu.is_empty()
            || !c.dsp.is_empty()
            || !c.delta.is_empty()
            || c.fbhash.is_some()
    };
    let any_delta = m.checkpoint.iter().any(|c| !c.delta.is_empty());
    let first_read = m
        .checkpoint
        .iter()
        .filter(|c| any_delta || reads(c))
        .filter_map(|c| c.at_frame)
        .min()
        .unwrap_or(last)
        .min(last);
    let key = format!(
        "{rom_hash:016x}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
        m.sym.as_ref().map(|s| dir.join(s)),
        m.force_mapper,
        m.region,
        m.power_on,
        m.seed,
        m.firmware,
        m.port1,
        m.port2,
        m.render,
    );
    Some(Shape {
        index,
        key,
        events,
        first_read,
        last,
        needs_dma: m.asserts.dma.is_some(),
        needs_audio: m.asserts.audio_rms_min.is_some(),
    })
}

/// The first frame at which two event lists differ: where one has an event
/// the other has not, or another one. `None` when they are the same.
fn divergence(a: &[(u64, u16)], b: &[(u64, u16)]) -> Option<u64> {
    let n = a.len().min(b.len());
    for k in 0..n {
        if a[k] != b[k] {
            return Some(a[k].0.min(b[k].0));
        }
    }
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Less => Some(b[n].0),
        std::cmp::Ordering::Greater => Some(a[n].0),
    }
}

/// The frame boundary at which `from` can hand its machine to `to`: the
/// events of both are the same before it, `to` reads nothing before it
/// (the picture it reads at frame `c` needs the frame `c - 1` to `c` played
/// by `to` itself), and `from` runs that far. `from_start` is the frame
/// `from` itself resumed from: a state cannot be taken before it. `None`
/// when too few frames would be saved.
fn cut(from: &Shape, to: &Shape, from_start: u64) -> Option<u64> {
    let p = divergence(&from.events, &to.events)
        .unwrap_or(u64::MAX)
        .min(to.first_read.checked_sub(1)?)
        .min(from.last);
    (p >= MIN_SHARED_FRAMES && p >= from_start).then_some(p)
}

/// Manifests that run one after another, and for each but the last the
/// frame at which it takes the state its successor resumes from.
#[derive(Debug, PartialEq, Eq)]
struct Group {
    members: Vec<usize>,
    cuts: Vec<Option<u64>>,
    /// Some member asserts the DMA tally / the pooled audio: all pool them,
    /// so that the state carries them to the one that does.
    pool_dma: bool,
    pool_audio: bool,
}

impl Group {
    fn alone(members: Vec<usize>) -> Self {
        Self {
            cuts: vec![None; members.len()],
            members,
            pool_dma: false,
            pool_audio: false,
        }
    }
}

/// Order the manifests of one key by their events and cut the chain where
/// no state can be handed on: the groups that come out, each a chain whose
/// every link but the last carries a cut.
fn chains(mut shapes: Vec<Shape>) -> Vec<Group> {
    shapes.sort_by(|a, b| (&a.events, a.index).cmp(&(&b.events, b.index)));
    let mut groups: Vec<Group> = Vec::new();
    let mut open: Option<(Vec<&Shape>, Vec<Option<u64>>)> = None;
    let mut start = 0u64;
    let flush = |run: (Vec<&Shape>, Vec<Option<u64>>), groups: &mut Vec<Group>| {
        let (members, mut cuts) = run;
        cuts.push(None);
        groups.push(Group {
            pool_dma: members.iter().any(|m| m.needs_dma),
            pool_audio: members.iter().any(|m| m.needs_audio),
            members: members.iter().map(|m| m.index).collect(),
            cuts,
        });
    };
    for shape in &shapes {
        let Some((members, cuts)) = open.as_mut() else {
            open = Some((vec![shape], Vec::new()));
            start = 0;
            continue;
        };
        let last = members[members.len() - 1];
        if let Some(p) = cut(last, shape, start) {
            cuts.push(Some(p));
            members.push(shape);
            start = p;
        } else {
            let done = open.take().expect("open");
            flush(done, &mut groups);
            open = Some((vec![shape], Vec::new()));
            start = 0;
        }
    }
    if let Some(done) = open {
        flush(done, &mut groups);
    }
    groups
}

/// The groups to run: the manifests chained through a battery file
/// ([`srm_groups`]) and, with `share`, the others that start from the same
/// machine and keep the same input for a while ([`chains`]). Groups are in
/// the order of their first manifest.
fn plan_groups(manifests: &[PathBuf], share: bool) -> Vec<Group> {
    let srm = srm_groups(manifests);
    if !share {
        return srm.into_iter().map(Group::alone).collect();
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut by_key: BTreeMap<String, Vec<Shape>> = BTreeMap::new();
    let mut rom_hashes = std::collections::HashMap::new();
    for members in srm {
        match members[..] {
            [i] => match shape_of(i, &manifests[i], &mut rom_hashes) {
                Some(shape) => by_key.entry(shape.key.clone()).or_default().push(shape),
                None => groups.push(Group::alone(members)),
            },
            _ => groups.push(Group::alone(members)),
        }
    }
    for (_, shapes) in by_key {
        groups.extend(chains(shapes));
    }
    // The order a serial run takes them in, and workers take them in.
    groups.sort_by_key(|g| g.members.iter().copied().min());
    groups
}

fn collect_tomls(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_tomls(&p, out);
        } else if p.extension().is_some_and(|e| e == "toml") {
            out.push(p);
        }
    }
}

/// What `[asserts.dma]` needs from the DMA trace, folded frame by frame so
/// no event is stored: a run of any length fits (`OpenSNES` 2026-09-29, a
/// 200-frame Super FX run hit the old one-million-event cap).
#[derive(Default, Clone)]
struct DmaTally {
    /// VRAM data-port bytes written during active display.
    unsafe_writes: u64,
    /// The first of them: frame, line, channel, VRAM word, source.
    first_unsafe: Option<(u64, u16, u8, u16, u32)>,
    /// Screen-on VRAM bytes per frame (forced blank excluded, issue #217).
    per_frame: BTreeMap<u64, u64>,
    /// A drain filled the ring: the counts may be short.
    overflowed: bool,
}

impl DmaTally {
    fn fold(&mut self, events: &[luna_api::DmaTraceEvent]) {
        if events.len() >= DMA_TRACE_CAP {
            self.overflowed = true;
        }
        // Only the VRAM data ports count (issue #217) — the trace also
        // records OAM/CGRAM/register (H)DMA writes, which don't race the
        // VRAM deadline. A VRAM write is display-safe iff it happened in
        // VBlank OR under forced blank.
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

/// The streams a manifest's asserts pool over the whole run, drained after
/// every frame (or 100k-instruction chunk) so neither ring can overflow:
/// the audio for `audio_rms_min` (issue #211), the DMA trace for
/// `[asserts.dma]`.
struct Pooled {
    audio: Option<Vec<(i16, i16)>>,
    dma: Option<DmaTally>,
}

impl Pooled {
    /// Whether the run must be stepped a frame at a time.
    const fn per_frame(&self) -> bool {
        self.audio.is_some() || self.dma.is_some()
    }

    fn drain(&mut self, em: &mut luna_api::Emulator) -> Result<(), String> {
        if let Some(audio) = self.audio.as_mut() {
            audio.extend(em.drain_audio(usize::MAX).map_err(|e| e.to_string())?);
        }
        if let Some(dma) = self.dma.as_mut() {
            dma.fold(&em.take_dma_trace().map_err(|e| e.to_string())?);
        }
        Ok(())
    }
}

/// The unified event stream of a manifest (issue #212): joypad + mouse +
/// scope entries from the top level and every checkpoint, frame-sorted.
/// `@file` specs resolve relative to the manifest directory.
fn build_script(m: &Manifest, dir: &Path) -> Result<luna_api::InputScript, String> {
    // Input scripts resolve `@file` relative to the manifest directory.
    let resolve = |spec: &str| match spec.strip_prefix('@') {
        Some(rel) => format!("@{}", dir.join(rel).display()),
        None => spec.to_string(),
    };
    let mut script = luna_api::InputScript::new();
    {
        let mut add_leg = |input: &Option<String>,
                           input2: &Option<String>,
                           mouse: &Option<String>,
                           scope: &Option<String>|
         -> Result<(), String> {
            for (spec, port) in [(input, 0u8), (input2, 1)] {
                if let Some(spec) = spec {
                    add_pad_events(&mut script, &resolve(spec), port, m.input_at.is_some())
                        .map_err(|e| format!("input script: {e}"))?;
                }
            }
            if let Some(spec) = mouse {
                script
                    .add_mouse(spec)
                    .map_err(|e| format!("mouse script: {e}"))?;
            }
            if let Some(spec) = scope {
                script
                    .add_scope(spec)
                    .map_err(|e| format!("superscope script: {e}"))?;
            }
            Ok(())
        };
        add_leg(&m.input, &m.input2, &m.mouse, &m.superscope)?;
        for cp in &m.checkpoint {
            add_leg(&cp.input, &cp.input2, &cp.mouse, &cp.superscope)?;
        }
    }
    Ok(script)
}

/// What a run hands to the next one of its prefix-sharing chain: the
/// machine at a frame boundary, and the copy of every observer that
/// accumulates from frame 0 and is not in a save-state (the proof:
/// `luna-api/tests/state_resume_observers.rs`).
#[derive(Clone)]
struct Resume {
    /// The frame boundary the state was taken on, before the input events
    /// due at that frame.
    frame: u64,
    /// The save-state blob.
    blob: Vec<u8>,
    /// Instructions the run had consumed.
    spent: u64,
    /// `WDM` hits and `$21FC` bytes drained so far.
    wdm: Vec<(u32, u8)>,
    nocash: Vec<u8>,
    /// The pooled audio and the DMA tally, when the chain pools them.
    audio: Option<Vec<(i16, i16)>>,
    dma: Option<DmaTally>,
}

/// How a run is linked to the others of its chain; `Link::default()` is a
/// run alone, exactly as `luna test --no-share` runs every manifest.
#[derive(Default)]
struct Link {
    /// Resume from this state instead of power-on.
    resume: Option<Resume>,
    /// Take a state for the next run at this frame boundary.
    snapshot_at: Option<u64>,
    /// The chain pools the DMA tally / the audio for the runs that assert
    /// them, so a run that does not itself still carries them along.
    pool_dma: bool,
    pool_audio: bool,
    /// Output: the state taken for the next run.
    taken: Option<Resume>,
    /// Output: the frame this run resumed from.
    resumed_from: Option<u64>,
}

/// The observers a run keeps from frame 0 outside the machine, and the
/// state it takes for the next run of its chain.
struct Tap {
    /// Take the state when this frame boundary is reached.
    at: Option<u64>,
    taken: Option<Resume>,
    /// What the logs held before the last drain (the machine's logs only
    /// hold what came after).
    wdm: Vec<(u32, u8)>,
    nocash: Vec<u8>,
}

impl Tap {
    /// Take the state of `em`, now at boundary `frame`: drain every
    /// observer into the copy a later run starts from.
    fn capture(
        &mut self,
        em: &mut luna_api::Emulator,
        frame: u64,
        spent: u64,
        pooled: &mut Pooled,
    ) -> Result<(), String> {
        pooled.drain(em)?;
        self.wdm
            .extend(em.take_wdm_log().map_err(|e| e.to_string())?);
        self.nocash
            .extend(em.take_nocash_log().map_err(|e| e.to_string())?);
        let blob = em.save_state().map_err(|e| e.to_string())?;
        self.taken = Some(Resume {
            frame,
            blob,
            spent,
            wdm: self.wdm.clone(),
            nocash: self.nocash.clone(),
            audio: pooled.audio.clone(),
            dma: pooled.dma.clone(),
        });
        Ok(())
    }
}

/// Run one manifest. `Err` = manifest/setup problem (exit 2 at the top
/// level); assert failures land in the returned outcome.
fn run_one(path: &Path, render_all: bool) -> Result<TestOutcome, String> {
    run_linked(path, render_all, &mut Link::default())
}

/// [`run_one`] as a link of a prefix-sharing chain (see [`Link`]).
fn run_linked(path: &Path, render_all: bool, link: &mut Link) -> Result<TestOutcome, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("reading manifest: {e}"))?;
    let m: Manifest = toml::from_str(&text).map_err(|e| parse_error(&e))?;
    // Checked here rather than left to the ROM loader, whose message names
    // the CLI flag (`--force-region`) a manifest author never typed.
    if let Some(r) = &m.region
        && luna_api::parse_region(r).is_none()
    {
        return Err(format!("unknown `region` '{r}' (ntsc, pal)"));
    }
    if m.render == Some(false) {
        for (set, key) in [
            (m.asserts.fbhash.is_some(), "asserts.fbhash"),
            (
                m.checkpoint.iter().any(|c| c.fbhash.is_some()),
                "checkpoint.fbhash",
            ),
            (m.screenshot.is_some(), "screenshot"),
        ] {
            if set {
                return Err(format!(
                    "`render = false` leaves the picture uncomputed: remove `{key}` or the key"
                ));
            }
        }
    }
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path.file_stem().map_or_else(
        || path.display().to_string(),
        |s| s.to_string_lossy().into_owned(),
    );

    // Run bound: `frames` XOR `steps`; checkpoints alone are enough (the
    // last `at_frame` bounds the run), and `frames` may extend past them.
    let bound = match (m.frames, m.steps) {
        (Some(_), Some(_)) => return Err("`frames` and `steps` are mutually exclusive".into()),
        (Some(f), None) => Some(Bound::Frames(f)),
        (None, Some(s)) => Some(Bound::Steps(s)),
        (None, None) if !m.checkpoint.is_empty() => None,
        (None, None) => {
            return Err("one of `frames`, `steps` or `[[checkpoint]]`s is required".into());
        }
    };
    if m.steps.is_some() && !m.checkpoint.is_empty() {
        return Err("`steps` cannot be combined with `[[checkpoint]]`s (use `frames`)".into());
    }
    let mut prev_frame: Option<u64> = None;
    let mut prev_hit: BTreeMap<&str, u64> = BTreeMap::new();
    for (i, cp) in m.checkpoint.iter().enumerate() {
        match (cp.at_frame, cp.at_symbol.as_deref()) {
            (Some(frame), None) => {
                if cp.hit.is_some() {
                    return Err(format!("checkpoint {}: `hit` goes with `at_symbol`", i + 1));
                }
                if let Some(prev) = prev_frame.filter(|&p| frame <= p) {
                    return Err(format!(
                        "checkpoint at_frame values must increase (checkpoint {} is at {frame} after {prev})",
                        i + 1,
                    ));
                }
                prev_frame = Some(frame);
            }
            (None, Some(sym)) => {
                let hit = cp.hit.unwrap_or(1);
                if hit == 0 {
                    return Err(format!("checkpoint {}: `hit` counts from 1", i + 1));
                }
                // Arrivals are counted from power-on, so a later checkpoint
                // on the same routine must ask for a later one. An `until_if`
                // checkpoint counts from the checkpoint before it, and its
                // arrival is only known by playing: it takes no part.
                if cp.until_if.is_some() {
                    continue;
                }
                if let Some(&prev) = prev_hit.get(sym).filter(|&&p| hit <= p) {
                    return Err(format!(
                        "checkpoint {}: `{sym}` hit {hit} comes after hit {prev} — hits count \
                         from power-on and must increase",
                        i + 1
                    ));
                }
                prev_hit.insert(sym, hit);
            }
            _ => {
                return Err(format!(
                    "checkpoint {}: exactly one of `at_frame` and `at_symbol` is required",
                    i + 1
                ));
            }
        }
        for d in cp.delta.values() {
            let dir = d.dir();
            if !matches!(dir, "increased" | "decreased" | "changed" | "unchanged") {
                return Err(format!(
                    "unknown delta direction `{dir}` (increased, decreased, changed, unchanged)"
                ));
            }
        }
    }

    // Firmware gate (issue #212): a manifest that needs a coprocessor
    // blob luna's firmware folder doesn't have SKIPs instead of failing
    // — CI machines can't ship Sony firmware.
    if let Some(fw) = &m.firmware {
        let present = luna_api::Emulator::firmware_dir().is_some_and(|d| d.join(fw).is_file());
        if !present {
            return Ok(TestOutcome {
                name,
                path: path.to_path_buf(),
                failures: Vec::new(),
                fbhash: None,
                block_mismatches: Vec::new(),
                power_on: power_on_label(&m),
                seed: power_on_seed(&m),
                region: region_label(&m),
                skipped: Some(format!("firmware `{fw}` not installed")),
                symbol_checkpoints: Vec::new(),
                checkpoint_hashes: Vec::new(),
            });
        }
    }

    let mut script = build_script(&m, dir)?;
    let (mouse_used, scope_used) = (script.uses_mouse(), script.uses_scope());

    let mut em = luna_api::Emulator::new();
    // `power_on = "random"` in a manifest is always seeded (default 1):
    // a CI failure must replay byte-for-byte.
    let power_on = match m.power_on.as_deref().map(str::to_ascii_lowercase) {
        Some(ref p) if p == "random" => Some(format!("random={}", m.seed.unwrap_or(1))),
        other => other,
    };
    load_rom_into(
        &mut em,
        &dir.join(&m.rom),
        m.force_mapper.as_deref(),
        m.region.as_deref(),
        None,
        power_on.as_deref(),
    )?;
    if m.render == Some(false) {
        em.set_rendering(false).map_err(|e| e.to_string())?;
    }
    if let Some(sym) = &m.sym {
        em.load_symbols(&dir.join(sym))
            .map_err(|e| format!("loading symbols: {e}"))?;
    }
    let [port1, port2] = resolve_ports(
        m.port1.as_deref(),
        m.port2.as_deref(),
        mouse_used,
        scope_used,
    )?;
    em.set_port_device(0, port1).map_err(|e| e.to_string())?;
    em.set_port_device(1, port2).map_err(|e| e.to_string())?;
    // Battery SRAM seed (issue #212) — before any stepping, like --srm-in.
    if let Some(srm) = &m.srm_in {
        let data =
            std::fs::read(dir.join(srm)).map_err(|e| format!("srm_in {}: {e}", srm.display()))?;
        em.load_sram(&data).map_err(|e| e.to_string())?;
    }
    // DMA-discipline ceilings need the DMA trace (issue #212).
    if m.asserts.dma.is_some() || link.pool_dma {
        em.enable_dma_trace(DMA_TRACE_CAP)
            .map_err(|e| e.to_string())?;
    }
    // The SDK assert/log channels back the wdm/nocash asserts.
    let _ = em.enable_wdm_log();
    let _ = em.enable_nocash_log();
    // Requested trace counters (issue #205): enable before the run with a
    // cap comfortably above the asserted minimum.
    for (trace, spec) in &m.asserts.trace {
        let cap = usize::try_from(spec.min.saturating_add(10_000)).unwrap_or(usize::MAX);
        enable_trace(&mut em, trace, cap).map_err(|e| format!("asserts.trace.{trace}: {e}"))?;
    }

    // The whole run's frame horizon: the later of the top-level `frames`
    // bound and the last checkpoint.
    let last_cp_frame = m
        .checkpoint
        .iter()
        .filter_map(|c| c.at_frame)
        .max()
        .unwrap_or(0);
    // Anything keyed on a routine — a checkpoint, or the input script's
    // clock — makes the whole run a watching one.
    let by_symbol = m.checkpoint.iter().any(|c| c.at_symbol.is_some())
        || m.input_at.is_some()
        || !m.poke.is_empty()
        || m.inject_nmi_at.is_some()
        || m.inject_irq_at.is_some();
    if by_symbol && !matches!(bound, Some(Bound::Frames(_))) {
        // A routine that is never reached must end the run somewhere.
        return Err(
            "`at_symbol` checkpoints, `input_at`, `[[poke]]` and `inject_*_at` need `frames`: the frame \
             the run gives up at when a routine is not reached"
                .into(),
        );
    }
    if let Some(sym) = &m.input_at {
        let pc = resolve_key(&em, sym).map_err(|e| format!("input_at `{sym}`: {e}"))?;
        script.set_clock_pc(pc);
    }
    // Resolve every watched routine once (the symbols are loaded by now).
    let mut watch = SymbolWatch {
        pcs: Vec::new(),
        counts: Vec::new(),
        pokes: Vec::new(),
        conditions: Vec::new(),
        poke_error: None,
        hashes: Vec::new(),
    };
    for p in &m.poke {
        let hit = p.hit.unwrap_or(1);
        let label = match &p.until_if {
            Some(c) => format!("poke@{}#{hit} if `{c}`", p.at_symbol),
            None => format!("poke@{}#{hit}", p.at_symbol),
        };
        if hit == 0 {
            return Err(format!("{label}: `hit` counts from 1"));
        }
        let condition = compile_until_if(&em, p.until_if.as_deref(), &label)?;
        let at = resolve_key(&em, &p.at_symbol).map_err(|e| format!("{label}: {e}"))?;
        let mut writes = Vec::with_capacity(p.values.len());
        for (key, &value) in &p.values {
            let addr = resolve_key(&em, key).map_err(|e| format!("{label} values.{key}: {e}"))?;
            let value = u16::try_from(value)
                .map_err(|_| format!("{label} values.{key}: {value} does not fit in 16 bits"))?;
            let fit = if value <= 0xFF { 1 } else { 2 };
            let bytes = value.to_le_bytes();
            let width = usize::from(value_width(None, fit, em.symbol_size(key)));
            writes.push((addr, bytes[..width].to_vec()));
        }
        let pc = watch.index_of(at);
        watch.pokes.push(PendingPoke {
            pc,
            hit,
            condition,
            matches: 0,
            label,
            writes,
            inject: None,
            done: false,
        });
    }
    for (kind, specs) in [
        (luna_api::InterruptKind::Nmi, &m.inject_nmi_at),
        (luna_api::InterruptKind::Irq, &m.inject_irq_at),
    ] {
        let Some(specs) = specs else { continue };
        let key = match kind {
            luna_api::InterruptKind::Nmi => "inject_nmi_at",
            luna_api::InterruptKind::Irq => "inject_irq_at",
        };
        for g in crate::state::PokeGroup::injections(kind, &specs.to_vec())? {
            let label = format!("{key}@{}#{}", g.at, g.hit);
            let at = resolve_key(&em, &g.at).map_err(|e| format!("{label}: {e}"))?;
            let pc = watch.index_of(at);
            watch.pokes.push(PendingPoke {
                pc,
                hit: g.hit,
                condition: None,
                matches: 0,
                label,
                writes: Vec::new(),
                inject: Some(kind),
                done: false,
            });
        }
    }
    let mut cp_pc: Vec<Option<usize>> = Vec::with_capacity(m.checkpoint.len());
    for cp in &m.checkpoint {
        cp_pc.push(match &cp.at_symbol {
            None => None,
            Some(sym) => {
                let addr = resolve_key(&em, sym).map_err(|e| format!("at_symbol `{sym}`: {e}"))?;
                Some(watch.index_of(addr))
            }
        });
    }
    for (cp, pc) in m.checkpoint.iter().zip(&cp_pc) {
        let entry = match (&cp.until_if, pc) {
            (None, _) => None,
            (Some(_), None) => {
                return Err("a [[checkpoint]] `until_if` needs `at_symbol`".into());
            }
            (Some(text), Some(pc)) => {
                compile_until_if(&em, Some(text), "checkpoint `until_if`")?.map(|e| (*pc, e, 0))
            }
        };
        watch.conditions.push(entry);
    }
    let mut symbol_checkpoints: Vec<SymbolCheckpoint> = Vec::new();
    let final_frame = match bound {
        Some(Bound::Frames(f)) => f.max(last_cp_frame),
        _ => last_cp_frame,
    };
    let plan = if render_all {
        RenderPlan::AsIs
    } else {
        picture_plan(&m, final_frame)
    };
    plan.sync(&mut em);
    let total_budget = match bound {
        Some(Bound::Steps(s)) => s,
        _ => final_frame.saturating_mul(FRAME_BUDGET),
    };

    let mut failures = Vec::new();
    let mut spent = 0u64;
    // Baseline snapshot for the first checkpoint's deltas.
    let mut delta_prev: BTreeMap<String, i64> = BTreeMap::new();
    snapshot_deltas(&mut em, &m.checkpoint, 0, &mut delta_prev);

    // audio_rms_min needs the WHOLE sample stream: the APU ring holds
    // 512 ms and drops NEW samples when full, so a single end-of-run
    // drain only ever sees the boot silence (issue #211). Drain after
    // every stepping leg instead and pool the stream.
    let mut pooled = Pooled {
        audio: (m.asserts.audio_rms_min.is_some() || link.pool_audio).then(Vec::new),
        dma: (m.asserts.dma.is_some() || link.pool_dma).then(DmaTally::default),
    };
    // A run that resumes from the state its chain predecessor took: the
    // machine, then every observer as the predecessor had it at that
    // frame. Only a manifest with no routine to watch is ever linked.
    let mut tap = Tap {
        at: link.snapshot_at.filter(|_| !by_symbol),
        taken: None,
        wdm: Vec::new(),
        nocash: Vec::new(),
    };
    if let Some(r) = link.resume.take().filter(|_| !by_symbol)
        && r.audio.is_some() == pooled.audio.is_some()
        && r.dma.is_some() == pooled.dma.is_some()
        && r.spent <= total_budget
        && em.load_state(&r.blob).is_ok()
    {
        // `load_state` drops every observer: enable them again, as above.
        let _ = em.enable_wdm_log();
        let _ = em.enable_nocash_log();
        if pooled.dma.is_some() {
            em.enable_dma_trace(DMA_TRACE_CAP)
                .map_err(|e| e.to_string())?;
        }
        // The loaded machine keeps the picture switch of the fresh one.
        plan.sync(&mut em);
        spent = r.spent;
        // The events before the state's frame are in the machine.
        let mut rest = luna_api::InputScript::new();
        rest.extend(script.events().iter().filter(|e| e.0 >= r.frame).copied());
        script = rest;
        pooled.audio.clone_from(&r.audio);
        pooled.dma.clone_from(&r.dma);
        tap.wdm.clone_from(&r.wdm);
        tap.nocash.clone_from(&r.nocash);
        link.resumed_from = Some(r.frame);
        if tap.at == Some(r.frame) {
            // The next run starts where this one did.
            tap.taken = Some(r);
            tap.at = None;
        }
    }
    // Advance to `frame`, draining the audio ring often enough that it
    // can never overflow between drains (one frame ≈ 533 samples vs the
    // 16384-sample ring): frame-at-a-time when pooling, one bounded call
    // otherwise (zero overhead for manifests without the assert).
    let advance = |em: &mut luna_api::Emulator,
                   frame: u64,
                   spent: &mut u64,
                   pooled: &mut Pooled|
     -> Result<(), String> {
        if !pooled.per_frame() {
            // Cut the run into legs that start on a frame boundary, so the
            // picture is composed only on the frames that are read.
            loop {
                let cur = em.frame_count().map_err(|e| e.to_string())?;
                let (to, on) = plan.leg(cur, frame).unwrap_or((frame, true));
                if matches!(plan, RenderPlan::Frames(_)) && cur < frame {
                    em.set_rendering(on).map_err(|e| e.to_string())?;
                }
                let before = *spent;
                *spent += em.step_to_frame_bounded(to, total_budget.saturating_sub(*spent));
                let now = em.frame_count().map_err(|e| e.to_string())?;
                if now >= frame || *spent == before {
                    return Ok(());
                }
            }
        }
        loop {
            let cur = em.state().scheduler.frame_count;
            pooled.drain(em)?;
            if cur >= frame || total_budget.saturating_sub(*spent) == 0 {
                return Ok(());
            }
            if matches!(plan, RenderPlan::Frames(_)) {
                em.set_rendering(plan.render_next(cur))
                    .map_err(|e| e.to_string())?;
            }
            let stepped = em.step_to_frame_bounded(cur + 1, total_budget.saturating_sub(*spent));
            *spent += stepped;
            if stepped == 0 {
                return Ok(());
            }
        }
    };
    // Chase each due event's frame and apply it on arrival; an event the
    // budget never reaches does not fire (the luna-api rule, issue #126).
    let drive_plain = |em: &mut luna_api::Emulator,
                       target_frame: u64,
                       spent: &mut u64,
                       script: &mut luna_api::InputScript,
                       pooled: &mut Pooled|
     -> Result<(), String> {
        while let Some(frame) = script.next_frame().filter(|&f| f <= target_frame) {
            advance(em, frame, spent, pooled)?;
            let now = em.frame_count().map_err(|e| e.to_string())?;
            if now < frame {
                break;
            }
            script.apply_due(em, now).map_err(|e| e.to_string())?;
        }
        advance(em, target_frame, spent, pooled)
    };
    // `drive_plain`, taking the state for the next run of the chain when
    // the boundary it waits for is crossed: the machine stands on frame
    // `at`, the events of the frames before it applied, those due at `at`
    // not yet.
    let drive_to = |em: &mut luna_api::Emulator,
                    target_frame: u64,
                    spent: &mut u64,
                    script: &mut luna_api::InputScript,
                    pooled: &mut Pooled,
                    tap: &mut Tap|
     -> Result<(), String> {
        if let Some(at) = tap.at {
            let cur = em.frame_count().map_err(|e| e.to_string())?;
            if cur < at && at <= target_frame {
                tap.at = None;
                drive_plain(em, at - 1, spent, script, pooled)?;
                advance(em, at, spent, pooled)?;
                if em.frame_count().map_err(|e| e.to_string())? == at {
                    tap.capture(em, at, *spent, pooled)?;
                }
            }
        }
        drive_plain(em, target_frame, spent, script, pooled)
    };

    // Checkpoints in order, then the final bound.
    for (i, cp) in m.checkpoint.iter().enumerate() {
        let label = if !by_symbol {
            // No routine to watch: the frame-bounded driver, as ever.
            let frame = cp.at_frame.unwrap_or(0);
            drive_to(
                &mut em,
                frame,
                &mut spent,
                &mut script,
                &mut pooled,
                &mut tap,
            )?;
            format!("checkpoint@{frame}")
        } else if let (Some(sym), Some(pc)) = (&cp.at_symbol, cp_pc[i]) {
            let hit = cp.hit.unwrap_or(1);
            let reached = drive_watching(
                &mut em,
                &mut script,
                &mut pooled,
                &mut watch,
                &plan,
                final_frame,
                Some((pc, hit, i)),
            )?;
            let frame = em.frame_count().map_err(|e| e.to_string())?;
            let line = em.beam().map_or(0, |(line, _)| line);
            let arrival = watch.counts[pc];
            symbol_checkpoints.push(SymbolCheckpoint {
                at_symbol: sym.clone(),
                hit,
                until_if: cp.until_if.clone(),
                arrival,
                reached,
                frame,
                line,
            });
            let cond = cp
                .until_if
                .as_ref()
                .map(|c| format!(" if `{c}`"))
                .unwrap_or_default();
            if !reached {
                // Asserting on wherever the run gave up would compare
                // against a state the manifest never meant.
                let held = watch.conditions[i]
                    .as_ref()
                    .map(|(_, _, held)| format!(", {held} where it held"))
                    .unwrap_or_default();
                failures.push(format!(
                    "checkpoint@{sym}#{hit}{cond}: not reached by frame {frame} (reached {arrival} \
                     time(s){held})"
                ));
                snapshot_deltas(&mut em, &m.checkpoint, i + 1, &mut delta_prev);
                continue;
            }
            if cp.until_if.is_some() {
                format!(
                    "checkpoint@{sym}#{hit}{cond} (arrival {arrival}, frame {frame}, line {line})"
                )
            } else {
                format!("checkpoint@{sym}#{hit} (frame {frame}, line {line})")
            }
        } else {
            let frame = cp.at_frame.unwrap_or(0);
            drive_watching(
                &mut em,
                &mut script,
                &mut pooled,
                &mut watch,
                &plan,
                frame,
                None,
            )?;
            let now = em.frame_count().map_err(|e| e.to_string())?;
            if now > frame {
                failures.push(format!(
                    "checkpoint@{frame}: frame {frame} was already past (the previous \
                     checkpoint stopped in frame {now})"
                ));
                snapshot_deltas(&mut em, &m.checkpoint, i + 1, &mut delta_prev);
                continue;
            }
            format!("checkpoint@{frame}")
        };
        if let Some(want) = &cp.fbhash {
            let now = em.frame_count().map_err(|e| e.to_string())?;
            let mut hash = CheckpointHash {
                cp: i,
                label: label.clone(),
                want: want.clone(),
                // At a frame the picture is there; after an arrival it is
                // the next frame's, complete when the one after begins.
                due: if cp.at_symbol.is_some() { now + 2 } else { now },
                got: None,
                failure: None,
            };
            hash.measure(&em);
            watch.hashes.push(hash);
        }
        for (key, assert) in &cp.values {
            match check_value(&mut em, key, assert) {
                Ok(None) => {}
                Ok(Some(msg)) => failures.push(format!("{label} {msg}")),
                Err(e) => failures.push(format!("{label} values.{key}: {e}")),
            }
        }
        if let Err(e) = check_dsp(&em, &cp.dsp, &format!("{label} "), &mut failures) {
            failures.push(format!("{label} {e}"));
        }
        if !cp.ppu.is_empty() || !cp.gsu.is_empty() {
            let (ppu, gsu) = state_blocks(&mut em);
            check_state_block(ppu, "ppu", &cp.ppu, &format!("{label} "), &mut failures);
            check_state_block(gsu, "gsu", &cp.gsu, &format!("{label} "), &mut failures);
        }
        for (key, d) in &cp.delta {
            let prev = delta_prev.get(key).copied();
            match read_value(&mut em, key, d.width()) {
                Ok(cur) => {
                    let Some(prev) = prev else { continue };
                    let ok = match d.dir() {
                        "increased" => cur > prev,
                        "decreased" => cur < prev,
                        "changed" => cur != prev,
                        _ => cur == prev, // "unchanged" (validated above)
                    };
                    if !ok {
                        failures.push(format!(
                            "{label} delta.{key}: expected {}, was {prev:#X} -> {cur:#X}",
                            d.dir()
                        ));
                    }
                }
                Err(e) => failures.push(format!("{label} delta.{key}: {e}")),
            }
        }
        // This checkpoint becomes the next one's baseline.
        snapshot_deltas(&mut em, &m.checkpoint, i + 1, &mut delta_prev);
        // Its picture is read: back to the plan, on the frame boundary it
        // stopped on (an `at_symbol` checkpoint stopped mid-frame, and the
        // switch already stands as the last boundary left it).
        if cp.at_frame.is_some() {
            plan.sync(&mut em);
        }
    }
    match bound {
        Some(Bound::Frames(_)) if by_symbol => {
            drive_watching(
                &mut em,
                &mut script,
                &mut pooled,
                &mut watch,
                &plan,
                final_frame,
                None,
            )?;
        }
        Some(Bound::Frames(_)) | None => {
            drive_to(
                &mut em,
                final_frame,
                &mut spent,
                &mut script,
                &mut pooled,
                &mut tap,
            )?;
        }
        Some(Bound::Steps(s)) => {
            // No checkpoints (validated above): input entries then the rest.
            drive_to(
                &mut em,
                u64::MAX,
                &mut spent,
                &mut script,
                &mut pooled,
                &mut tap,
            )?;
            // Chunked so the 512 ms audio ring can never overflow
            // between drains (issue #211).
            let mut left = s.saturating_sub(spent);
            while left > 0 {
                let chunk = left.min(100_000);
                em.step(chunk).map_err(|e| e.to_string())?;
                left -= chunk;
                if pooled.per_frame() {
                    pooled.drain(&mut em)?;
                }
            }
        }
    }

    // A write that never happened, or that the machine refused, fails the
    // test: every assert after it reads a state the manifest did not mean.
    if let Some(e) = watch.poke_error.take() {
        failures.push(e);
    }
    for h in &mut watch.hashes {
        h.measure(&em);
        match &h.got {
            Some(got) if got.eq_ignore_ascii_case(&h.want) => {}
            Some(got) => {
                let line = format!(
                    "{} {FBHASH_MISMATCH} {}, got {got} (run `luna test --update` after an \
                     intended render change)",
                    h.label, h.want
                );
                failures.push(line.clone());
                h.failure = Some(line);
            }
            None => failures.push(format!(
                "{} fbhash: the run ends at frame {final_frame}, before the frame after the \
                 arrival is complete (raise `frames`)",
                h.label
            )),
        }
    }
    for p in watch.pokes.iter().filter(|p| !p.done) {
        failures.push(format!(
            "{}: not reached by frame {final_frame} (reached {} time(s)); nothing was {}",
            p.label,
            watch.counts[p.pc],
            if p.inject.is_some() {
                "injected"
            } else {
                "written"
            }
        ));
    }

    // ---- Final asserts ----
    if m.asserts.wdm_empty == Some(true) {
        let mut hits = std::mem::take(&mut tap.wdm);
        hits.extend(em.take_wdm_log().map_err(|e| e.to_string())?);
        if !hits.is_empty() {
            let (pc, operand) = hits[0];
            failures.push(format!(
                "wdm_empty: {} assertion(s) fired — first at PC=${pc:06X} operand=${operand:02X}",
                hits.len()
            ));
        }
    }
    if let Some(needle) = &m.asserts.nocash_contains {
        let mut log = std::mem::take(&mut tap.nocash);
        log.extend(em.take_nocash_log().map_err(|e| e.to_string())?);
        let text = String::from_utf8_lossy(&log).into_owned();
        if !text.contains(needle) {
            failures.push(format!(
                "nocash_contains: `{needle}` not found in TTY output ({} bytes captured)",
                text.len()
            ));
        }
    }
    let measured_fbhash = em.frame_hash(false).map(|h| format!("{h:016x}")).ok();
    if let Some(want) = &m.asserts.fbhash {
        match &measured_fbhash {
            Some(got) if got.eq_ignore_ascii_case(want) => {}
            Some(got) => failures.push(format!(
                "{FBHASH_MISMATCH} {want}, got {got} (run `luna test --update` after an intended render change)"
            )),
            None => failures.push("fbhash: no frame rendered".into()),
        }
    }
    if let Some(min) = m.asserts.audio_rms_min {
        // The stream pooled across the whole run (issue #211) plus
        // whatever the ring still holds.
        pooled.drain(&mut em)?;
        let audio = pooled.audio.as_deref().unwrap_or_default();
        let rms = crate::diff_audio::rms(audio);
        if rms < min {
            failures.push(format!(
                "audio_rms_min: RMS {rms:.1} < {min} over {} samples",
                audio.len()
            ));
        }
    }
    for (key, assert) in &m.asserts.values {
        match check_value(&mut em, key, assert) {
            Ok(None) => {}
            Ok(Some(msg)) => failures.push(msg),
            Err(e) => failures.push(format!("values.{key}: {e}")),
        }
    }
    let mut block_mismatches = Vec::new();
    for (key, block) in &m.asserts.blocks {
        match check_block(&mut em, key, block) {
            Ok(None) => {}
            Ok(Some(mismatch)) => {
                failures.push(mismatch.to_string());
                block_mismatches.push(mismatch);
            }
            Err(e) => failures.push(format!("blocks.{key}: {e}")),
        }
    }
    for (trace, spec) in &m.asserts.trace {
        match take_trace_count(&mut em, trace) {
            Ok(n) if n >= spec.min => {}
            Ok(n) => failures.push(format!(
                "trace.{trace}: {n} event(s) recorded, expected >= {}",
                spec.min
            )),
            Err(e) => failures.push(format!("trace.{trace}: {e}")),
        }
    }
    // [asserts.dsp] — the S-DSP register file (issue #212).
    check_dsp(&em, &m.asserts.dsp, "", &mut failures)?;
    // [asserts.ppu] — the PPU registers, named as the state JSON prints
    // them (`OpenSNES` ask, 2026-09-17).
    if !m.asserts.ppu.is_empty() || !m.asserts.gsu.is_empty() {
        let (ppu, gsu) = state_blocks(&mut em);
        check_state_block(ppu, "ppu", &m.asserts.ppu, "", &mut failures);
        check_state_block(gsu, "gsu", &m.asserts.gsu, "", &mut failures);
    }
    // [asserts.footprint] — non-zero-byte floors per space (issue #212).
    for (space, spec) in &m.asserts.footprint {
        let bytes: Vec<u8> = match space.as_str() {
            "wram" => em.wram_snapshot().map_err(|e| e.to_string())?,
            "vram" => em.peek_vram(0, 0x1_0000).map_err(|e| e.to_string())?,
            "aram" => em.peek_aram(0, 0x1_0000).map_err(|e| e.to_string())?,
            "cgram" => em
                .peek_cgram()
                .map_err(|e| e.to_string())?
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect(),
            "oam" => em.peek_oam().map_err(|e| e.to_string())?,
            other => {
                return Err(format!(
                    "asserts.footprint.{other}: unknown space (wram, vram, cgram, oam, aram)"
                ));
            }
        };
        let nonzero = bytes.iter().filter(|&&b| b != 0).count() as u64;
        if nonzero < spec.nonzero_min {
            failures.push(format!(
                "footprint.{space}: {nonzero} non-zero byte(s), expected >= {}",
                spec.nonzero_min
            ));
        }
    }
    // [asserts.dma] — DMA-discipline ceilings from the trace (issue #212),
    // counted frame by frame as the run went (see `DmaTally`).
    if let Some(dma) = &m.asserts.dma {
        pooled.drain(&mut em)?;
        let tally = pooled.dma.take().unwrap_or_default();
        if tally.overflowed {
            failures.push(format!(
                "dma: one frame's DMA trace filled its {DMA_TRACE_CAP}-event ring — counts \
                 would under-report"
            ));
        }
        if let Some(max) = dma.unsafe_writes
            && tally.unsafe_writes > max
        {
            // Name the first offender so a disagreement with an external
            // bucketing is diagnosable at a glance (issue #217).
            let (frame, line, ch, word, src) = tally.first_unsafe.unwrap_or_default();
            failures.push(format!(
                "dma.unsafe_writes: {} VRAM byte(s) written during active \
                 display, expected <= {max} (first: frame {frame} line {line} ch{ch} \
                 vram_word ${word:04X} src ${src:06X})",
                tally.unsafe_writes
            ));
        }
        if let Some(max) = dma.max_vblank_bytes
            && let Some((frame, &n)) = tally.per_frame.iter().max_by_key(|&(_, n)| *n)
            && n > max
        {
            failures.push(format!(
                "dma.max_vblank_bytes: frame {frame} transferred {n} \
                 screen-on VRAM byte(s), expected <= {max}"
            ));
        }
    }
    // [asserts.oam] — decoded sprite structure (issue #218).
    if let Some(oam) = &m.asserts.oam {
        let sprites = em.decode_sprites().map_err(|e| e.to_string())?;
        if let Some(assert) = &oam.visible {
            // The probe's on-screen predicate: 0 <= y < 224, -32 < x < 256.
            let visible = sprites
                .iter()
                .filter(|s| u16::from(s.y) < 224 && s.x > -32 && s.x < 256)
                .count() as i64;
            match normalize_assert(assert) {
                Ok((cmp, _)) => {
                    if let Some(msg) = eval_cmp("oam.visible", visible, &cmp) {
                        failures.push(msg);
                    }
                }
                Err(e) => return Err(format!("asserts.oam.visible: {e}")),
            }
        }
        for (idx_key, fields) in &oam.sprites {
            let idx: usize = idx_key
                .parse()
                .ok()
                .filter(|&i| i < sprites.len())
                .ok_or_else(|| format!("asserts.oam.sprites.{idx_key}: index must be 0-127"))?;
            let s = &sprites[idx];
            for (field, assert) in fields {
                let got: i64 = match field.as_str() {
                    "x" => s.x.into(),
                    "y" => s.y.into(),
                    "tile" => s.tile.into(),
                    "palette" => s.palette.into(),
                    "priority" => s.priority.into(),
                    "hflip" => s.h_flip.into(),
                    "vflip" => s.v_flip.into(),
                    "w" => s.w.into(),
                    "h" => s.h.into(),
                    other => {
                        return Err(format!(
                            "asserts.oam.sprites.{idx_key}.{other}: unknown field \
                             (x, y, tile, palette, priority, hflip, vflip, w, h)"
                        ));
                    }
                };
                let cmp = match assert {
                    OamFieldAssert::Flag(b) => CmpSpec {
                        eq: Some(i64::from(*b)),
                        ..Default::default()
                    },
                    OamFieldAssert::Val(v) => match normalize_assert(v) {
                        Ok((cmp, _)) => cmp,
                        Err(e) => {
                            return Err(format!("asserts.oam.sprites.{idx_key}.{field}: {e}"));
                        }
                    },
                };
                if let Some(msg) = eval_cmp(&format!("oam.sprites.{idx_key}.{field}"), got, &cmp) {
                    failures.push(msg);
                }
            }
        }
    }
    // srm_out — the write half of a power-cycle test (issue #212).
    if let Some(srm) = &m.srm_out {
        let dest = dir.join(srm);
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&dest, em.sram()).map_err(|e| format!("srm_out {}: {e}", dest.display()))?;
    }

    if let Some(shot) = &m.screenshot {
        let dest = dir.join(shot);
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match em.render_frame_png(false) {
            Ok(png) => {
                if let Err(e) = std::fs::write(&dest, png) {
                    eprintln!("warning: writing {}: {e}", dest.display());
                }
            }
            Err(e) => eprintln!("warning: rendering screenshot: {e}"),
        }
    }

    link.taken = tap.taken.take();
    Ok(TestOutcome {
        name,
        path: path.to_path_buf(),
        failures,
        fbhash: measured_fbhash,
        block_mismatches,
        power_on: power_on_label(&m),
        seed: power_on_seed(&m),
        region: region_label(&m),
        skipped: None,
        symbol_checkpoints,
        checkpoint_hashes: watch.hashes,
    })
}

/// The manifest's `power_on` as the report prints it (`zero` when absent).
fn power_on_label(m: &Manifest) -> String {
    m.power_on
        .as_deref()
        .map_or_else(|| "zero".to_string(), str::to_ascii_lowercase)
}

/// The video standard the manifest forced, lower-cased; `None` when it
/// leaves the choice to the cartridge header.
/// A manifest parse error, with the one case TOML's own message leaves
/// unexplained: `region` and its older spelling `force_region` are the
/// same key, so writing both reads as a duplicate of the one not written.
fn parse_error(e: &toml::de::Error) -> String {
    let hint = if e.message().contains("duplicate field `region`") {
        "\n`force_region` is the older name of `region`: keep only one of them"
    } else {
        ""
    };
    format!("parsing manifest: {e}{hint}")
}

fn region_label(m: &Manifest) -> Option<String> {
    m.region.as_deref().map(str::to_ascii_lowercase)
}

/// The seed a `random` manifest ran with (default 1); `None` otherwise.
fn power_on_seed(m: &Manifest) -> Option<u64> {
    (power_on_label(m) == "random").then(|| m.seed.unwrap_or(1))
}

enum Bound {
    Frames(u64),
    Steps(u64),
}

/// Compile a manifest's `until_if`, or name it in the error.
fn compile_until_if(
    em: &luna_api::Emulator,
    text: Option<&str>,
    label: &str,
) -> Result<Option<luna_api::Expression>, String> {
    text.map(|t| {
        em.compile_expression(t, luna_api::ExprCpu::Snes)
            .ok_or_else(|| format!("{label}: `{t}` is not a valid expression"))
    })
    .transpose()
}

/// Advance to frame `to_frame` while counting arrivals on the watched
/// routines (issue #269); with `stop = (pc index, hit)`, end the run the
/// moment that routine is reached for the `hit`-th time since power-on.
/// Returns whether it was. Input events fire on their frames either way,
/// and the per-frame pools are drained as the frame-bounded driver does.
fn drive_watching(
    em: &mut luna_api::Emulator,
    script: &mut luna_api::InputScript,
    pooled: &mut Pooled,
    watch: &mut SymbolWatch,
    plan: &RenderPlan,
    to_frame: u64,
    stop: Option<(usize, u64, usize)>,
) -> Result<bool, String> {
    // `(routine, hit, checkpoint)`: with `until_if`, `hit` counts the
    // arrivals where the checkpoint's condition held.
    let counted = |watch: &SymbolWatch, (pc, _, cp): (usize, u64, usize)| {
        watch
            .conditions
            .get(cp)
            .and_then(Option::as_ref)
            .map_or(watch.counts[pc], |(_, _, held)| *held)
    };
    if stop.is_some_and(|s| counted(watch, s) >= s.1) {
        return Ok(false); // that arrival is behind us
    }
    let pcs = watch.pcs.clone();
    let mut drain_err = None;
    let reached = em
        .run_script_watching(
            script,
            luna_api::ScriptBound::Frame(to_frame),
            &pcs,
            |em, ev| match ev {
                luna_api::WatchEvent::Pc(i) => {
                    watch.counts[i] += 1;
                    let arrival = watch.counts[i];
                    let addr = pcs[i];
                    // The checkpoint conditions on this routine, counted on
                    // every arrival.
                    let held_now = if let Some((_, _, cp)) = stop
                        && let Some(Some((pc, cond, held))) = watch.conditions.get_mut(cp)
                        && *pc == i
                        && crate::state::arrival_holds(em, cond, addr)
                    {
                        *held += 1;
                        true
                    } else {
                        false
                    };
                    // Writes land before a checkpoint on the same arrival
                    // reads the machine.
                    for p in &mut watch.pokes {
                        if p.pc != i || p.done {
                            continue;
                        }
                        let due = match &p.condition {
                            None => p.hit == arrival,
                            Some(cond) => {
                                let holds = crate::state::arrival_holds(em, cond, addr);
                                p.matches += u64::from(holds);
                                holds && p.matches == p.hit
                            }
                        };
                        if !due {
                            continue;
                        }
                        if let Some(kind) = p.inject {
                            match em.inject_interrupt(kind) {
                                Ok(o) if o.delivered => {}
                                Ok(o) => {
                                    watch.poke_error.get_or_insert_with(|| {
                                        format!(
                                            "{}: {} not injected: {}",
                                            p.label,
                                            kind.name(),
                                            o.reason.unwrap_or_default()
                                        )
                                    });
                                }
                                Err(e) => {
                                    watch
                                        .poke_error
                                        .get_or_insert_with(|| format!("{}: {e}", p.label));
                                }
                            }
                        }
                        for (at, bytes) in &p.writes {
                            if let Err(e) = em.poke_memory((at >> 16) as u8, *at as u16, bytes) {
                                watch
                                    .poke_error
                                    .get_or_insert_with(|| format!("{}: ${at:06X}: {e}", p.label));
                            }
                        }
                        p.done = true;
                    }
                    match stop {
                        Some((pc, hit, cp)) if pc == i => match &watch.conditions.get(cp) {
                            Some(Some((_, _, held))) => held_now && *held == hit,
                            _ => arrival == hit,
                        },
                        _ => false,
                    }
                }
                luna_api::WatchEvent::Frame => {
                    for h in &mut watch.hashes {
                        h.measure(em);
                    }
                    // A frame boundary: the next frame's picture is composed
                    // only if it is read. Not on arrival at `to_frame`: the
                    // caller reads that picture first and then syncs.
                    if em.frame_count().is_ok_and(|c| c < to_frame) {
                        plan.sync(em);
                    }
                    if pooled.per_frame()
                        && let Err(e) = pooled.drain(em)
                    {
                        drain_err = Some(e);
                        return true;
                    }
                    false
                }
            },
        )
        .map_err(|e| e.to_string())?;
    match drain_err {
        Some(e) => Err(e),
        None => Ok(reached),
    }
}

/// Record the current values of every delta key of checkpoint `idx`
/// onward (a key's baseline is wherever it was last snapshotted).
fn snapshot_deltas(
    em: &mut luna_api::Emulator,
    checkpoints: &[Checkpoint],
    idx: usize,
    out: &mut BTreeMap<String, i64>,
) {
    for cp in checkpoints.iter().skip(idx) {
        for (key, d) in &cp.delta {
            if let Ok(v) = read_value(em, key, d.width()) {
                out.insert(key.clone(), v);
            }
        }
    }
}

/// Resolve `key` (loaded symbol or `BANK:OFFSET` hex) to a CPU address.
/// The two port devices a manifest runs with.
///
/// An explicit `port1` / `port2` key wins. A port left unset keeps the
/// behaviour manifests always had: a `mouse` script plugs a mouse into port
/// 1, a `superscope` script a scope into port 2, anything else a pad.
///
/// A script whose device no port carries is an error, not a quiet no-op:
/// `port1 = "none"` beside a mouse script would otherwise run the mouse
/// input into nothing and pass, which is the one outcome a test must not
/// have. The scripts follow the device wherever it is plugged, as on the
/// CLI, so `port2 = "mouse"` with a mouse script is fine.
fn resolve_ports(
    port1: Option<&str>,
    port2: Option<&str>,
    mouse_used: bool,
    scope_used: bool,
) -> Result<[luna_api::PortDevice; 2], String> {
    use luna_api::PortDevice;
    let parse = |key: &str, v: Option<&str>| {
        v.map(|d| luna_api::parse_port_device(d).map_err(|e| format!("{key}: {e}")))
            .transpose()
    };
    let (mut p1, mut p2) = (parse("port1", port1)?, parse("port2", port2)?);
    let carries =
        |d: PortDevice, a: Option<PortDevice>, b: Option<PortDevice>| a == Some(d) || b == Some(d);
    if mouse_used && !carries(PortDevice::Mouse, p1, p2) {
        if p1.is_none() {
            p1 = Some(PortDevice::Mouse);
        } else {
            return Err("a `mouse` script needs a port set to `mouse` (port1 is taken)".into());
        }
    }
    if scope_used && !carries(PortDevice::SuperScope, p1, p2) {
        if p2.is_none() {
            p2 = Some(PortDevice::SuperScope);
        } else {
            return Err(
                "a `superscope` script needs a port set to `superscope` (port2 is taken)".into(),
            );
        }
    }
    Ok([p1.unwrap_or(PortDevice::Pad), p2.unwrap_or(PortDevice::Pad)])
}

/// Resolve a manifest key — a loaded symbol, `BANK:OFFSET` in hex, or
/// either followed by `+N` / `-N` — to a 24-bit address
/// ([`luna_api::Emulator::resolve_address`]).
pub(crate) fn resolve_key(em: &luna_api::Emulator, key: &str) -> Result<u32, String> {
    em.resolve_address(key)
}

/// Read a 1- or 2-byte little-endian value at `key`: a CPU-bus location
/// (see [`resolve_key`]), or `vram:WORD`, a VRAM word address.
fn read_value(em: &mut luna_api::Emulator, key: &str, width: u8) -> Result<i64, String> {
    let bytes = if let Some(word) = crate::parsers::parse_vram_word(key) {
        em.peek_vram(word? * 2, u32::from(width.max(1)))
            .map_err(|e| e.to_string())?
    } else {
        let addr = resolve_key(em, key)?;
        em.peek_memory((addr >> 16) as u8, addr as u16, u16::from(width.max(1)))
            .map_err(|e| e.to_string())?
    };
    Ok(match width {
        1 => i64::from(bytes[0]),
        _ => i64::from(u16::from_le_bytes([bytes[0], bytes[1]])),
    })
}

/// Check one value assert. `Ok(Some(msg))` = failed assert.
fn check_value(
    em: &mut luna_api::Emulator,
    key: &str,
    assert: &ValueAssert,
) -> Result<Option<String>, String> {
    let (cmp, fit) = normalize_assert(assert)?;
    // What the `.sym` says the variable is (issue #271). An expected value
    // that fits in a byte used to compare one byte of a 16-bit variable:
    // `cam_x = 21` passed while the variable held 277.
    // A `vram:WORD` key names a word: it is compared whole.
    let size = if crate::parsers::parse_vram_word(key).is_some() {
        Some(2)
    } else {
        em.symbol_size(key)
    };
    let width = value_width(cmp.width, fit, size);
    // No `width` given, and the symbol is bigger than the bytes compared:
    // the assert looks at the start of an array or a struct, which a test
    // of a 16-bit field inside it would not mean (it passed while the field
    // held 277 and the expected value fitted in a byte). Say so, once per
    // key: `width = 1` (or 2), or a `key+N` for an element, says what is
    // meant and silences it.
    if cmp.width.is_none()
        && let Some(size) = size.filter(|&s| s > u32::from(width) && s > 2)
        && warned_wide_symbol(key)
    {
        eprintln!(
            "warning: values.{key}: compares the first {} of a {size}-byte symbol \
             (no `width` given): write `width = {}` to say that is meant, or `{key}+N` \
             for another element",
            if width == 1 { "byte" } else { "2 bytes" },
            width,
        );
    }
    let got = read_value(em, key, width)?;
    let label = match size {
        Some(size) if u32::from(width) < size => format!(
            "values.{key} ({} of a {size}-byte symbol)",
            if width == 1 {
                "first byte"
            } else {
                "first 2 bytes"
            }
        ),
        _ => format!("values.{key}"),
    };
    Ok(eval_cmp(&label, got, &cmp))
}

/// Whether `key` has not been warned about yet in this process: a manifest
/// checks the same key at every hit of a checkpoint.
fn warned_wide_symbol(key: &str) -> bool {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SEEN.get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        .is_ok_and(|mut seen| seen.insert(key.to_string()))
}

/// How many bytes a value assert compares: the `width` the manifest
/// gives, else the variable's own size when the `.sym` records it as 1 or
/// 2 bytes (never narrower than the bounds need), else what the bounds
/// fit in. An array, an address or a `symbol+N` key has no such size and
/// keeps the last rule.
const fn value_width(explicit: Option<u8>, fit: u8, size: Option<u32>) -> u8 {
    // `fit` already is the manifest's width when it gave one.
    if explicit.is_none() && matches!(size, Some(2)) {
        2
    } else {
        fit
    }
}

/// Run one comparator table against an already-read value. `Some(msg)`
/// = the first violated bound (shared by `[asserts.values]`,
/// checkpoint values and `[asserts.dsp]` — issue #212).
fn eval_cmp(label: &str, got: i64, cmp: &CmpSpec) -> Option<String> {
    let check = |ok: bool, op: &str, bound: i64| {
        if ok {
            None
        } else {
            Some(format!("{label}: {got:#X} violates `{op} {bound:#X}`"))
        }
    };
    cmp.eq
        .and_then(|b| check(got == b, "eq", b))
        .or_else(|| cmp.ne.and_then(|b| check(got != b, "ne", b)))
        .or_else(|| cmp.ge.and_then(|b| check(got >= b, "ge", b)))
        .or_else(|| cmp.gt.and_then(|b| check(got > b, "gt", b)))
        .or_else(|| cmp.le.and_then(|b| check(got <= b, "le", b)))
        .or_else(|| cmp.lt.and_then(|b| check(got < b, "lt", b)))
}

/// Evaluate an `[asserts.<block>]` / `[checkpoint.<block>]` table against
/// one block of `luna state --out -`, addressed by the very names that
/// command prints. `prefix` labels the failures (`""` at the end of the
/// run, `"checkpoint@N "` on a leg).
///
/// Generic over the block so a new one costs a call, not a copy: `ppu`
/// and `gsu` share every line of this.
fn check_state_block(
    block: Option<serde_json::Value>,
    label: &str,
    asserts: &BTreeMap<String, ValueAssert>,
    prefix: &str,
    failures: &mut Vec<String>,
) {
    if asserts.is_empty() {
        return;
    }
    let Some(block) = block else {
        failures.push(format!(
            "{prefix}{label}: the cartridge has no {label} to assert on"
        ));
        return;
    };
    for (key, assert) in asserts {
        let checked = ppu_cmp(assert).and_then(|cmp| Ok((cmp, ppu_field(&block, key)?)));
        match checked {
            Ok((cmp, got)) => {
                if let Some(msg) = eval_cmp(&format!("{prefix}{label}.{key}"), got, &cmp) {
                    failures.push(msg);
                }
            }
            Err(e) => failures.push(format!("{prefix}{label}.{key}: {e}")),
        }
    }
}

/// Evaluate a `[asserts.dsp]` / `[checkpoint.dsp]` table against the S-DSP
/// register file as of now. `prefix` labels the failures (`""` at the end
/// of the run, `"checkpoint@N "` on a leg). An unknown register name is an
/// `Err`: the manifest is wrong, not the machine.
fn check_dsp(
    em: &luna_api::Emulator,
    asserts: &BTreeMap<String, ValueAssert>,
    prefix: &str,
    failures: &mut Vec<String>,
) -> Result<(), String> {
    if asserts.is_empty() {
        return Ok(());
    }
    let regs = em.dsp_registers().map_err(|e| e.to_string())?;
    for (key, assert) in asserts {
        let Some(idx) = luna_api::dsp_register_index(key) else {
            return Err(format!(
                "asserts.dsp.{key}: unknown S-DSP register (name like FLG/EDL/V0_GAIN/V0_ENVX, or a hex index < 80)"
            ));
        };
        let (cmp, _) = normalize_assert(assert).map_err(|e| format!("asserts.dsp.{key}: {e}"))?;
        // Registers are bytes; any explicit width is moot.
        if let Some(msg) = eval_cmp(
            &format!("{prefix}dsp.{key}"),
            i64::from(regs[usize::from(idx)]),
            &cmp,
        ) {
            failures.push(msg);
        }
    }
    Ok(())
}

/// The `ppu` and `gsu` blocks of one state snapshot, as JSON. Taken
/// together so a leg asserting on both costs one snapshot, not two.
fn state_blocks(
    em: &mut luna_api::Emulator,
) -> (Option<serde_json::Value>, Option<serde_json::Value>) {
    let st = em.state();
    let ppu = serde_json::to_value(st.ppu).ok();
    let gsu = st.gsu.and_then(|g| serde_json::to_value(g).ok());
    (ppu, gsu)
}

/// A value assert as its comparator table: the bare-integer form is
/// `{eq = N}`.
fn cmp_spec(assert: &ValueAssert) -> CmpSpec {
    match assert {
        ValueAssert::Exact(v) => CmpSpec {
            eq: Some(*v),
            ..CmpSpec::default()
        },
        ValueAssert::Cmp(c) => CmpSpec {
            eq: c.eq,
            ne: c.ne,
            ge: c.ge,
            gt: c.gt,
            le: c.le,
            lt: c.lt,
            width: c.width,
        },
    }
}

/// The comparator table of an `[asserts.ppu]` entry. Unlike
/// [`normalize_assert`] there is no 16-bit bound check and no `width`:
/// the value comes from the state JSON, not from memory, and the fields
/// there are signed (`m7a` is an `i16`), 24-bit (`mpy`) or counts up to
/// 65 536 (`vram_non_zero`).
fn ppu_cmp(assert: &ValueAssert) -> Result<CmpSpec, String> {
    let cmp = cmp_spec(assert);
    if cmp.width.is_some() {
        return Err(
            "`width` is meaningless here — a PPU field has the width the state JSON gives it"
                .into(),
        );
    }
    if [cmp.eq, cmp.ne, cmp.ge, cmp.gt, cmp.le, cmp.lt]
        .iter()
        .all(Option::is_none)
    {
        return Err("comparator table needs at least one of eq/ne/ge/gt/le/lt".into());
    }
    Ok(cmp)
}

/// Resolve an `[asserts.ppu]` key against the `ppu` object of the state
/// JSON — the same text `luna state --out -` prints, so the vocabulary
/// can never drift from what the runner observes.
///
/// A key is a field name (`bgmode`, `setini`, `m7a`), with `.` stepping
/// into arrays and nested tables: `windows.0` (WH0), `bgs.1.h_scroll`,
/// `cgram.16`. Booleans read as 0 / 1.
fn ppu_field(ppu: &serde_json::Value, key: &str) -> Result<i64, String> {
    let mut cur = ppu;
    // The path walked so far, for error messages ("`ppu.bgs.1` …").
    let mut at = String::from("ppu");
    for seg in key.split('.') {
        let next = match cur {
            serde_json::Value::Object(map) => map.get(seg).ok_or_else(|| {
                // Name the authority rather than inlining 45 field names,
                // as the `[asserts.dsp]` error does — plus the near-miss,
                // which catches the usual `BGMODE` for `bgmode`.
                let hint = map
                    .keys()
                    .find(|n| n.eq_ignore_ascii_case(seg))
                    .map_or_else(String::new, |n| format!(" (did you mean `{n}`?)"));
                format!(
                    "`{at}` has no field `{seg}`{hint} — name a field of the `ppu` \
                     object that `luna state --out -` prints (bgmode, inidisp, \
                     setini, windows.0, bgs.0.h_scroll, …)"
                )
            })?,
            serde_json::Value::Array(items) => {
                let i: usize = seg.parse().map_err(|_| {
                    format!(
                        "`{at}` is a {}-element array — index it with a number, not `{seg}`",
                        items.len()
                    )
                })?;
                items.get(i).ok_or_else(|| {
                    format!(
                        "`{at}` has {} element(s); index {i} is past the end",
                        items.len()
                    )
                })?
            }
            _ => {
                return Err(format!(
                    "`{at}` is a single value — `{seg}` cannot be read from it"
                ));
            }
        };
        at.push('.');
        at.push_str(seg);
        cur = next;
    }
    match cur {
        serde_json::Value::Bool(b) => Ok(i64::from(*b)),
        serde_json::Value::Number(n) => n
            .as_i64()
            .ok_or_else(|| format!("`{at}` is not an integer")),
        serde_json::Value::Array(items) => Err(format!(
            "`{at}` is a {}-element array — index it, e.g. `{key}.0`",
            items.len()
        )),
        serde_json::Value::Object(map) => Err(format!(
            "`{at}` is a table — name a field, e.g. `{key}.{}`",
            map.keys().next().map_or("field", String::as_str)
        )),
        _ => Err(format!("`{at}` is not a number")),
    }
}

/// Normalise a [`ValueAssert`] to its comparator table and validate the
/// bounds; returns the effective read width too.
fn normalize_assert(assert: &ValueAssert) -> Result<(CmpSpec, u8), String> {
    let cmp = cmp_spec(assert);
    let bounds: Vec<i64> = [cmp.eq, cmp.ne, cmp.ge, cmp.gt, cmp.le, cmp.lt]
        .into_iter()
        .flatten()
        .collect();
    if bounds.is_empty() {
        return Err("comparator table needs at least one of eq/ne/ge/gt/le/lt".into());
    }
    if bounds.iter().any(|&b| !(0..=0xFFFF).contains(&b)) {
        return Err("bounds must fit in 16 bits".into());
    }
    let width = match cmp.width {
        Some(w @ (1 | 2)) => w,
        Some(w) => return Err(format!("width must be 1 or 2, got {w}")),
        None => {
            if bounds.iter().all(|&b| b <= 0xFF) {
                1
            } else {
                2
            }
        }
    };
    Ok((cmp, width))
}

/// An `[asserts.blocks]` entry whose bytes differ from the machine's.
#[derive(Debug, PartialEq, Eq)]
struct BlockMismatch {
    /// The TOML key of the entry.
    key: String,
    /// The memory space compared (`cpu` for a bare hex string).
    space: String,
    /// Where the block starts, as the manifest wrote it.
    offset: String,
    expected: Vec<u8>,
    actual: Vec<u8>,
}

impl BlockMismatch {
    /// The JSON report's entry: the whole block on both sides, so one run
    /// is enough to recapture it.
    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "assert": format!("blocks.{}", self.key),
            "space": self.space,
            "offset": self.offset,
            "expected_hex": hex_string(&self.expected, false),
            "actual_hex": hex_string(&self.actual, false),
        })
    }
}

impl std::fmt::Display for BlockMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let first = self
            .actual
            .iter()
            .zip(&self.expected)
            .position(|(g, w)| g != w)
            .unwrap_or_else(|| self.actual.len().min(self.expected.len()));
        write!(
            f,
            "blocks.{} ({}): first mismatch at +{first:#X} (expected {:02x}, got {:02x})",
            self.key,
            self.space,
            self.expected.get(first).copied().unwrap_or_default(),
            self.actual.get(first).copied().unwrap_or_default(),
        )
    }
}

/// `bytes` as contiguous hex digits.
fn hex_string(bytes: &[u8], upper: bool) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = if upper {
            write!(out, "{b:02X}")
        } else {
            write!(out, "{b:02x}")
        };
    }
    out
}

/// Check one `[asserts.blocks]` entry. `Ok(Some(_))` = mismatch.
fn check_block(
    em: &mut luna_api::Emulator,
    key: &str,
    block: &BlockAssert,
) -> Result<Option<BlockMismatch>, String> {
    // With an explicit `offset` the TOML key is a free label (issue
    // #210); otherwise the key itself is the location (v1.15.0 form).
    let (space, hex, at) = match block {
        BlockAssert::Hex(hex) => ("cpu", hex.as_str(), key),
        BlockAssert::Spec { space, offset, hex } => (
            space.as_str(),
            hex.as_str(),
            offset.as_deref().unwrap_or(key),
        ),
    };
    let want = parse_hex_block(hex)?;
    if want.is_empty() {
        return Err("empty hex block".into());
    }
    let got: Vec<u8> = match space {
        "cpu" | "wram" => {
            let addr = resolve_key(em, at)?;
            let len = u16::try_from(want.len()).map_err(|_| "block longer than 64 KB")?;
            em.peek_memory((addr >> 16) as u8, addr as u16, len)
                .map_err(|e| e.to_string())?
        }
        "vram" | "aram" => {
            let off =
                u16::from_str_radix(at, 16).map_err(|e| format!("bad {space} offset: {e}"))?;
            let len = u32::try_from(want.len()).unwrap_or(u32::MAX);
            if space == "vram" {
                em.peek_vram(off, len).map_err(|e| e.to_string())?
            } else {
                em.peek_aram(off, len).map_err(|e| e.to_string())?
            }
        }
        "cgram" => {
            let off = usize::from_str_radix(at, 16).map_err(|e| format!("bad offset: {e}"))?;
            let all: Vec<u8> = em
                .peek_cgram()
                .map_err(|e| e.to_string())?
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect();
            slice_at(&all, off, want.len(), "cgram")?
        }
        "oam" => {
            let off = usize::from_str_radix(at, 16).map_err(|e| format!("bad offset: {e}"))?;
            let all = em.peek_oam().map_err(|e| e.to_string())?;
            slice_at(&all, off, want.len(), "oam")?
        }
        other => {
            return Err(format!(
                "unknown space `{other}` (wram, vram, cgram, oam, aram)"
            ));
        }
    };
    if got == want {
        return Ok(None);
    }
    Ok(Some(BlockMismatch {
        key: key.to_string(),
        space: space.to_string(),
        offset: at.to_string(),
        expected: want,
        actual: got,
    }))
}

fn slice_at(all: &[u8], off: usize, len: usize, space: &str) -> Result<Vec<u8>, String> {
    all.get(off..off.saturating_add(len))
        .map(<[u8]>::to_vec)
        .ok_or_else(|| {
            format!(
                "range {off:#X}+{len:#X} exceeds {space} ({:#X} bytes)",
                all.len()
            )
        })
}

/// The bytes of an `[asserts.blocks]` hex string. Whitespace may sit
/// anywhere between the digits; what is left goes to the parser `--assert`
/// uses, which refuses a non-ASCII character instead of slicing through it.
/// An empty block comes back empty, for the caller to report.
fn parse_hex_block(hex: &str) -> Result<Vec<u8>, String> {
    let hex: String = hex.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if hex.is_empty() {
        return Ok(Vec::new());
    }
    if !hex.len().is_multiple_of(2) {
        return Err("hex block must have an even number of digits".into());
    }
    crate::parsers::parse_hex_bytes(&hex)
}

/// Enable the named trace with `cap` events (issue #205).
fn enable_trace(em: &mut luna_api::Emulator, name: &str, cap: usize) -> Result<(), String> {
    match name {
        "dma" => em.enable_dma_trace(cap),
        "dsp" => em.enable_dsp_trace(cap),
        "mailbox" => em.enable_mailbox_log(),
        "sa1" => em.enable_sa1_trace(cap),
        "superfx" => em.enable_superfx_trace(cap),
        "dsp1" => em.enable_dsp1_trace(cap, false),
        "spc" => em.enable_spc_trace(cap),
        other => {
            return Err(format!(
                "unknown trace `{other}` (dma, dsp, mailbox, sa1, superfx, dsp1, spc)"
            ));
        }
    }
    .map_err(|e| e.to_string())
}

/// Drain the named trace and return its event count.
fn take_trace_count(em: &mut luna_api::Emulator, name: &str) -> Result<u64, String> {
    let n = match name {
        "dma" => em.take_dma_trace().map_err(|e| e.to_string())?.len(),
        "dsp" => em.take_dsp_trace().map_err(|e| e.to_string())?.len(),
        "mailbox" => em.take_mailbox_log().map_err(|e| e.to_string())?.len(),
        "sa1" => em.take_sa1_trace().map_err(|e| e.to_string())?.len(),
        "superfx" => em.take_superfx_trace().map_err(|e| e.to_string())?.len(),
        "dsp1" => em.take_dsp1_trace().map_err(|e| e.to_string())?.len(),
        "spc" => em.take_spc_trace().map_err(|e| e.to_string())?.len(),
        other => return Err(format!("unknown trace `{other}`")),
    };
    Ok(n as u64)
}

/// `luna test --update` on one manifest file: see [`updated_manifest`].
/// The file is left alone when nothing in it changes; `Ok(true)` when it
/// was rewritten.
fn update_manifest(
    path: &Path,
    fbhash: Option<&str>,
    checkpoints: &[CheckpointHash],
    blocks: &[BlockMismatch],
) -> Result<bool, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let updated = updated_manifest(&text, fbhash, checkpoints, blocks)?;
    if updated == text {
        return Ok(false);
    }
    std::fs::write(path, updated)
        .map(|()| true)
        .map_err(|e| e.to_string())
}

/// The manifest `text` with `asserts.fbhash` set to the measured hash
/// (when the manifest asserts one) and the hex of every mismatched block
/// replaced by the bytes the machine held. Formatting and comments are
/// preserved; a block's hex keeps its own layout (see [`relaid_hex`]).
fn updated_manifest(
    text: &str,
    fbhash: Option<&str>,
    checkpoints: &[CheckpointHash],
    blocks: &[BlockMismatch],
) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    for h in checkpoints {
        let Some(got) = &h.got else { continue };
        // `[[checkpoint]]` blocks or an inline `checkpoint = [{ … }]` list.
        match doc
            .get_mut("checkpoint")
            .and_then(|list| list.get_mut(h.cp))
            .and_then(|t| t.get_mut("fbhash"))
        {
            Some(item) => set_string(item, got),
            // Never report a hash as updated that the file does not receive.
            None if h.failure.is_some() => {
                return Err(format!("{}: `fbhash` is not in the file", h.label));
            }
            None => {}
        }
    }
    let Some(asserts) = doc.get_mut("asserts") else {
        return Ok(doc.to_string());
    };
    if let Some(hash) = fbhash
        && let Some(item) = asserts.get_mut("fbhash")
    {
        set_string(item, hash);
    }
    for b in blocks {
        let item = asserts
            .get_mut("blocks")
            .and_then(|t| t.get_mut(&b.key))
            .ok_or_else(|| format!("asserts.blocks.{} is not in the file", b.key))?;
        // A bare string, or the `hex` of a `{ space, offset, hex }` table.
        let item = if item.is_str() {
            item
        } else {
            item.get_mut("hex")
                .ok_or_else(|| format!("asserts.blocks.{} has no `hex`", b.key))?
        };
        let old = item
            .as_str()
            .ok_or_else(|| format!("asserts.blocks.{}: `hex` is not a string", b.key))?
            .to_string();
        set_string(item, &relaid_hex(&old, &b.actual));
    }
    Ok(doc.to_string())
}

/// Replace a TOML string's content, keeping the comment and spacing
/// around it.
fn set_string(item: &mut toml_edit::Item, content: &str) {
    let Some(value) = item.as_value_mut() else {
        return;
    };
    let decor = value.decor().clone();
    *value = toml_edit::Value::from(content);
    *value.decor_mut() = decor;
}

/// `bytes` written in the layout of `old`: each hex digit of `old` is
/// replaced in turn, so spaces and line breaks stay where the author put
/// them, and the letters keep `old`'s case. `bytes` is as long as the
/// block `old` describes (the comparison read exactly that many).
fn relaid_hex(old: &str, bytes: &[u8]) -> String {
    let upper =
        old.chars().any(|c| c.is_ascii_uppercase()) && !old.chars().any(|c| c.is_ascii_lowercase());
    let fresh = hex_string(bytes, upper);
    let mut digits = fresh.chars();
    let mut out: String = old
        .chars()
        .map(|c| {
            if c.is_ascii_hexdigit() {
                digits.next().unwrap_or(c)
            } else {
                c
            }
        })
        .collect();
    out.extend(digits);
    out
}

#[cfg(test)]
mod tests {
    use super::{Manifest, RenderPlan, TestOutcome, picture_plan, resolve_ports, run_one};
    use luna_api::PortDevice::{Mouse, None as Unplugged, Pad, SuperScope};

    fn mismatch(key: &str, actual: &[u8]) -> super::BlockMismatch {
        super::BlockMismatch {
            key: key.into(),
            space: "vram".into(),
            offset: "6040".into(),
            expected: vec![0; actual.len()],
            actual: actual.to_vec(),
        }
    }

    #[test]
    fn a_recaptured_block_keeps_the_layout_and_case_of_its_hex() {
        use super::relaid_hex;
        assert_eq!(relaid_hex("00000000", &[0x44, 0xab, 0, 1]), "44ab0001");
        assert_eq!(
            relaid_hex("00 00\n00 00", &[0x44, 0xab, 0, 1]),
            "44 ab\n00 01"
        );
        assert_eq!(relaid_hex("FF00", &[0xab, 0xcd]), "ABCD");
        assert_eq!(relaid_hex("Ff00", &[0xab, 0xcd]), "abcd");
    }

    #[test]
    fn update_rewrites_the_mismatched_blocks_and_nothing_else() {
        let text = concat!(
            "rom = \"a.sfc\"  # the ROM\n",
            "frames = 200\n",
            "\n",
            "[asserts]\n",
            "fbhash = \"0000000000000000\"   # refreshed by --update\n",
            "\n",
            "[asserts.blocks]\n",
            "# the offset-per-tile table\n",
            "row1 = { space = \"vram\", offset = \"6040\", hex = \"00 00 00\" }  # row 1\n",
            "\"7E:0010\" = \"0000\"\n",
            "kept = \"1234\"\n",
        );
        let out = super::updated_manifest(
            text,
            Some("7429bf441a1c7d6c"),
            &[],
            &[
                mismatch("row1", &[0x44, 0x01, 0xfe]),
                mismatch("7E:0010", &[0xbe, 0xef]),
            ],
        )
        .unwrap();
        let want = text
            .replace("0000000000000000", "7429bf441a1c7d6c")
            .replace("00 00 00", "44 01 fe")
            .replace("\"7E:0010\" = \"0000\"", "\"7E:0010\" = \"beef\"");
        assert_eq!(out, want);
    }

    #[test]
    fn update_rewrites_the_hash_of_the_checkpoint_that_measured_it() {
        let text = concat!(
            "rom = \"a.sfc\"\nframes = 9\n\n",
            "[[checkpoint]]\nat_symbol = \"tick\"\nfbhash = \"0\"  # first\n\n",
            "[[checkpoint]]\nat_symbol = \"tick\"\nhit = 2\n\n",
            "[[checkpoint]]\nat_frame = 8\nfbhash = \"0\"\n",
        );
        let hash = |cp, got: Option<&str>| super::CheckpointHash {
            cp,
            label: String::new(),
            want: "0".into(),
            due: 0,
            got: got.map(str::to_string),
            failure: None,
        };
        // The second checkpoint asserts no hash and the third measured
        // none: only the first changes, and no `[asserts]` is needed.
        let out = super::updated_manifest(
            text,
            None,
            &[hash(0, Some("7429bf441a1c7d6c")), hash(2, None)],
            &[],
        )
        .unwrap();
        assert_eq!(
            out,
            text.replacen("\"0\"  # first", "\"7429bf441a1c7d6c\"  # first", 1)
        );
    }

    #[test]
    fn update_rewrites_the_hashes_of_an_inline_checkpoint_list() {
        let text = concat!(
            "rom = \"a.sfc\"\nframes = 20\n",
            "checkpoint = [\n",
            "  { at_frame = 10, fbhash = \"0\" },  # first\n",
            "  { at_frame = 20, fbhash = \"1\" },\n",
            "]\n",
        );
        let hash = |cp, got: &str| super::CheckpointHash {
            cp,
            label: format!("checkpoint {cp}"),
            want: "0".into(),
            due: 0,
            got: Some(got.to_string()),
            failure: Some("mismatch".into()),
        };
        let out = super::updated_manifest(text, None, &[hash(1, "beef")], &[]).unwrap();
        assert_eq!(out, text.replace("\"1\"", "\"beef\""));
        // A mismatch with no place to write it is an error, not an "UPDATED".
        assert!(super::updated_manifest(text, None, &[hash(2, "beef")], &[]).is_err());
    }

    #[test]
    fn update_leaves_a_manifest_with_nothing_to_refresh_byte_identical() {
        let text = "rom = \"a.sfc\"\n[asserts.blocks]\nk = \"12 34\"  # two bytes\n";
        assert_eq!(
            super::updated_manifest(text, Some("7429bf441a1c7d6c"), &[], &[]).unwrap(),
            text
        );
        assert!(super::updated_manifest(text, None, &[], &[mismatch("gone", &[1])]).is_err());
    }

    #[test]
    fn a_block_mismatch_reports_the_whole_block_in_json() {
        let m = mismatch("row1", &[0x44, 0x00]);
        assert_eq!(
            m.to_string(),
            "blocks.row1 (vram): first mismatch at +0x0 (expected 00, got 44)"
        );
        assert_eq!(
            m.to_json(),
            serde_json::json!({
                "assert": "blocks.row1", "space": "vram", "offset": "6040",
                "expected_hex": "0000", "actual_hex": "4400",
            })
        );
    }

    #[test]
    fn unset_ports_keep_the_old_inference() {
        assert_eq!(resolve_ports(None, None, false, false), Ok([Pad, Pad]));
        assert_eq!(resolve_ports(None, None, true, false), Ok([Mouse, Pad]));
        assert_eq!(
            resolve_ports(None, None, false, true),
            Ok([Pad, SuperScope])
        );
    }

    #[test]
    fn an_explicit_port_wins_and_can_unplug() {
        // The ask: a manifest that tests `padIsConnected()` with nothing
        // plugged, which inference alone could never express.
        assert_eq!(
            resolve_ports(Some("none"), Some("none"), false, false),
            Ok([Unplugged, Unplugged])
        );
        // The mouse follows its port, as on the CLI.
        assert_eq!(
            resolve_ports(Some("pad"), Some("mouse"), true, false),
            Ok([Pad, Mouse])
        );
    }

    #[test]
    fn a_value_is_compared_over_the_size_its_symbol_has() {
        use super::value_width;
        // A 16-bit variable is compared whole, whatever the expected value.
        assert_eq!(value_width(None, 1, Some(2)), 2);
        // The manifest's `width` wins; a byte stays a byte; bounds above
        // 0xFF still need two.
        assert_eq!(value_width(Some(1), 1, Some(2)), 1);
        assert_eq!(value_width(None, 1, Some(1)), 1);
        assert_eq!(value_width(None, 2, Some(1)), 2);
        // No size, or an array's: the "fits in a byte" rule, as before.
        assert_eq!(value_width(None, 1, None), 1);
        assert_eq!(value_width(None, 1, Some(36)), 1);
        assert_eq!(value_width(None, 2, None), 2);
    }

    fn plan_of(body: &str) -> RenderPlan {
        let m: Manifest = toml::from_str(&format!("rom = \"x.sfc\"\n{body}")).unwrap();
        let last = m
            .checkpoint
            .iter()
            .filter_map(|c| c.at_frame)
            .chain(m.frames)
            .max()
            .unwrap_or(0);
        picture_plan(&m, last)
    }

    fn frames(of: &[u64]) -> RenderPlan {
        RenderPlan::Frames(of.iter().copied().collect())
    }

    /// The decision, on its edges: which frames are composed.
    #[test]
    fn the_plan_names_the_frames_whose_picture_is_read() {
        // Only the final frame: the report carries its hash.
        assert_eq!(plan_of("frames = 100\n"), frames(&[100]));
        assert_eq!(
            plan_of("frames = 100\n[[checkpoint]]\nat_frame = 10\nfbhash = \"00\"\n"),
            frames(&[10, 100])
        );
        // A checkpoint without a picture adds nothing.
        assert_eq!(
            plan_of("frames = 100\n[[checkpoint]]\nat_frame = 10\n"),
            frames(&[100])
        );
        // Consecutive checkpoints, and one on the final frame.
        assert_eq!(
            plan_of(
                "frames = 31\n[[checkpoint]]\nat_frame = 30\nfbhash = \"00\"\n\
                 [[checkpoint]]\nat_frame = 31\nfbhash = \"00\"\n"
            ),
            frames(&[30, 31])
        );
        // F = 1: the first frame itself.
        assert_eq!(
            plan_of("frames = 5\n[[checkpoint]]\nat_frame = 1\nfbhash = \"00\"\n"),
            frames(&[1, 5])
        );
        // A screenshot reads the final frame, already in the set.
        assert_eq!(
            plan_of("frames = 9\nscreenshot = \"a.png\"\n"),
            frames(&[9])
        );
        // The last checkpoint may extend the run past `frames`.
        assert_eq!(
            plan_of("frames = 2\n[[checkpoint]]\nat_frame = 7\n"),
            frames(&[7])
        );
    }

    #[test]
    fn the_plan_composes_everywhere_when_the_frame_is_not_known_in_advance() {
        // F = 0: the picture is read before any frame has run.
        assert_eq!(
            plan_of("frames = 5\n[[checkpoint]]\nat_frame = 0\nfbhash = \"00\"\n"),
            RenderPlan::AsIs
        );
        // A picture at an arrival: the frame depends on the run.
        assert_eq!(
            plan_of("frames = 50\n[[checkpoint]]\nat_symbol = \"00:8000\"\nfbhash = \"00\"\n"),
            RenderPlan::AsIs
        );
        // An arrival without a picture is fine.
        assert_eq!(
            plan_of("frames = 50\n[[checkpoint]]\nat_symbol = \"00:8000\"\n"),
            frames(&[50])
        );
        // Bounded in instructions: no frame to name.
        assert_eq!(plan_of("steps = 1000\n"), RenderPlan::AsIs);
        // `render = false` keeps its meaning (the switch stays off).
        assert_eq!(plan_of("frames = 5\nrender = false\n"), RenderPlan::AsIs);
        // No frame at all.
        assert_eq!(plan_of("frames = 0\n"), RenderPlan::AsIs);
    }

    #[test]
    fn a_frame_is_composed_when_it_ends_on_a_read_picture() {
        let plan = frames(&[10, 30, 31, 60]);
        let on: Vec<u64> = (0..70).filter(|&c| plan.render_next(c)).collect();
        // The frames played from 9, 29, 30, 59 — and, once past the last
        // read, everything (nothing left to save, nothing to switch).
        let mut want = vec![9, 29, 30, 59];
        want.extend(60..70);
        assert_eq!(on, want);
        assert!(RenderPlan::AsIs.render_next(3));
    }

    #[test]
    fn legs_stop_on_the_boundaries_where_the_switch_changes() {
        let plan = frames(&[10, 30]);
        // Off up to frame 9, then on for the frame 9 -> 10 that is read.
        assert_eq!(plan.leg(0, 100), Some((9, false)));
        assert_eq!(plan.leg(5, 100), Some((9, false)));
        assert_eq!(plan.leg(9, 100), Some((10, true)));
        assert_eq!(plan.leg(10, 100), Some((29, false)));
        assert_eq!(plan.leg(29, 100), Some((30, true)));
        // A target short of the next change ends the leg there.
        assert_eq!(plan.leg(0, 4), Some((4, false)));
        assert_eq!(RenderPlan::AsIs.leg(0, 4), None);
    }

    /// A `LoROM` that repaints backdrop colour 0 differently on every pass of
    /// its loop, so each frame has its own picture.
    fn painter_rom() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        let code: [u8; 24] = [
            0x18, 0xFB, 0xA9, 0x0F, 0x8D, 0x00, 0x21, // clc xce; lda #$0F; sta $2100
            0xA9, 0x00, 0x8D, 0x21, 0x21, // lda #0; sta $2121
            0xA5, 0x10, 0x8D, 0x22, 0x21, 0x8D, 0x22, 0x21, // lda $10; sta $2122 x2
            0xE6, 0x10, 0x80, 0xEF, // inc $10; bra loop
        ];
        rom[..code.len()].copy_from_slice(&code);
        rom[0x7FFC..0x7FFE].copy_from_slice(&[0x00, 0x80]);
        rom[0x7FC0..0x7FC0 + 21].copy_from_slice(b"LUNA RENDER PLAN    X");
        rom[0x7FD5] = 0x20;
        rom[0x7FD7] = 0x05;
        let sum: u32 = rom
            .iter()
            .enumerate()
            .filter(|(i, _)| !(0x7FDC..=0x7FDF).contains(i))
            .map(|(_, b)| u32::from(*b))
            .sum();
        let checksum = (sum & 0xFFFF) as u16;
        rom[0x7FDC..0x7FDE].copy_from_slice(&(!checksum).to_le_bytes());
        rom[0x7FDE..0x7FE0].copy_from_slice(&checksum.to_le_bytes());
        rom
    }

    /// Composing only the frames that are read changes nothing the report
    /// shows: same failures (a wrong hash is wrong the same way), same
    /// measured hashes, whether the run is frame-driven or watching.
    #[test]
    fn composing_only_the_read_frames_leaves_the_report_unchanged() {
        let dir = std::env::temp_dir().join(format!("luna-render-plan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("p.sfc"), painter_rom()).unwrap();
        let cps = "[[checkpoint]]\nat_frame = 2\nfbhash = \"0000000000000000\"\n\
                   [[checkpoint]]\nat_frame = 3\nfbhash = \"0000000000000000\"\n\
                   [[checkpoint]]\nat_frame = 6\nfbhash = \"0000000000000000\"\n";
        let bodies = [
            format!("rom = \"p.sfc\"\nframes = 8\n{cps}"),
            format!("rom = \"p.sfc\"\nframes = 8\ninput = \"1:0x1000\"\n{cps}"),
            // Watching: a poke keys the run on a routine.
            format!(
                "rom = \"p.sfc\"\nframes = 8\n[[poke]]\nat_symbol = \"00:8007\"\nhit = 3\n\
                 [poke.values]\n\"00:0011\" = 5\n{cps}"
            ),
            // Watching, with an arrival checkpoint that carries no picture.
            format!(
                "rom = \"p.sfc\"\nframes = 8\n[[checkpoint]]\nat_symbol = \"00:8007\"\nhit = 3\n\
                 {cps}"
            ),
        ];
        for (i, body) in bodies.iter().enumerate() {
            let path = dir.join(format!("m{i}.toml"));
            std::fs::write(&path, body).unwrap();
            let all = run_one(&path, true).unwrap();
            let lean = run_one(&path, false).unwrap();
            assert_eq!(lean.failures, all.failures, "manifest {i}");
            assert_eq!(lean.fbhash, all.fbhash, "manifest {i}");
            let got = |o: &TestOutcome| {
                o.checkpoint_hashes
                    .iter()
                    .map(|h| h.got.clone())
                    .collect::<Vec<_>>()
            };
            assert_eq!(got(&lean), got(&all), "manifest {i}");
            assert!(all.fbhash.is_some(), "manifest {i}: a final picture");
            // The pictures differ from frame to frame: the comparison bites.
            assert_eq!(all.failures.len(), 3, "manifest {i}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `--jobs` must not change the report: results come back in manifest
    /// order however the workers finish. Serially, the first malformed
    /// manifest still stops the run (the rest come back `None`).
    #[test]
    fn parallel_results_keep_manifest_order() {
        let dir = std::env::temp_dir().join(format!("luna-jobs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let manifests: Vec<std::path::PathBuf> = (0..7)
            .map(|i| {
                let p = dir.join(format!("m{i}.toml"));
                // Even: a ROM that does not exist. Odd: TOML that does not parse.
                let body = if i % 2 == 0 {
                    "rom = \"missing.sfc\"\nframes = 1\n"
                } else {
                    "rom = \n"
                };
                std::fs::write(&p, body).unwrap();
                p
            })
            .collect();
        let parallel = super::run_all(&manifests, 3, false);
        assert_eq!(parallel.len(), 7);
        // The first error stops new groups, so how many ran depends on
        // timing; each one that did keeps its own slot, in manifest order.
        assert!(parallel[0].is_some(), "the first group always runs");
        for (i, r) in parallel.iter().enumerate() {
            let Some(r) = r else { continue };
            let e = r.as_ref().err().expect("every manifest fails");
            let expected = if i % 2 == 0 {
                "reading ROM"
            } else {
                "parsing manifest"
            };
            assert!(e.contains(expected), "manifest {i}: {e}");
        }
        let serial = super::run_all(&manifests, 1, false);
        assert_eq!(serial.len(), 7, "one slot per manifest");
        assert_eq!(
            serial.iter().filter(|r| r.is_some()).count(),
            1,
            "serial stops at the first; the others are not run"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn shape(index: usize, events: &[(u64, u16)], first_read: u64, last: u64) -> super::Shape {
        super::Shape {
            index,
            key: "k".into(),
            events: events.to_vec(),
            first_read,
            last,
            needs_dma: false,
            needs_audio: false,
        }
    }

    /// Where two input lists part, and the frame a state can be handed on.
    #[test]
    fn the_cut_is_where_the_inputs_part_or_the_reading_starts() {
        use super::{cut, divergence};
        let a = [(20, 0x1000), (26, 0), (90, 0x8000)];
        // The same list never parts.
        assert_eq!(divergence(&a, &a), None);
        // One is the beginning of the other: it parts at the extra event.
        assert_eq!(divergence(&a[..2], &a), Some(90));
        assert_eq!(divergence(&a, &a[..2]), Some(90));
        // A different mask, a different frame: the earlier of the two.
        assert_eq!(divergence(&a, &[(20, 0x1000), (26, 1)]), Some(26));
        assert_eq!(divergence(&a, &[(20, 0x1000), (30, 0)]), Some(26));
        // Parting at frame 0: nothing shared.
        assert_eq!(divergence(&a, &[(0, 1)]), Some(0));
        assert_eq!(
            cut(&shape(0, &a, 100, 100), &shape(1, &[(0, 1)], 100, 100), 0),
            None
        );
        // They part at 90, the reading starts at 100: the state is at 90.
        let b = [(20, 0x1000), (26, 0), (90, 0x4000)];
        assert_eq!(
            cut(&shape(0, &a, 120, 120), &shape(1, &b, 100, 120), 0),
            Some(90)
        );
        // Identical inputs: up to the frame before the first read.
        assert_eq!(
            cut(&shape(0, &a, 120, 120), &shape(1, &a, 100, 120), 0),
            Some(99)
        );
        // A checkpoint at frame 1 reads before any state is worth taking;
        // at frame 0 the picture is the machine at power-on.
        assert_eq!(cut(&shape(0, &a, 120, 120), &shape(1, &a, 1, 120), 0), None);
        assert_eq!(cut(&shape(0, &a, 120, 120), &shape(1, &a, 0, 120), 0), None);
        // The leader's run ends first: the state is taken where it ends.
        assert_eq!(
            cut(&shape(0, &a, 50, 50), &shape(1, &a, 100, 120), 0),
            Some(50)
        );
        // A leader that resumed at 60 cannot take a state at 40.
        assert_eq!(
            cut(&shape(0, &a, 120, 120), &shape(1, &b, 100, 120), 95),
            None
        );
        // Inputs after the first checkpoint do not matter to the cut.
        let c = [(20, 0x1000), (26, 0), (150, 0x4000)];
        assert_eq!(
            cut(&shape(0, &a, 120, 160), &shape(1, &c, 40, 160), 0),
            Some(39)
        );
    }

    /// The chain orders manifests by their inputs, cuts it where no state
    /// can be handed on, and keeps every manifest exactly once.
    #[test]
    fn manifests_are_chained_by_their_inputs() {
        use super::{Group, chains};
        let x = [(20, 0x1000), (26, 0)];
        let y = [(20, 0x1000), (26, 0), (70, 0x8000)];
        let z = [(20, 0x1000), (26, 0), (90, 0x4000)];
        let w = [(5, 0x0100)];
        let groups = chains(vec![
            shape(0, &z, 150, 150),
            shape(1, &w, 150, 150),
            shape(2, &x, 150, 150),
            shape(3, &y, 150, 150),
        ]);
        // w sorts first and parts from x at frame 5: a state at 5.
        // x -> y at 70, y -> z at 70 (they part at 70).
        assert_eq!(
            groups,
            vec![Group {
                members: vec![1, 2, 3, 0],
                cuts: vec![Some(5), Some(70), Some(70), None],
                pool_dma: false,
                pool_audio: false,
            }]
        );
        // The member that resumed at 70 cannot hand a state on at 5: the
        // chain is cut where it would have to.
        let early = [(2, 0x0100)];
        let groups = chains(vec![
            shape(0, &x, 150, 150),
            shape(1, &y, 150, 150),
            shape(2, &early, 150, 150),
        ]);
        assert_eq!(groups.iter().map(|g| g.members.len()).sum::<usize>(), 3);
        assert!(groups.iter().all(|g| g.cuts.len() == g.members.len()));
    }

    /// What may share, and what always runs alone.
    #[test]
    fn only_a_manifest_the_state_can_speak_for_shares() {
        let dir = std::env::temp_dir().join(format!("luna-share-shape-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("x.sfc"), b"rom").unwrap();
        let eligible = "rom = \"x.sfc\"\nframes = 100\ninput = \"20:0x1000\"\n";
        let alone = [
            "[[poke]]\nat_symbol = \"00:8000\"\n[poke.values]\n\"00:0010\" = 1\n",
            "inject_nmi_at = \"00:8000\"\n",
            "input_at = \"00:8000\"\n",
            "input2 = \"20:0x1000\"\n",
            "mouse = \"20:1,1,0\"\n",
            "srm_out = \"a.srm\"\n",
            "[asserts.trace.dma]\nmin = 1\n",
            "[[checkpoint]]\nat_symbol = \"00:8000\"\n",
        ];
        let mut hashes = std::collections::HashMap::new();
        let ok = dir.join("ok.toml");
        std::fs::write(&ok, eligible).unwrap();
        let shape = super::shape_of(0, &ok, &mut hashes).expect("eligible");
        assert_eq!((shape.first_read, shape.last), (100, 100));
        assert_eq!(shape.events, vec![(20, 0x1000)]);
        for (i, extra) in alone.iter().enumerate() {
            // Tables go last in a manifest, keys first.
            let body = if extra.starts_with('[') {
                format!("{eligible}{extra}")
            } else {
                format!("{extra}{eligible}")
            };
            let path = dir.join(format!("a{i}.toml"));
            std::fs::write(&path, body).unwrap();
            assert!(super::shape_of(i, &path, &mut hashes).is_none(), "{extra}");
        }
        // A checkpoint that only feeds inputs reads nothing: it does not bound
        // the shared beginning, unless a `delta` assert measures against it.
        let mut first = |body: &str| {
            let path = dir.join("cp.toml");
            std::fs::write(&path, body).unwrap();
            super::shape_of(0, &path, &mut hashes).unwrap().first_read
        };
        let head = "rom = \"x.sfc\"\nframes = 100\ninput = \"20:0x1000\"\n";
        let inputs_only = "[[checkpoint]]\nat_frame = 35\ninput = \"40:0x0100\"\n";
        assert_eq!(first(&format!("{head}{inputs_only}")), 100);
        let values = "[[checkpoint]]\nat_frame = 60\n[checkpoint.values]\n\"00:0010\" = 1\n";
        assert_eq!(first(&format!("{head}{inputs_only}{values}")), 60);
        let fbhash = "[[checkpoint]]\nat_frame = 50\nfbhash = \"0\"\n";
        assert_eq!(first(&format!("{head}{inputs_only}{fbhash}")), 50);
        let delta =
            "[[checkpoint]]\nat_frame = 70\n[checkpoint.delta]\n\"00:0010\" = \"changed\"\n";
        assert_eq!(first(&format!("{head}{inputs_only}{delta}")), 35);
        // `steps` bounds a run in instructions; a missing ROM is for `run_one`.
        let steps = dir.join("steps.toml");
        std::fs::write(&steps, "rom = \"x.sfc\"\nsteps = 10\n").unwrap();
        assert!(super::shape_of(0, &steps, &mut hashes).is_none());
        let missing = dir.join("missing.toml");
        std::fs::write(&missing, "rom = \"nope.sfc\"\nframes = 10\n").unwrap();
        assert!(super::shape_of(0, &missing, &mut hashes).is_none());
        // The ROM's bytes, not its name, make two manifests the same machine.
        std::fs::write(dir.join("y.sfc"), b"rom").unwrap();
        std::fs::write(dir.join("z.sfc"), b"other").unwrap();
        let mut key = |rom: &str| {
            let path = dir.join(format!("k-{rom}.toml"));
            std::fs::write(&path, format!("rom = \"{rom}\"\nframes = 10\n")).unwrap();
            super::shape_of(0, &path, &mut hashes).unwrap().key
        };
        assert_eq!(key("x.sfc"), key("y.sfc"));
        assert_ne!(key("x.sfc"), key("z.sfc"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `OpenSNES` 2026-09-27: `--jobs` ran a manifest reading a `.srm`
    /// before the one writing it. Manifests chained through a battery file
    /// share a group (run serially, in order), however they spell the path.
    #[test]
    fn manifests_chained_by_a_battery_file_share_a_group() {
        let dir = std::env::temp_dir().join(format!("luna-srm-groups-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let bodies = [
            "rom = \"x.sfc\"\nsrm_out = \"save.srm\"\n", // 0 writes
            "rom = \"x.sfc\"\n",                         // 1 alone
            "rom = \"x.sfc\"\nsrm_in = \"./sub/../save.srm\"\n", // 2 reads 0's file
            "rom = \"x.sfc\"\nsrm_out = \"other.srm\"\n", // 3 alone
            "rom = \n",                                  // 4 malformed, alone
            "rom = \"x.sfc\"\nsrm_in = \"save.srm\"\nsrm_out = \"next.srm\"\n", // 5 reads 0, writes
            "rom = \"x.sfc\"\nsrm_in = \"next.srm\"\n",  // 6 reads 5's file
        ];
        let manifests: Vec<std::path::PathBuf> = bodies
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let p = dir.join(format!("m{i}.toml"));
                std::fs::write(&p, b).unwrap();
                p
            })
            .collect();
        let groups = super::srm_groups(&manifests);
        assert_eq!(groups, vec![vec![0, 2, 5, 6], vec![1], vec![3], vec![4]]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `[asserts.dma]` counts frame by frame instead of storing the trace
    /// (`OpenSNES` 2026-09-29): folding the events in pieces must give the
    /// same counts as folding them at once, and only VRAM data-port bytes
    /// count — screen-on for the per-frame budget, outside any blank for
    /// `unsafe_writes`.
    #[test]
    fn the_dma_tally_counts_the_same_in_pieces() {
        let ev = |frame, b_offset, blank, force_blank| luna_api::DmaTraceEvent {
            src_full: 0x7E_0000,
            vram_word: 0x1000,
            cgram_entry: 0,
            b_offset,
            value: 0,
            channel: 0,
            frame,
            line: 10,
            hclock: 0,
            blank,
            force_blank,
            end_line: 10,
            end_hclock: 0,
        };
        let events = [
            ev(1, 0x18, true, false),  // VBlank: safe, screen-on
            ev(1, 0x19, false, false), // active display: unsafe
            ev(2, 0x18, false, true),  // forced blank: safe, not budgeted
            ev(2, 0x22, false, false), // CGRAM: not a VRAM byte
            ev(3, 0x18, false, false), // unsafe
            ev(3, 0x19, true, false),  // safe
        ];
        let mut whole = super::DmaTally::default();
        whole.fold(&events);
        let mut pieces = super::DmaTally::default();
        for chunk in events.chunks(2) {
            pieces.fold(chunk);
        }
        for t in [&whole, &pieces] {
            assert_eq!(t.unsafe_writes, 2);
            assert_eq!(
                t.first_unsafe.map(|f| f.0),
                Some(1),
                "first offender: frame 1"
            );
            assert_eq!(t.per_frame.get(&1), Some(&2));
            assert_eq!(t.per_frame.get(&2), None, "forced blank is not budgeted");
            assert_eq!(t.per_frame.get(&3), Some(&2));
            assert!(!t.overflowed);
        }
    }

    #[test]
    fn a_key_can_point_into_an_array() {
        use super::resolve_key;
        let em = luna_api::Emulator::new();
        // BANK:OFFSET keeps working, and takes an offset too.
        assert_eq!(resolve_key(&em, "7E:0010"), Ok(0x7E_0010));
        assert_eq!(resolve_key(&em, "7E:0010+16"), Ok(0x7E_0020));
        assert_eq!(resolve_key(&em, "7E:0010+0x10"), Ok(0x7E_0020));
        assert_eq!(resolve_key(&em, "7E:0010-2"), Ok(0x7E_000E));
        // Out of the address space is an error, not a wrap.
        assert!(resolve_key(&em, "00:0000-1").is_err());
        assert!(resolve_key(&em, "FF:FFFF+1").is_err());
        // A base that is not a symbol is named in the error.
        let e = resolve_key(&em, "results+16").unwrap_err();
        assert!(e.contains("results"), "{e}");
    }

    #[test]
    fn a_script_with_no_port_for_its_device_is_an_error() {
        // Otherwise the mouse input would run into nothing and the test
        // would pass — the one outcome a test must never have.
        assert!(resolve_ports(Some("none"), None, true, false).is_err());
        assert!(resolve_ports(None, Some("pad"), false, true).is_err());
        assert!(resolve_ports(Some("joystick"), None, false, false).is_err());
    }
}
