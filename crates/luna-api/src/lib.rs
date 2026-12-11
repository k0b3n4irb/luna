//! Luna's public, transport-agnostic API.
//!
//! Every feature the emulator exposes — load a ROM, step the CPU,
//! peek memory, render a frame, drain audio — lives here as a method
//! on [`Emulator`]. The CLI, GUI, MCP server and any future
//! transport (HTTP, WebSocket, FFI) all call through this surface so
//! the emulator stays drivable from outside the binary that built it.
//!
//! ## Stability
//!
//! The workspace version tracks luna's user-facing contract (the CLI,
//! the MCP tool catalogue, `luna test` manifests, `fbhash` values), not
//! this Rust API: the crate is not published and its methods carry no
//! stability promise. See "Versioning" in `CONTRIBUTING.md`.

use std::path::Path;

/// DSP register-write trace event (issue #122), re-exported so the CLI
/// and MCP consume it through `luna-api` rather than depending on
/// `luna-apu` (`.claude/rules/api-first.md`).
pub use luna_apu::SAMPLE_RATE_HZ;
pub use luna_apu::SpcStepKind;
pub use luna_apu::dsp::{DspNoteEvent, DspWriteEvent, VOICE_TAP_DEFAULT_SECONDS};
pub use luna_cartridge::Region;
/// Header audit for a physical cartridge (`luna cart-check`), re-exported so
/// the CLI and MCP reach it through `luna-api`.
pub use luna_cartridge::{
    AuditOptions, Finding, Severity, audit as audit_cartridge, audit_with as audit_cartridge_with,
};
use luna_cartridge::{CartError, Cartridge};
pub use luna_core::PowerOnState;
use luna_core::Snes;
/// Controller-port device kind (pad / mouse / super scope), re-exported so the
/// GUI's port-device selector goes through `luna-api`, not `luna-core`.
pub use luna_core::controller::PortDevice;
pub use luna_core::{
    BREAK_SOURCE_ID, BreakCpu, BreakHit, BreakKind, BreakpointInfo, CpuTraceEvent, DmaTraceEvent,
    Dsp1TraceEvent, Dsp1TraceKind, GsuBusAccess, GsuBusEvent, MailboxEvent, MailboxEventKind,
    MapperKind, MemEventKind, MemOrigin, MemTraceEvent, MemTraceFilter, Profile, ProfileSample,
    Sa1LogEvent, Sa1SideEvent, Sa1Stats, Sa1TraceEvent, Spc700TraceEvent, SuperFxJob,
    SuperFxTraceEvent, WatchSpace, wram_poke_index,
};
/// Decoded BG tilemap image (Tilemap Viewer), re-exported so the GUI uses
/// `luna_api::TilemapImage` rather than depending on `luna-ppu`.
pub use luna_ppu::TilemapImage;
/// Framebuffer dimensions (256×224, 239 rows in overscan), re-exported so front-ends size their
/// texture/window through `luna-api` rather than depending on `luna-ppu`.
pub use luna_ppu::{FRAME_H, FRAME_H_MAX, FRAME_W};
pub use provenance::{VramLastWrite, VramProvEntry, VramProvReport, vram_provenance_rules};
use serde::Serialize;
pub use strict::{StrictFault, StrictReport, strict_rules};

/// This build's version: the workspace version, the commit it was built
/// from, `-dirty` when its code differs from that commit
/// (`1.39.0+4360f7c`); the plain version when built without git.
pub const VERSION: &str = env!("LUNA_BUILD_VERSION");

pub mod access;
pub use access::AccessCounter;
pub use memory_search::{SearchFilter, SearchFormat, SearchOperator, SearchRow, SearchTarget};
pub use memory_view::{
    AccessKind, ByteShade, ByteView, FadeSpeed, FindData, FindFilters, HighlightOptions, NavTarget,
    TextTable,
};
pub use trace_arm::TraceArm;
pub use trace_logger::{
    StatusFormat, TRACE_ROWS, TraceCpu, TraceFormatOptions, TraceOptions, TraceRow, auto_format,
};
pub mod audio_check;
pub mod code_log;
pub mod debugger;
pub mod dsp1_commands;
pub mod expr;
pub mod input;
pub mod label_import;
pub mod labels;
pub mod listing;
pub mod memory;
pub mod memory_search;
pub mod memory_view;
pub mod paths;
mod power_on;
pub mod provenance;
pub mod race_sweep;
pub mod strict;
pub mod symbols;
pub mod ticks;
pub mod ticks_arrivals;
pub mod ticks_compare;
pub mod ticks_intervals;
mod trace_arm;
pub mod trace_logger;
pub mod video;
mod vocab;
mod vram_writers;
pub mod workspace;

pub use audio_check::{
    AUDIO_CHECK_SCHEMA, AudioCheckOptions, AudioClip, AudioFault, AudioRegion, AudioReport,
    AudioSummary, AudioThresholds, FaultKind, FaultSeverity, audio_check, audio_check_files,
    parse_wav,
};
pub use debugger::{
    CallStackRow, DebuggerStatus, FindResult, FunctionRow, GotoResult, LabelRow, SpcCallFrame,
    WatchStyle,
};
pub use expr::{ExprAccess, ExprCpu, ExprKind, ExprResult, Expression};
pub use input::{FRAME_STEP_BUDGET, InputEvent, InputScript, ScriptBound, WatchEvent};
pub use labels::{Label, LabelError, LabelHit, LabelStore, MlbImport};
pub use listing::{
    BlockView, ListingCpu, ListingOptions, ListingPos, ListingRow, RowBreakpoint, RowCode, RowKind,
};
pub use memory::{MemoryKind, MemoryLocation};
pub use power_on::parse_power_on;
pub use race_sweep::{
    BaselineInterrupt, RACE_SWEEP_SCHEMA, RaceBaseline, RaceCompare, RaceCompareOut, RaceDiff,
    RaceEnd, RaceSummary, RaceSweepReport, RaceSweepRequest, RaceSweepSpec, RaceTrial, RaceVerdict,
    RaceWarm,
};
pub use ticks::{
    TICK_RECORD_VERSION, TickInput, TickInputTable, TickOutcome, TickPoint, TickPoke, TickPokeOn,
    TickRecordOptions, TickResume, TickShots, TickSpec, TickStart, TickZone, check_tick_condition,
    tick_record_schema, write_wav,
};
pub use ticks_arrivals::{
    ARRIVALS_FORMAT, ArrivalsStart, ArrivalsUntil, TickArrivals, arrivals_path,
};
pub use ticks_compare::{
    CompareEnd, CompareOptions, CompareSide, FirstDivergence, TickComparison, UnpairedTick,
    ZoneDiff, compare_tick_records,
};
pub use ticks_intervals::{
    IntervalOptions, IntervalsOver, TickInterval, TickIntervals, tick_intervals,
};
pub use vocab::{
    dsp_register_index, dsp_register_name, dsp_register_table, force_mapper_names, parse_region,
};
pub use vram_writers::{
    CgramWriterRow, VramOverlap, VramWriteKind, VramWriterRow, VramWriters, VramWritersReport,
    WriteTotals,
};
pub use workspace::{Workspace, breakpoint_memory, workspace_path};

/// Parse a controller-device name — the CLI `--port1/--port2` and MCP
/// `set_port_device` vocabulary: `pad` (or `joypad`), `mouse`, `superscope`,
/// `multitap`. Case-insensitive.
pub fn parse_port_device(name: &str) -> Result<PortDevice, String> {
    match name.to_ascii_lowercase().as_str() {
        "pad" | "joypad" => Ok(PortDevice::Pad),
        "mouse" => Ok(PortDevice::Mouse),
        "superscope" => Ok(PortDevice::SuperScope),
        "multitap" => Ok(PortDevice::Multitap),
        "none" | "empty" | "unplugged" => Ok(PortDevice::None),
        other => Err(format!(
            "unknown device `{other}` (pad, mouse, superscope, multitap, none)"
        )),
    }
}
pub use symbols::{SymbolError, SymbolKind, SymbolSpace, SymbolTable};
use thiserror::Error;

/// Errors surfaced from [`Emulator`] methods.
#[derive(Debug, Error)]
pub enum ApiError {
    /// Caller asked for a ROM-dependent operation before
    /// [`Emulator::load_rom`] succeeded.
    #[error("no ROM loaded — call load_rom first")]
    NoRom,
    /// Cartridge parsing or layout detection failed.
    #[error("cartridge: {0}")]
    Cart(#[from] CartError),
    /// Cartridge needs a coprocessor luna does not yet emulate (Cx4,
    /// OBC1, DSP-2/3/4, SPC7110, …) — the error names the chip.
    #[error("{0}")]
    UnsupportedMapper(#[from] luna_core::UnsupportedMapper),
    /// `step` / etc. panicked inside the core.
    #[error("emulator panicked: {0}")]
    Panic(String),
    /// A debug call got an invalid argument (e.g. an unknown register name).
    #[error("{0}")]
    BadArg(String),
    /// Save-state encode/decode failed, or a loaded state did not match
    /// the running ROM / save-state format version.
    #[error("save state: {0}")]
    SaveState(String),
    /// PNG encoding failed (e.g. in `render_frame_png`).
    #[error("image: {0}")]
    Image(#[from] image::ImageError),
    /// A coprocessor-firmware file was refused: wrong size, unreadable, or
    /// it would have replaced a working install with a broken one.
    #[error("firmware: {0}")]
    Firmware(String),
    /// Generic I/O.
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// The write-only PPU registers [`Emulator::peek_ppu_register`] reads.
pub const PPU_REGISTERS_SUPPORTED: &str = "$2100 INIDISP, $2101 OBSEL, $2105 BGMODE, \
$2106 MOSAIC, $211A M7SEL, $2123-$212B (W12SEL W34SEL WOBJSEL WH0-WH3 WBGLOG WOBJLOG), \
$212C-$212F (TM TS TMW TSW), $2130 CGWSEL, $2131 CGADSUB, $2133 SETINI";

/// Save-state format version. Bump on any breaking change to the
/// serialized layout so [`Emulator::load_state`] rejects stale blobs.
/// v2: dropped the always-`None` `Spc700::unimplemented_opcode` field
/// (the SPC700 dispatch is exhaustive), changing the bincode layout.
/// v4: `Ppu::open_bus` split into `ppu1_mdr` + `ppu2_mdr` (faithful
/// per-chip open-bus latches, ares `ppu1.mdr`/`ppu2.mdr`).
/// v5 (2026-08, #167): `rom_hash` switched from `std` `DefaultHasher`
/// (unspecified across toolchains — states silently broke across builds)
/// to explicit FNV-1a-64 over the raw ROM bytes, and the container plus
/// every mapper/coproc blob moved from bincode 1.x (EOL) to bincode 2
/// (`standard` config). Both breaks share this single bump.
/// v6 (2026-09): `Snes::mclk_acc` (v1.18.0) and `Apu::master_hz` had been
/// added under v5 with only `#[serde(default)]` — which bincode, a
/// positional format, cannot honour: a genuine v5 state mis-decoded. The
/// bump retires those; `save_state_shape_is_pinned_to_the_version` now
/// fails whenever the serialized shape moves without one. v6 also carries
/// the Super Multitap (`CpuRegs::multitap`, `joypad_tap`, `joypad3/4_latched`).
/// v7 (2026-09): `Cpu::irq_line` is gone. The 65C816 now samples both
/// interrupt lines at the instruction's last cycle (ares `lastCycle()`),
/// so the CPU no longer keeps its own copy of the coprocessor / H-V
/// level — the bus reports it at the poll instead.
/// v8 (2026-10): two fields nothing read are gone — `Spc700::bit_lat`
/// (a scratch latch neither SPC700 interpreter ever used) and
/// `Sa1Mapper::cdma` (the raw `$2231` byte; the conversion runs on the
/// `dmacb` / `dmasize` decoded from it, which stay). No behaviour change:
/// the core blob and the SA-1 mapper blob are each one byte shorter.
/// v9 (2026-10): the 5A22 multiplier / divider computes over eight and
/// sixteen CPU cycles instead of at once, so its counters and shift
/// register (`CpuRegs::alu_mpyctr`, `alu_divctr`, `alu_shift`) are state.
/// v10 (2026-11): the auto-joypad read is a 4224-clock sequence the
/// scheduler steps like ares, not a copy made at V-blank entry, so its
/// position and the word it is shifting in (`CpuRegs::joy_step`,
/// `joy_pending`) are state, and `$4218-$421F` are the live shift registers.
/// v11 (2026-11): `Snes::apu_panicked` and `Snes::apu_stub_fallback` are
/// gone. A SPC700 that executed `STOP` no longer swaps in a heuristic
/// mailbox stub nor freezes the S-DSP and the timers (ares idles it), so
/// there is no latch to save and no stub state. A v10 state taken after a
/// `STOP` could not be restored faithfully anyway.
/// v12 (2026-11): the S-DSP runs its 32 pipeline steps one per SPC cycle
/// like ares and Mesen2, not as one block per 32 cycles, so its phase
/// (`Dsp::step`) is state and the 32-cycle accumulator
/// (`Apu::sample_tick_deficit`) is gone. A v11 state could not say where in
/// the sample the pipeline stood.
pub const SAVE_STATE_VERSION: u32 = 12;

/// On-disk / on-wire save-state container produced by
/// [`Emulator::save_state`]. `core` is the bincode-encoded `Snes` (the
/// mapper trait object is skipped by serde); `mapper` is the live mapper's
/// mutable-state blob from [`luna_core::Mapper::save_state`].
#[derive(serde::Serialize, serde::Deserialize)]
struct SaveStateBundle {
    version: u32,
    rom_hash: u64,
    core: Vec<u8>,
    mapper: Vec<u8>,
}

/// Outcome of the shared instruction loop ([`Emulator::run_core`]).
struct RunCore<T> {
    /// Instructions executed.
    steps: u64,
    /// The stop value a `before` / `after` predicate returned, if one did.
    stop: Option<T>,
    /// The external interrupt flag ended the run.
    interrupted: bool,
}

/// FNV-1a 64-bit over raw bytes — the crate's stable hash for anything
/// persisted or compared across builds (ROM identity, WRAM page hashes).
/// Explicit by design: `std`'s `DefaultHasher` is unspecified across
/// toolchains, so it must never leak into persisted formats.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// What the per-voice capture held ([`Emulator::take_voice_samples`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoiceSamples {
    /// One entry per DSP sample: the (left, right) of voices 0 to 7.
    pub samples: Vec<[(i16, i16); 8]>,
    /// Samples refused for want of room (the capture's length).
    pub dropped: u64,
}

/// What ended [`Emulator::run_to_pc_or_frame`] (issue #269).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcStop {
    /// Execution reached the watched PC at this index.
    Pc(usize),
    /// The PPU frame advanced.
    Frame,
    /// The instruction budget ran out, or the CPU is `STP`-halted.
    Budget,
}

/// Which interrupt [`Emulator::inject_interrupt`] forces.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum InterruptKind {
    /// The non-maskable interrupt (vector `$FFEA` native, `$FFFA` emulation).
    Nmi,
    /// The maskable interrupt (vector `$FFEE` native, `$FFFE` emulation).
    Irq,
}

impl InterruptKind {
    /// `NMI` or `IRQ`, as printed.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Nmi => "NMI",
            Self::Irq => "IRQ",
        }
    }
}

/// What [`Emulator::inject_interrupt`] did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct InjectOutcome {
    /// The interrupt is latched and the next instruction boundary takes it.
    pub delivered: bool,
    /// Why nothing was injected (absent when `delivered`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// What [`Emulator::inject_interrupt_at`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct InjectedAt {
    /// The asked arrival was reached (the interrupt was tried there).
    pub reached: bool,
    /// Arrivals seen before the run ended.
    pub hits_seen: u64,
    /// What the injection did (absent when the arrival was not reached).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<InjectOutcome>,
    /// PPU frame where the run ended.
    pub frame: u64,
    /// Scanline where the run ended.
    pub line: u16,
}

/// Cartridge metadata returned by [`Emulator::load_rom`].
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct RomInfo {
    /// Title field from the internal SNES header.
    pub title: String,
    /// Detected mapper kind, e.g. `"LoRom"`, `"HiRom"`, `"ExHiRom"`.
    pub mapper: String,
    /// Cartridge ROM size in bytes (on disk).
    pub rom_bytes: usize,
    /// ROM size in KB as declared in the internal header (distinct from
    /// the on-disk byte count `rom_bytes`).
    pub header_rom_size_kb: u32,
    /// Battery-backed SRAM size in kilobytes.
    pub sram_kb: u32,
    /// `Ntsc`, `Pal`, or `Unknown`.
    pub region: String,
    /// `FastROM` (`MEMSEL`) eligibility from the header.
    pub fast_rom: bool,
    /// Mask-ROM version byte from the header.
    pub version: u8,
    /// 16-bit header checksum.
    pub checksum: u16,
    /// 16-bit header checksum complement.
    pub checksum_complement: u16,
    /// Whether `checksum` and `checksum_complement` are bitwise complements.
    /// This checks the pair only, not the ROM: compare `checksum` with
    /// `checksum_computed` for that.
    pub checksum_valid: bool,
    /// The checksum of the loaded image, summed over every byte (the tail
    /// of an image whose size is not a power of two is mirrored, as the
    /// header convention has it). Equal to `checksum` on a ROM whose
    /// header was fixed up after the last byte changed.
    pub checksum_computed: u16,
    /// When the cart needs an external coprocessor firmware that wasn't
    /// found (e.g. a DSP-1 game with no `dsp1b.rom`), the required
    /// filename — so a front-end can prompt for / install it. `None` when
    /// no firmware is needed or it was resolved. The game still loads
    /// (the coprocessor stays inert) so it can be inspected meanwhile.
    pub missing_firmware: Option<String>,
    /// Set when the header describes a cartridge no known board carries
    /// (today: a DSP-1 `LoROM` over 1 MB without save RAM), with what luna
    /// does about it. The ROM still loads; on a console it would not find
    /// its hardware where it looks.
    pub board_note: Option<String>,
    /// Labels auto-loaded from the WLA-DX `<rom>.sym` next to the ROM file
    /// (the wlalink convention, issue #67) — for every front-end, not just
    /// the CLI. `None` when there is no such file or the load was from bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbols_loaded: Option<usize>,
    /// Why a `<rom>.sym` sitting next to the ROM could not be parsed (the ROM
    /// itself loaded fine).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbols_error: Option<String>,
    /// What the label file next to the ROM brought in, if there is one:
    /// a ca65 `<rom>.dbg`, a bass `<rom>.sym`, a Mesen2 `<rom>.mlb` (each
    /// also `<rom>.sfc.<ext>`); the last one read when there are several.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels_loaded: Option<MlbImport>,
    /// Why a label file next to the ROM could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels_error: Option<String>,
}

/// Snapshot of the emulator's observable state. Every field maps to
/// something the GUI / debugger / tests want to inspect.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct EmulatorState {
    /// `null` until a ROM is loaded.
    pub rom: Option<RomInfo>,
    /// CPU 65C816 registers.
    pub cpu: CpuState,
    /// PPU registers + occupancy.
    pub ppu: PpuState,
    /// CPU-system registers ($4200-$421F).
    pub cpu_regs: CpuRegsState,
    /// Scanline scheduler.
    pub scheduler: SchedulerState,
    /// APU / SPC700 / DSP.
    pub apu: ApuState,
    /// DMA / HDMA controller registers ($420B-$420C, $43xx).
    pub dma: DmaState,
    /// Cumulative metrics.
    pub stats: Stats,
    /// SA-1 coprocessor CPU state, if the loaded cartridge hosts one.
    /// `None` for non-SA-1 carts. Diagnostic for main↔SA-1 mailbox
    /// debugging — lets you see at a glance whether the SA-1 PC is
    /// stuck in a polling loop, running random ROM bytes, or halted.
    pub sa1: Option<Sa1State>,
    /// Super FX (GSU) state, or `None` when the cart has no GSU.
    pub gsu: Option<GsuState>,
    /// DSP-1 (NEC uPD7725) state, if the loaded cartridge hosts one.
    /// `None` for non-DSP carts.
    pub dsp1: Option<Dsp1State>,
    /// The tracked 65C816 call stack (issue #180) — present only while
    /// [`Emulator::enable_call_stack`] tracking is on, so existing
    /// state-JSON consumers see no new key by default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call_stack: Option<Vec<CallFrame>>,
}

/// DSP-1 (NEC uPD7725) coprocessor snapshot.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct Dsp1State {
    /// Program counter.
    pub pc: u16,
    /// Status register (`SR`).
    pub sr: u16,
    /// Accumulator A.
    pub a: i16,
    /// Accumulator B.
    pub b: i16,
    /// Data register (`DR`, the CPU port).
    pub dr: u16,
    /// `RQM` — set when the chip is awaiting the master.
    pub rqm: bool,
    /// Microcode instructions executed since power-on. A harness asserts
    /// `>= 1` on this to prove the DSP-1 actually ran — the same
    /// coproc-liveness check the Super FX / SA-1 traces already allow
    /// (issue #158).
    pub instructions_executed: u64,
}

/// SA-1 coprocessor CPU snapshot.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct Sa1State {
    /// Program counter within the program bank.
    pub pc: u16,
    /// Program bank.
    pub pb: u8,
    /// Processor status flags (N V M X D I Z C).
    pub p: u8,
    /// `true` while the SA-1 is released from reset (CCNT.5 clear).
    pub running: bool,
    /// Cumulative SA-1 instructions retired since power-on — the sibling
    /// of `gsu.instructions_executed`. The breakdown (clocks, bus
    /// conflicts, region split) is in `luna profile`.
    pub instructions_executed: u64,
}

/// Super FX (GSU) architectural state — the sibling of [`Sa1State`].
///
/// The GSU could be traced but not asserted on: it had a snapshot type in
/// `luna-bus` from the start and no route to a front-end. `SCMR` is given
/// both raw and decoded, because its wire layout is scrambled and a caller
/// re-deriving `RON` / `RAN` from the byte is a bug waiting to happen —
/// and those two bits are what decide who owns the cartridge bus.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct GsuState {
    /// `true` once a Super FX cartridge is loaded (the block is absent
    /// otherwise).
    pub present: bool,
    /// Version code register (`VCR`).
    pub version: u8,
    /// `true` while the GSU is running (SFR `G` set).
    pub running: bool,
    /// R0–R15; R15 is the GSU program counter.
    pub r: [u16; 16],
    /// Status/flag register, raw.
    pub sfr: u16,
    /// Program bank register.
    pub pbr: u8,
    /// ROM data bank register.
    pub rombr: u8,
    /// RAM data bank register.
    pub rambr: bool,
    /// Cache base register.
    pub cbr: u16,
    /// Screen base register (the tile map lives at `scbr << 10`).
    pub scbr: u8,
    /// Screen-mode register, raw wire byte.
    pub scmr: u8,
    /// `SCMR.RON` — the GSU owns Game Pak ROM, so a 65816 read of it
    /// returns the busy vector rather than ROM data.
    pub scmr_ron: bool,
    /// `SCMR.RAN` — the GSU owns Game Pak RAM, so a 65816 read of it is
    /// open bus. This is why `peek` reports cart RAM as unmapped mid-job.
    pub scmr_ran: bool,
    /// Screen height select, unscrambled.
    pub scmr_ht: u8,
    /// Colour-depth mode (0..3 → 2/4/4/8 bpp).
    pub scmr_md: u8,
    /// Colour register.
    pub colr: u8,
    /// Plot-option register.
    pub por: u8,
    /// Backup-RAM write enable.
    pub bramr: bool,
    /// Config register.
    pub cfgr: u8,
    /// Clock select: `false` = 10.7 MHz, `true` = 21.4 MHz.
    pub clsr: bool,
    /// Cumulative GSU instructions retired since reset.
    pub instructions_executed: u64,
    /// CPU accesses to the cartridge made while the GSU owned it that read
    /// garbage: a dummy byte for ROM, open bus for RAM. Silent on hardware
    /// as in every emulator. A runtime that keeps the CPU busy during GSU
    /// jobs asserts this is 0 — and can, because vector fetches are
    /// counted separately.
    pub bus_violations: u64,
    /// Denied reads of the `$FFE0-$FFFF` vector page. Not a fault: the
    /// busy vector is shaped so they resolve to `$0108` (NMI) and `$010C`
    /// (IRQ), which is why Super FX titles keep their handlers in WRAM at
    /// those addresses. Star Fox does this once per frame.
    pub bus_vector_fetches: u64,
    /// Multiplies (`MULT`, `UMULT`, `FMULT`, `LMULT`) run with the fast
    /// multiplier (CFGR bit 5, MS0) while the chip was at 21 MHz (CLSR
    /// bit 0). The pair is forbidden on the console, where the product may
    /// be wrong; luna computes it exactly and counts. A runtime asserts 0.
    pub ms0_at_21mhz: u64,
}

/// How deep the stack ever reached, and where.
///
/// This is a *reach*, not simply the smallest `S` ever seen: only an
/// instruction that **lowered** `S` — a push — can move the mark, and only
/// while the CPU is in native mode.
///
/// Both rules earn their place. Emulation mode confines `S` to page 1 in
/// hardware, a régime whose absolute value says nothing about a native
/// stack. And every ROM carries `S = $01FF` out of reset into native mode
/// until `TXS` installs the real stack, so counting a value the program
/// merely inherited would pin the mark at `$01FF` for the whole run —
/// below any floor worth checking, and never actually reached by a push.
///
/// A run that never pushes in native mode reports `None`.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct StackLow {
    /// Lowest `S` observed, i.e. the deepest the stack ever reached.
    pub sp: u16,
    /// Full 24-bit PC of the instruction that took it there (numeric, like
    /// [`ProfileEntry::addr`]).
    pub pc: u32,
    /// PPU frame it happened on.
    pub frame: u64,
    /// `.sym` label covering `pc`, when a symbol table is loaded. Filled in
    /// when the figure is reported, not while the run is measuring it —
    /// "which routine went deepest" is the question this answers.
    pub symbol: Option<String>,
}

/// 65C816 register snapshot.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct CpuState {
    /// Accumulator (16-bit, low byte active in 8-bit M mode).
    pub a: u16,
    /// X index register.
    pub x: u16,
    /// Y index register.
    pub y: u16,
    /// Stack pointer.
    pub sp: u16,
    /// Program counter (within the program bank).
    pub pc: u16,
    /// Program bank.
    pub pb: u8,
    /// Data bank.
    pub db: u8,
    /// Direct page register.
    pub dp: u16,
    /// Processor status flags (N V M X D I Z C).
    pub p: u8,
    /// Emulation mode flag.
    pub e: bool,
    /// `true` after STP.
    pub stopped: bool,
    /// `true` after WAI, until an interrupt arrives.
    pub waiting: bool,
    /// Deepest `S` reached since the last reset / watermark clear, with the
    /// instruction and frame that reached it (native mode only — see
    /// [`StackLow`]). `None` before any native-mode instruction has run.
    ///
    /// A link-time RAM budget can only guess how much stack a program
    /// needs; this is what it actually used, so "stack vs globals" becomes
    /// a CI check instead of a debugging session.
    pub sp_min: Option<StackLow>,
}

/// SPC700 (audio CPU) register snapshot — the APU-core analogue of
/// [`CpuState`], for a debugger panel.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct Spc700State {
    /// Accumulator.
    pub a: u8,
    /// X index register.
    pub x: u8,
    /// Y index register.
    pub y: u8,
    /// Stack pointer low byte (stack lives at `$0100 + sp`).
    pub sp: u8,
    /// Program counter.
    pub pc: u16,
    /// Program status word (N V P B H I Z C).
    pub psw: u8,
    /// `true` once the SPC700 has executed `STOP`, until reset.
    pub stopped: bool,
    /// `true` after `SLEEP`, until an interrupt wakes the core.
    pub sleeping: bool,
}

/// Outcome of [`Emulator::run_until_break`]: either the step budget ran
/// out (`hit == None`) or a breakpoint/watchpoint fired.
#[derive(Debug, Clone, Serialize)]
pub struct RunOutcome {
    /// Instructions actually executed this call.
    pub steps: u64,
    /// The breakpoint hit that stopped the run, if any.
    pub hit: Option<BreakHit>,
    /// `true` if an external interrupt (a `pause`) ended the run before a
    /// breakpoint or the step budget (issue #92). Distinguishes a paused run
    /// (`hit == None && interrupted`) from a budget-exhausted one.
    pub interrupted: bool,
}

/// The picture a screen shows: [`Emulator::render_display_rgba`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisplayFrame {
    /// Columns: 256, or 512 for a frame drawn in hi-res.
    pub width: usize,
    /// Rows: the frame's, or twice them for a frame drawn in hi-res.
    pub height: usize,
    /// `width × height` RGBA pixels, row-major.
    pub rgba: Vec<u8>,
}

/// One recorded joypad transition captured during play (issue #83).
///
/// A capture logs only *changes* to the per-port button mask, keyed by the
/// `frame_count` at which the change was applied — the same `frame:mask`
/// checkpoint semantics the `--input` / `set_joypad` replay path consumes
/// (a mask holds until the next entry), so a capture round-trips through
/// [`input_capture_to_script`] straight back into a deterministic replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct InputCaptureEntry {
    /// `frame_count` at which this mask took effect.
    pub frame: u64,
    /// Controller port: `0` = player 1, `1` = player 2.
    pub port: u8,
    /// JOY1L/JOY1H button bitmask now in effect (see [`Emulator::set_joypad`]).
    pub mask: u16,
}

/// Render a capture (from [`Emulator::take_input_capture`]) as a `--input`
/// script string for one port: comma-separated `frame:0xMASK` checkpoints,
/// ready to feed back to `luna state --input` or the MCP replay path.
#[must_use]
pub fn input_capture_to_script(entries: &[InputCaptureEntry], port: u8) -> String {
    entries
        .iter()
        .filter(|e| e.port == port)
        .map(|e| format!("{}:0x{:04X}", e.frame, e.mask))
        .collect::<Vec<_>>()
        .join(",")
}

/// One disassembled instruction line, for a disassembly debug panel.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct DisasmLine {
    /// Address of the instruction (24-bit for the CPU bus; ≤`0xFFFF` for ARAM).
    pub addr: u32,
    /// The raw instruction bytes (1..=3).
    pub bytes: Vec<u8>,
    /// Canonical mnemonic + operands, e.g. `"MOV A, #$12"`.
    pub text: String,
    /// `true` if this line is the live program counter.
    pub is_pc: bool,
    /// Nearest symbol at or below `addr` (`name` or `name+0xNN`) when a
    /// WLA-DX `.sym` table is loaded; `None` otherwise.
    pub symbol: Option<String>,
    /// The debugger label on this address (`name`, or `name+N` inside a
    /// multi-byte label), from [`Emulator::labels`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The comment of a label that starts on this address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// PPU register snapshot + memory occupancy stats.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct PpuState {
    /// `false` when the run left the picture uncomputed (`--no-render`,
    /// [`Emulator::set_rendering`]): the machine's state is exact, and
    /// nothing that reads the screen is available.
    pub rendering: bool,
    /// `$2100` — bit 7 forced-blank, bits 0-3 brightness.
    pub inidisp: u8,
    /// `$2105` — bits 0-2 BG mode, bit 3 BG3 priority, bits 4-7 tile sizes.
    pub bgmode: u8,
    /// Current VRAM word address.
    pub vram_addr_words: u16,
    /// Count of writes to INIDISP since reset.
    pub inidisp_write_count: u64,
    /// CGRAM colour 0 (backdrop).
    pub backdrop: u16,
    /// `$2101` — sprite size + base.
    pub obsel: u8,
    /// How many of VRAM's 65 536 bytes are non-zero.
    pub vram_non_zero: usize,
    /// How many of CGRAM's 256 colours are non-zero.
    pub cgram_non_zero: usize,
    /// How many of OAM's 544 bytes are non-zero.
    pub oam_non_zero: usize,
    /// First 16 sprites' OAM low-table entries (64 bytes total, 4
    /// bytes per sprite: X.lo, Y, Tile.lo, Attrs). Lets debuggers
    /// see at a glance whether sprite 0 (e.g. Mario in SMW) has
    /// been written without dumping the full 544 bytes.
    pub oam_low_excerpt: Vec<u8>,
    /// High-table excerpt (first 4 bytes = sprites 0..15 size +
    /// X-bit-8). Together with `oam_low_excerpt` reconstructs the
    /// full state for the first 16 sprites.
    pub oam_high_excerpt: Vec<u8>,
    /// `$212C` TM — main-screen layer enable (bits 0..4 = BG1..BG4, OBJ).
    pub tm: u8,
    /// `$212D` TS — sub-screen layer enable.
    pub ts: u8,
    /// `$212E` TMW — main-screen window-clip mask.
    pub tmw: u8,
    /// `$212F` TSW — sub-screen window-clip mask.
    pub tsw: u8,
    /// `$2130` CGWSEL.
    pub cgwsel: u8,
    /// `$2131` CGADSUB.
    pub cgadsub: u8,
    /// `$2132` COLDATA red channel.
    pub coldata_r: u8,
    /// `$2132` COLDATA green channel.
    pub coldata_g: u8,
    /// `$2132` COLDATA blue channel.
    pub coldata_b: u8,
    /// `$2133` SETINI.
    pub setini: u8,
    /// `$2123` W12SEL.
    pub w12sel: u8,
    /// `$2124` W34SEL.
    pub w34sel: u8,
    /// `$2125` WOBJSEL.
    pub wobjsel: u8,
    /// `$212A` WBGLOG.
    pub wbglog: u8,
    /// `$212B` WOBJLOG.
    pub wobjlog: u8,
    /// `$2126..$2129` window left/right edges (WH0..WH3).
    pub windows: [u8; 4],
    /// Per-BG state: tilemap base, char base, scrolls, tilemap size.
    pub bgs: [BgInfo; 4],
    /// CGRAM dump — 256 BGR555 colours.
    pub cgram: Vec<u16>,
    /// Full OAM dump — 544 bytes (512 low table + 32 high table).
    pub oam_full: Vec<u8>,
    /// `$2106` MOSAIC.
    pub mosaic: u8,
    /// `$211A` M7SEL.
    pub m7sel: u8,
    /// `$211B` M7A — Mode-7 matrix A.
    pub m7a: i16,
    /// `$211C` M7B — Mode-7 matrix B.
    pub m7b: i16,
    /// `$211D` M7C — Mode-7 matrix C.
    pub m7c: i16,
    /// `$211E` M7D — Mode-7 matrix D.
    pub m7d: i16,
    /// `$211F` M7X — Mode-7 centre X.
    pub m7x: i16,
    /// `$2120` M7Y — Mode-7 centre Y.
    pub m7y: i16,
    /// `$210D` M7HOFS — Mode-7 horizontal scroll.
    pub m7_hofs: i16,
    /// `$210E` M7VOFS — Mode-7 vertical scroll.
    pub m7_vofs: i16,
    /// `$2134-$2136` MPYL/MPYM/MPYH 24-bit hardware product.
    pub mpy: i32,
    /// `$213E` STAT77 (PPU1 status).
    pub stat77: u8,
    /// `$213F` STAT78 (PPU2 status).
    pub stat78: u8,
    /// `$213C` OPHCT — latched horizontal counter.
    pub ophct: u16,
    /// `$213D` OPVCT — latched vertical counter.
    pub opvct: u16,
}

/// Per-BG serialisable view.
#[derive(Debug, Clone, Copy, Serialize, schemars::JsonSchema)]
pub struct BgInfo {
    /// VRAM word address of the tilemap base ($2107..$210A).
    pub tilemap_addr_words: u16,
    /// VRAM word address of the character (tile) base.
    pub char_addr_words: u16,
    /// 10-bit horizontal scroll.
    pub h_scroll: u16,
    /// 10-bit vertical scroll.
    pub v_scroll: u16,
    /// BG*SC tilemap-size bits (0=32×32, 1=64×32, 2=32×64, 3=64×64).
    pub tilemap_size: u8,
}

/// CPU-system register snapshot (`$4200-$421F`).
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct CpuRegsState {
    /// `$4200`.
    pub nmitimen: u8,
    /// `$4212`.
    pub hvbjoy: u8,
    /// Latched NMI line (read of `$4210` clears it).
    pub nmi_flag: bool,
    /// Latched IRQ line.
    pub irq_flag: bool,
    /// `$4201` WRIO — programmable I/O port output.
    pub wrio: u8,
    /// `$4202` WRMPYA — multiply operand A.
    pub wrmpya: u8,
    /// `$4203` WRMPYB — multiply operand B.
    pub wrmpyb: u8,
    /// `$4204/$4205` WRDIV — 16-bit dividend.
    pub wrdiv: u16,
    /// `$4206` WRDVDD — 8-bit divisor.
    pub wrdvdd: u8,
    /// `$4207/$4208` HTIME — horizontal IRQ target.
    pub htime: u16,
    /// `$4209/$420A` VTIME — vertical IRQ target.
    pub vtime: u16,
    /// `$4216/$4217` RDMPY — multiply / remainder result.
    pub rdmpy: u16,
    /// `$4214/$4215` RDDIV — divide quotient result.
    pub rddiv: u16,
    /// `$4218/$4219` joypad 1 (auto-read): the live shift register, so a
    /// value read while `hvbjoy` bit 0 is set is a partial word.
    pub joy1: u16,
    /// `$421A/$421B` joypad 2 (auto-read), live like `joy1`.
    pub joy2: u16,
    /// `$420D` MEMSEL — `FastROM` enable (bit 0).
    pub memsel: u8,
}

/// One DMA/HDMA channel's registers (`$43x0-$43xA`).
#[derive(Debug, Clone, Copy, Serialize, schemars::JsonSchema)]
pub struct DmaChannelState {
    /// `$43x0` `DMAPx` — the byte as last written, which is what a read of
    /// the register returns (bit 5 included).
    pub params: u8,
    /// `$43x1` `BBADx` — B-bus address (`$2100 + bbad`).
    pub bbad: u8,
    /// `$43x2/$43x3` `A1Tx` — A-bus address.
    pub a_addr: u16,
    /// `$43x4` `A1Bx` — A-bus bank.
    pub a_bank: u8,
    /// `$43x5/$43x6` `DASx` — byte count / HDMA indirect address.
    pub das: u16,
    /// `$43x7` `A2Bx` — HDMA indirect bank.
    pub dasb: u8,
    /// `$43x8/$43x9` `A2Ax` — HDMA table pointer.
    pub a2a: u16,
    /// `$43xA` `NTRLx` — HDMA line counter.
    pub ntlr: u8,
}

/// DMA / HDMA controller registers.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct DmaState {
    /// The 8 channels ($430x-$437x).
    pub channels: [DmaChannelState; 8],
    /// `$420B` MDMAEN — general-DMA enable mask.
    pub mdmaen: u8,
    /// `$420C` HDMAEN — HDMA enable mask.
    pub hdmaen: u8,
}

/// Scanline scheduler snapshot.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct SchedulerState {
    /// 0..=261 on NTSC; 225..=261 is `VBlank`.
    pub ppu_line: u16,
    /// Master cycles consumed within the current scanline.
    pub mcycles_in_line: u32,
    /// Frames completed since reset.
    pub frame_count: u64,
    /// Number of NMIs delivered to the CPU.
    pub nmis_serviced: u64,
    /// `frame_count` when the last NMI was delivered, `null` if none since
    /// power-on, reset or a state load. `frame_count - last_nmi_frame <= 1`
    /// means the NMI is still alive, where `nmis_serviced > 0` also passes
    /// a ROM whose NMI died after boot.
    pub last_nmi_frame: Option<u64>,
}

/// One DSP voice, as a debugger wants to read it: the register file
/// values that drive it **plus** the live decode state, in one object
/// instead of eight parallel arrays (issue #122).
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct DspVoiceState {
    /// Voice index 0-7 (register block `$x0-$x9`).
    pub index: u8,
    /// Currently producing output (envelope non-zero or not released).
    pub keyed_on: bool,
    /// `$x0` VOL(L) — signed left volume.
    pub vol_l: i8,
    /// `$x1` VOL(R) — signed right volume.
    pub vol_r: i8,
    /// `$x2`/`$x3` P — 14-bit pitch (`0x1000` = 1:1 playback).
    pub pitch: u16,
    /// `$x4` SRCN — sample-directory index this voice plays.
    pub srcn: u8,
    /// `$x5` ADSR1 (`ADSR enable` + attack/decay rates).
    pub adsr1: u8,
    /// `$x6` ADSR2 (sustain level + release rate).
    pub adsr2: u8,
    /// `$x7` GAIN (used when ADSR is disabled).
    pub gain: u8,
    /// `$x8` ENVX — the envelope value as the *register* reports it.
    pub envx: u8,
    /// `$x9` OUTX — the voice's most recent output sample, register-side.
    pub outx: i8,
    /// Live 11-bit envelope the DSP is applying right now — independent
    /// of `ENVX`, which the driver may not have re-read.
    pub envelope: u16,
    /// Live ADSR phase (`Attack` / `Decay` / `Sustain` / `Release`).
    pub envelope_phase: String,
    /// Current BRR block address in ARAM (advances 9 bytes per block).
    pub brr_addr: u16,
    /// 14-bit pitch accumulator; `0x4000` = one BRR sample per tick.
    pub pitch_acc: u16,
}

/// DSP global state + the eight voices, structured (issue #122).
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct DspState {
    /// The eight voices, index order.
    pub voices: Vec<DspVoiceState>,
    /// `$0C` MVOL(L) — master volume left.
    pub mvol_l: i8,
    /// `$1C` MVOL(R) — master volume right.
    pub mvol_r: i8,
    /// `$2C` EVOL(L) — echo volume left.
    pub evol_l: i8,
    /// `$3C` EVOL(R) — echo volume right.
    pub evol_r: i8,
    /// `$0D` EFB — echo feedback.
    pub efb: i8,
    /// `$4C` KON — most recent key-on write.
    pub kon: u8,
    /// `$5C` KOFF — most recent key-off write.
    pub koff: u8,
    /// `$6C` FLG — reset / mute / echo-write-disable + noise clock.
    pub flg: u8,
    /// `$7C` ENDX — per-voice "sample ended" flags.
    pub endx: u8,
    /// `$2D` PMON — per-voice pitch modulation enable.
    pub pmon: u8,
    /// `$3D` NON — per-voice noise enable.
    pub non: u8,
    /// `$4D` EON — per-voice echo enable.
    pub eon: u8,
    /// `$5D` DIR — sample-directory page (`DIR << 8` in ARAM).
    pub dir: u8,
    /// `$6D` ESA — echo-buffer start page in ARAM.
    pub esa: u8,
    /// `$7D` EDL — echo delay (buffer length).
    pub edl: u8,
}

/// APU / SPC700 / DSP snapshot.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct ApuState {
    /// SPC700 program counter.
    pub spc_pc: u16,
    /// `true` if the SPC700 has stopped (`STP`).
    pub spc_stopped: bool,
    /// `true` once the SPC has left the IPL ROM area at `$FFC0`.
    pub past_iplrom: bool,
    /// `$2140-$2143` bytes the SPC has placed on the CPU side.
    pub to_cpu_ports: [u8; 4],
    /// `$F4-$F7` bytes the CPU has placed on the SPC side.
    pub to_spc_ports: [u8; 4],
    /// Master volume left (signed 7-bit).
    pub mvol_l: i8,
    /// Master volume right.
    pub mvol_r: i8,
    /// KON register (`$4C`) most-recent write.
    pub kon: u8,
    /// ENDX register (`$7C`).
    pub endx: u8,
    /// Number of DSP voices currently playing.
    pub active_voices: u8,
    /// How many stereo samples are buffered in `audio_queue`.
    pub audio_queue_len: usize,
    /// The most recent mixed stereo sample.
    pub last_audio_sample: (i16, i16),
    /// Full 128-byte DSP register file (`$00..$7F`). Lets debuggers see
    /// per-voice volume/pitch/SRCN/ADSR/GAIN + global DIR/EVOL/EON/PMON
    /// without re-reading via the bus port.
    pub dsp_regs: Vec<u8>,
    /// First 64 bytes of ARAM at the BRR sample directory base
    /// (`DIR << 8`). Each 4-byte entry is `start_lo/start_hi/loop_lo`/
    /// `loop_hi`; 64 bytes covers 16 SRCN entries — enough to see what
    /// samples the driver has set up.
    pub dir_excerpt: Vec<u8>,
    /// Per-voice "is currently playing" (mirror of `voice_active`).
    pub voice_active: [bool; 8],
    /// Per-voice ADSR phase as a string for easy reading.
    pub voice_phase: [String; 8],
    /// Per-voice 11-bit envelope value (0..0x7FF). Independent of
    /// the `ENVX` register reading — this is the live value the DSP
    /// is using right now.
    pub voice_envelope: [u16; 8],
    /// Per-voice current BRR block address in ARAM. Set on KON from
    /// the sample directory and advanced by 9 bytes per consumed
    /// BRR block.
    pub voice_block_addr: [u16; 8],
    /// First 36 bytes of ARAM at each voice's current BRR block (4
    /// blocks of 9 bytes per voice) — lets debuggers spot whether the
    /// SPC has actually uploaded BRR data with sane headers (scale
    /// 0..12, varying filter, end/loop bits sparse).
    pub voice_brr_dump: Vec<Vec<u8>>,
    /// Per-voice 4-sample BRR history (newest first). Direct view of
    /// the post-IIR-decoded samples used as input to the Gaussian
    /// interpolator. If this is all zeros for an active voice with a
    /// non-zero envelope, decoding is failing somewhere upstream.
    pub voice_brr_history: Vec<Vec<i16>>,
    /// Per-voice 14-bit pitch accumulator. Threshold 0x4000 = 1 BRR
    /// sample per output tick.
    pub voice_pitch_acc: [u16; 8],
    /// Structured DSP view — the register file and the live decode
    /// state per voice, in one object (issue #122). The flat
    /// `voice_*` arrays above are kept for existing consumers.
    pub dsp: DspState,
}

/// One decoded OAM sprite (size, flips, and high-table bits resolved),
/// mirroring `luna_ppu::SpriteEntry` so front-ends can list sprites
/// without depending on `luna-ppu` directly.
#[derive(Debug, Clone, Copy, Serialize, schemars::JsonSchema)]
pub struct SpriteInfo {
    /// OAM index (0..=127).
    pub index: usize,
    /// Signed X position (-256..=255 after high-table sign extension).
    pub x: i16,
    /// 8-bit Y position.
    pub y: u8,
    /// 9-bit tile number.
    pub tile: u16,
    /// 3-bit palette index.
    pub palette: u8,
    /// 2-bit priority (0-3).
    pub priority: u8,
    /// Horizontal flip flag.
    pub h_flip: bool,
    /// Vertical flip flag.
    pub v_flip: bool,
    /// Sprite width in pixels.
    pub w: u16,
    /// Sprite height in pixels.
    pub h: u16,
}

/// A side-effect-free memory peek with its open-bus accounting
/// ([`Emulator::peek_memory_checked`], issue #222).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeekBytes {
    /// The bytes read (`$FF` where nothing is mapped, like the bus).
    pub bytes: Vec<u8>,
    /// How many of `bytes` fell on an unmapped address.
    pub unmapped: usize,
}

/// The JSON Schema of [`EmulatorState`] — the `state` JSON `luna state`
/// / the MCP `state` tool emit — as pretty-printed JSON (issue #222). Lets
/// a harness discover the nested field set without exploring by trial;
/// generated from the same types, so it can never lag the output.
pub fn state_json_schema() -> String {
    let schema = schemars::schema_for!(EmulatorState);
    serde_json::to_string_pretty(&schema).expect("schema serialises")
}

/// Master cycles split by who consumed them (issue #223). The six
/// consumer fields partition `total` exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, schemars::JsonSchema)]
pub struct MclkBuckets {
    /// CPU executing instructions (bus accesses + internal cycles,
    /// interrupt dispatch, the reset sequence).
    pub cpu_active: u64,
    /// CPU parked in `WAI` waiting for an interrupt — the frame's headroom.
    pub cpu_wai: u64,
    /// CPU halted by `STP`.
    pub cpu_stp: u64,
    /// General-purpose DMA bursts (`$420B`), CPU halted.
    pub dma: u64,
    /// HDMA table fetches + transfers + frame-start init, charged as CPU
    /// stalls at each scanline crossing.
    pub hdma: u64,
    /// The once-per-scanline DRAM refresh halt (40 master clocks).
    pub refresh: u64,
    /// Sum of the six buckets.
    pub total: u64,
}

/// The 256-byte page of WRAM (as bank `$7E`/`$7F`) a PC executes from, or
/// `None` for a PC outside RAM. The 8 KB low-RAM mirror in banks
/// `$00-$3F` / `$80-$BF` is the same memory as `$7E:0000-1FFF`.
const fn ram_page(pc: u32) -> Option<u32> {
    let bank = pc >> 16;
    let off = pc & 0xFFFF;
    match bank {
        0x7E | 0x7F => Some(pc & 0xFF_FF00),
        0x00..=0x3F | 0x80..=0xBF if off < 0x2000 => Some(0x7E_0000 | (off & 0xFF00)),
        _ => None,
    }
}

impl From<&luna_core::MclkBuckets> for MclkBuckets {
    fn from(b: &luna_core::MclkBuckets) -> Self {
        Self {
            cpu_active: b.cpu_active,
            cpu_wai: b.cpu_wai,
            cpu_stp: b.cpu_stp,
            dma: b.dma,
            hdma: b.hdma,
            refresh: b.refresh,
            total: b.total(),
        }
    }
}

/// One row of a folded profile (issue #227): a symbol (or, without one, a
/// 256-byte page) and the cost of every instruction executed under it.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct ProfileEntry {
    /// The `.sym` label the PCs fold onto, or `$BB:PP00 (no symbol)` for
    /// a page no label covers.
    pub symbol: String,
    /// 24-bit address of the label (or the page start).
    pub addr: u32,
    /// Instructions executed under the label.
    pub instructions: u64,
    /// Master cycles paid under the label: bus + internal cycles and the
    /// DMA / HDMA / refresh stalls charged while its instructions ran.
    pub mclk: u64,
    /// The part of `mclk` spent parked in `WAI` / `STP` under the label.
    pub idle_mclk: u64,
    /// `mclk` as a percentage of the profile's total.
    pub pct: f64,
    /// The row is code executing from RAM (a routine copied there, such as
    /// a `MVN` block move): its `symbol` is `[code in RAM] $7E:PP00`, never
    /// a data label.
    pub wram: bool,
    /// Distinct instruction addresses folded into this row.
    pub pcs: u32,
    /// The row's cost per PPU frame over the completed frames of the
    /// window (`OpenSNES` R-B) — `None` when no frame completed while it
    /// ran. The trailing partial frame is not counted.
    pub per_frame: Option<ProfilePerFrame>,
}

/// One row's master cycles per PPU frame (`OpenSNES` R-B): the number a
/// VBlank-budget gate compares against.
#[derive(Debug, Clone, Copy, Serialize, schemars::JsonSchema)]
pub struct ProfilePerFrame {
    /// Most master cycles the row cost in one completed frame.
    pub max: u64,
    /// The PPU frame that cost `max` (the first one, on a tie).
    pub max_frame: u64,
    /// Mean cost over **every** completed frame of the window — a frame
    /// the row did not run in counts as 0.
    pub mean: u64,
    /// Completed frames the row ran in.
    pub frames: u64,
}

/// A folded profile (issue #227).
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct ProfileReport {
    /// Master cycles across every sample (the `pct` denominator).
    pub total_mclk: u64,
    /// Instructions across every sample.
    pub instructions: u64,
    /// PPU frames completed inside the window (the `per_frame.mean`
    /// denominator).
    pub frames: u64,
    /// Rows, heaviest `mclk` first.
    pub entries: Vec<ProfileEntry>,
    /// One row per completed PPU frame of the window, in order: where the
    /// frame's time went and whether the NMI found the program still
    /// working (issue #270).
    pub frame_series: Vec<ProfileFrame>,
    /// The heaviest frames with their per-symbol cost, heaviest first.
    /// Empty unless [`Emulator::enable_profile_worst`] asked for some.
    pub worst_frames: Vec<ProfileWorstFrame>,
}

/// One PPU frame of a profile (issue #270). `active_mclk + idle_mclk +
/// hdma_mclk + refresh_mclk == total_mclk`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct ProfileFrame {
    /// The PPU frame.
    pub frame: u64,
    /// What the program used: `cpu_mclk + dma_mclk`.
    pub active_mclk: u64,
    /// CPU parked in `WAI` / `STP` — the frame's headroom.
    pub idle_mclk: u64,
    /// CPU executing instructions.
    pub cpu_mclk: u64,
    /// General-purpose DMA bursts, CPU halted.
    pub dma_mclk: u64,
    /// HDMA stalls.
    pub hdma_mclk: u64,
    /// DRAM refresh halts (40 master clocks a line).
    pub refresh_mclk: u64,
    /// The part of `refresh_mclk` that fell while the CPU was parked in
    /// `WAI` / `STP`: the refresh halts a parked CPU too. `idle_mclk +
    /// refresh_in_wai_mclk` is the time the CPU spent parked, the
    /// headroom a frame gauge wants; `idle_mclk` alone keeps its meaning.
    pub refresh_in_wai_mclk: u64,
    /// The whole frame.
    pub total_mclk: u64,
    /// The NMI was raised in this frame.
    pub nmi: bool,
    /// A lag frame = a FULL frame: the NMI came while the CPU was
    /// executing, not parked in `WAI` — the main loop had not finished. It
    /// is NOT the duration of a game tick (a two-frame tick lags every
    /// other frame by design; `tick_intervals` measures ticks). Meaningful for a loop
    /// that waits for `VBlank` with `WAI`; one that polls a flag is
    /// executing at every NMI.
    pub lag: bool,
}

impl From<&luna_core::ProfileFrameTime> for ProfileFrame {
    fn from(t: &luna_core::ProfileFrameTime) -> Self {
        let b = &t.mclk;
        Self {
            frame: t.frame,
            active_mclk: b.cpu_active + b.dma,
            idle_mclk: b.cpu_wai + b.cpu_stp,
            cpu_mclk: b.cpu_active,
            dma_mclk: b.dma,
            hdma_mclk: b.hdma,
            refresh_mclk: b.refresh,
            refresh_in_wai_mclk: t.refresh_parked,
            total_mclk: b.total(),
            nmi: t.nmi,
            lag: t.nmi && t.nmi_busy,
        }
    }
}

/// One of the heaviest frames of a profile, with what ran in it
/// (issue #270).
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct ProfileWorstFrame {
    /// The frame's time.
    #[serde(flatten)]
    pub time: ProfileFrame,
    /// Its cost per symbol, heaviest first. A step that crosses the frame
    /// edge is credited whole to the frame it ends in, so the rows can
    /// differ from `total_mclk` by that one step.
    pub entries: Vec<ProfileFrameRow>,
}

/// One symbol's cost inside one frame.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct ProfileFrameRow {
    /// The `.sym` label, or the page (see [`ProfileEntry::symbol`]).
    pub symbol: String,
    /// 24-bit address of the label (or the page start).
    pub addr: u32,
    /// Master cycles paid under it in this frame, `WAI` time included.
    pub mclk: u64,
}

/// Running per-frame figures of one folded row (`OpenSNES` R-B).
#[derive(Debug, Clone, Copy, Default)]
struct ProfileFrameAcc {
    max: u64,
    max_frame: u64,
    sum: u64,
    frames: u64,
}

/// Cumulative metrics since reset.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct Stats {
    /// Total CPU steps, **including** the ticks of a CPU parked in `WAI` /
    /// `STP` (one per step) — so on an idle ROM this grows *faster* when
    /// the code does *less*. Use `instructions_active` for work done.
    pub instructions_executed: u64,
    /// Steps that executed an instruction (a parked `WAI` / `STP` tick is
    /// not one) — the count that tracks code size and work (issue #223).
    pub instructions_active: u64,
    /// Total master cycles consumed.
    pub total_mclk: u64,
    /// `total_mclk` split by consumer, cumulative since reset; the
    /// buckets sum to `total_mclk` (issue #223).
    pub mclk: MclkBuckets,
    /// The same split for the last completed PPU frame (all zero until the
    /// first frame completes). CPU headroom per frame is
    /// `last_frame.cpu_wai / last_frame.total`; the frame's DMA budget is
    /// `last_frame.dma`. A charge that crosses the frame boundary (a bus
    /// access, a DMA burst) is split at the boundary, so `total` is the
    /// frame's length.
    pub last_frame: MclkBuckets,
}

/// Value width for a narrowing memory-search session (issue #177).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchWidth {
    /// One byte per candidate.
    U8,
    /// Little-endian 16-bit value per candidate (any offset, not just
    /// aligned — game variables live anywhere).
    U16,
}

/// Comparison for [`Emulator::search_refine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchOp {
    /// Current value == the given value.
    Eq,
    /// Current value != the given value.
    Ne,
    /// Current value < the given value.
    Lt,
    /// Current value > the given value.
    Gt,
    /// Current value differs from the previous snapshot.
    Changed,
    /// Current value equals the previous snapshot.
    Unchanged,
}

/// What pushed a [`CallFrame`] (issue #180).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum CallKind {
    /// `JSR` (absolute or `(a,x)`).
    Jsr,
    /// `JSL` (long).
    Jsl,
    /// `BRK` or `COP`.
    Interrupt,
    /// An NMI taken.
    Nmi,
    /// An IRQ taken.
    Irq,
}

/// One entry of the tracked 65C816 call stack (issue #180), oldest
/// first — the last element is the innermost call.
#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct CallFrame {
    /// 24-bit entry PC of the called routine / interrupt handler.
    pub pc: u32,
    /// 24-bit address of the calling `JSR`/`JSL` instruction (for an
    /// NMI: the instruction the interrupt cut in front of).
    pub from: u32,
    /// What pushed this frame.
    pub kind: CallKind,
    /// Nearest symbol for `pc` when a `.sym` table is loaded.
    pub symbol: Option<String>,
}

/// One per-frame memory freeze (issue #178).
#[derive(Debug, Clone, Copy, Serialize, schemars::JsonSchema)]
pub struct FreezeEntry {
    /// Canonical 24-bit WRAM address (`$7E`/`$7F`).
    pub addr: u32,
    /// The byte pinned there at every frame boundary.
    pub value: u8,
}

/// One [`Emulator::search_results`] row.
#[derive(Debug, Clone, Copy, Serialize, schemars::JsonSchema)]
pub struct SearchHit {
    /// Canonical 24-bit WRAM address (`$7E`/`$7F`).
    pub addr: u32,
    /// The candidate's current value (u8 widened for byte searches).
    pub value: u16,
}

/// Live state of a narrowing search: the previous WRAM snapshot plus the
/// surviving candidate offsets.
#[derive(Debug)]
struct SearchSession {
    width: SearchWidth,
    /// WRAM as of the last `begin`/`refine` — the "previous value" side
    /// of `Changed`/`Unchanged`.
    prev: Vec<u8>,
    /// Surviving flat WRAM offsets (`0..0x20000`).
    candidates: Vec<u32>,
}

/// Result of [`Emulator::loop_probe`] — a CPU-liveness measurement.
#[derive(Debug, Clone, Copy, Serialize, schemars::JsonSchema)]
pub struct LoopProbe {
    /// Distinct `PB:PC` addresses executed during the probe. A tiny count
    /// over many instructions means the CPU is spinning in a tight loop.
    pub distinct_pcs: usize,
    /// Instructions actually executed (≤ `max_steps`; less if the CPU halted).
    pub executed: u64,
}

/// In-progress joypad capture buffer (issue #83). Records only mask
/// *changes* per port; `last_mask` de-dups so a held button costs one
/// entry, not one-per-frame.
struct InputCapture {
    entries: Vec<InputCaptureEntry>,
    last_mask: [u16; 2],
}

impl InputCapture {
    fn note(&mut self, frame: u64, port: u8, mask: u16) {
        let Some(slot) = self.last_mask.get_mut(usize::from(port)) else {
            return; // pads 1/2 only (multitap pads 3-5 are not captured)
        };
        if *slot != mask {
            *slot = mask;
            self.entries.push(InputCaptureEntry { frame, port, mask });
        }
    }
}

/// Silence panic output on THIS thread while the guard lives.
///
/// A core panic inside `step` is caught and turned into an error, so its
/// default message would be noise. luna used to do that by swapping the
/// process-wide hook around every stepping call — about 1700 times a
/// second from the GUI — which silenced panics on the UI, audio and
/// windowing threads almost all of the time, and could leave the silent
/// hook installed for good if two threads stepped at once. The hook is now
/// installed once and consults a thread-local flag.
struct QuietPanics;

thread_local! {
    static PANICS_QUIET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

static QUIET_HOOK: std::sync::Once = std::sync::Once::new();

impl QuietPanics {
    fn new() -> Self {
        QUIET_HOOK.call_once(|| {
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                if PANICS_QUIET.with(std::cell::Cell::get) {
                    return;
                }
                previous(info);
            }));
        });
        PANICS_QUIET.with(|q| q.set(true));
        Self
    }
}

impl Drop for QuietPanics {
    fn drop(&mut self) {
        PANICS_QUIET.with(|q| q.set(false));
    }
}

/// The public emulator handle. Owns at most one cartridge + Snes
/// machine at a time.
pub struct Emulator {
    snes: Option<Snes>,
    rom_info: Option<RomInfo>,
    instructions_executed: u64,
    /// Deepest native-mode stack reach since the last clear (`OpenSNES`
    /// R3). Sampled at every instruction boundary, which is exact: no
    /// 65C816 instruction pushes and then pulls within itself, so `S` is
    /// monotonic across one instruction and the boundary minimum IS the
    /// true minimum. It lives here rather than in `Snes` so the save-state
    /// shape is untouched — a measurement of the run, not of the machine.
    stack_low: Option<StackLow>,
    /// Instruction-bounded runs go on through an `STP` instead of ending
    /// there (see `run_core_with`). A host that paces itself by batches
    /// (the GUI) sets it so a stopped S-CPU leaves the picture and the
    /// sound of the rest of the machine alive.
    run_through_stp: bool,
    /// Stable hash of the loaded ROM bytes, captured at `load_rom` time.
    /// A save state records this so [`Emulator::load_state`] can refuse a
    /// state produced against a different ROM.
    rom_hash: u64,
    /// Loaded WLA-DX symbol table (issue #67); `None` until
    /// [`Emulator::load_symbols`] runs.
    symbols: Option<SymbolTable>,
    /// Debugger labels and comments, by memory and offset: the defaults
    /// at each ROM load, then the `<rom>.mlb` next to it.
    labels: labels::LabelStore,
    /// Whether [`Self::reset_labels`] puts the register names back.
    default_labels: bool,
    /// Which bytes ran as code (see [`code_log`]).
    code_log: code_log::CodeLog,
    /// Whether the run loop adds to [`Self::code_log`].
    code_logging: bool,
    /// The trace logger (see [`trace_logger`]).
    trace: trace_logger::TraceLogs,
    /// The file the ROM was loaded from (`None` for a ROM from bytes).
    rom_file: Option<std::path::PathBuf>,
    /// Live narrowing memory-search session (issue #177); `None` until
    /// [`Emulator::search_begin`] runs.
    search_session: Option<SearchSession>,
    /// Memory Search (Mesen2's), over any memory.
    mem_search: Option<memory_search::MemSearch>,
    /// The Memory Viewer's edits, for its Undo.
    edit_history: memory_view::EditHistory,
    /// The profiler's per-frame figures by folded row (`OpenSNES` R-B),
    /// folded from the core's completed frames on every run call so the
    /// pending list never outgrows one call.
    profile_frames: std::collections::BTreeMap<(String, u32), ProfileFrameAcc>,
    /// Completed frames folded since the profiler was enabled or taken.
    profile_frames_done: u64,
    /// The instruction count at which [`Self::run_script_watching`] last
    /// reported a watched PC: while it has not moved, the machine is still
    /// standing on that PC, and a new call must step off it rather than
    /// report it a second time.
    pub(crate) watch_stood_at: Option<u64>,
    /// Traces waiting for their instruction ([`Self::arm_trace_at`]).
    armed_traces: trace_arm::ArmedTraces,
    /// Completed frames of the profile, in order (issue #270).
    profile_series: Vec<ProfileFrame>,
    /// How many of the heaviest frames keep their per-symbol rows.
    profile_worst_keep: usize,
    /// Those frames, unordered until the profile is taken.
    profile_worst: Vec<ProfileWorstFrame>,
    /// Per-frame memory freezes (issue #178): `(canonical $7E/$7F WRAM
    /// address, value)`, re-applied whenever the frame counter advances
    /// in ANY run path — so a freeze behaves identically under the CLI,
    /// MCP and the GUI (the API-first coherence rule).
    freezes: Vec<(u32, u8)>,
    /// Tracked 65C816 call stack (issue #180); `None` = tracking off
    /// (the default — tracking costs one opcode peek per instruction).
    /// Maintained API-side by the run loops: the CPU core stays
    /// untouched (user decision, 2026-08-08).
    call_stack: Option<Vec<CallFrame>>,
    /// Active joypad-input capture, if recording (issue #83). `None` when
    /// not recording; fed by [`Emulator::set_joypad`], drained by
    /// [`Emulator::take_input_capture`].
    input_capture: Option<InputCapture>,
    /// Video-standard override applied to every subsequent ROM load — see
    /// [`Emulator::set_forced_region`]. `None` = honour the cartridge header.
    forced_region: Option<Region>,
    /// [`Emulator::set_power_on`]: what RAM holds when a ROM is loaded.
    power_on: PowerOnState,
    /// The compiled condition of every breakpoint that has one, by id.
    bp_conditions: std::collections::BTreeMap<u32, expr::Expression>,
    /// What else than a breakpoint stops [`Emulator::run_until_break`].
    break_sources: BreakSources,
}

/// A layer of the picture, as the per-layer capture keeps it.
#[derive(
    Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    /// BG1.
    Bg1,
    /// BG2.
    Bg2,
    /// BG3.
    Bg3,
    /// BG4.
    Bg4,
    /// The sprites.
    Obj,
}

impl Layer {
    /// Every layer, in order.
    pub const ALL: [Self; 5] = [Self::Bg1, Self::Bg2, Self::Bg3, Self::Bg4, Self::Obj];

    /// Its name: `bg1` … `bg4`, `obj`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bg1 => "bg1",
            Self::Bg2 => "bg2",
            Self::Bg3 => "bg3",
            Self::Bg4 => "bg4",
            Self::Obj => "obj",
        }
    }

    /// The layer named `name`, ignoring case.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|l| l.name().eq_ignore_ascii_case(name.trim()))
    }
}

/// Two layers that both show a pixel somewhere in a frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct LayerOverlap {
    /// The first layer.
    pub a: Layer,
    /// The second layer.
    pub b: Layer,
    /// Pixels where both show something.
    pub pixels: u32,
    /// The box around them: left column.
    pub x0: u32,
    /// Top row.
    pub y0: u32,
    /// Right column (inclusive).
    pub x1: u32,
    /// Bottom row (inclusive).
    pub y1: u32,
    /// Of `pixels`, those where `a` is in front of `b` (earlier in the
    /// PPU's priority order for the mode and the pixels' priorities).
    pub a_in_front: u32,
    /// Of `pixels`, those where `b` is in front of `a`.
    pub b_in_front: u32,
    /// Each patch of touching pixels (8-connected) on its own, largest
    /// first: two overlaps far apart are two regions.
    pub regions: Vec<OverlapRegion>,
}

/// One patch of touching pixels where two layers overlap.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct OverlapRegion {
    /// Pixels in it.
    pub pixels: u32,
    /// Left column.
    pub x0: u32,
    /// Top row.
    pub y0: u32,
    /// Right column (inclusive).
    pub x1: u32,
    /// Bottom row (inclusive).
    pub y1: u32,
    /// Of `pixels`, those where the pair's `a` is in front of its `b`.
    pub a_in_front: u32,
    /// Of `pixels`, those where `b` is in front of `a`.
    pub b_in_front: u32,
}

/// The 8-connected patches of the dots `front` marks (row-major,
/// [`FRAME_W`] wide; `Some(true)` = `a` in front, `Some(false)` = `b`),
/// largest first.
fn overlap_regions(front: &[Option<bool>]) -> Vec<OverlapRegion> {
    let mask: Vec<bool> = front.iter().map(Option::is_some).collect();
    let w = FRAME_W;
    let h = mask.len() / w;
    let mut seen = vec![false; mask.len()];
    let mut out = Vec::new();
    for start in 0..mask.len() {
        if !mask[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let mut r = OverlapRegion {
            pixels: 0,
            x0: u32::MAX,
            y0: u32::MAX,
            x1: 0,
            y1: 0,
            a_in_front: 0,
            b_in_front: 0,
        };
        while let Some(n) = stack.pop() {
            let (x, y) = (n % w, n / w);
            r.pixels += 1;
            if front[n] == Some(true) {
                r.a_in_front += 1;
            } else {
                r.b_in_front += 1;
            }
            r.x0 = r.x0.min(x as u32);
            r.y0 = r.y0.min(y as u32);
            r.x1 = r.x1.max(x as u32);
            r.y1 = r.y1.max(y as u32);
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let m = ny * w + nx;
                    if mask[m] && !seen[m] {
                        seen[m] = true;
                        stack.push(m);
                    }
                }
            }
        }
        out.push(r);
    }
    out.sort_by(|a, b| {
        b.pixels
            .cmp(&a.pixels)
            .then((a.y0, a.x0).cmp(&(b.y0, b.x0)))
    });
    out
}

/// A CPU's name in a message.
const fn cpu_label(cpu: BreakCpu) -> &'static str {
    match cpu {
        BreakCpu::Snes => "65C816",
        BreakCpu::Spc => "SPC700",
        BreakCpu::Sa1 => "SA-1",
        BreakCpu::Gsu => "Super FX",
        BreakCpu::Dsp => "DSP-1",
    }
}

/// The registry's name for an absolute 65C816 forbid memory.
const fn memory_space(kind: MemoryKind) -> Option<luna_core::WatchSpace> {
    match kind {
        MemoryKind::SnesPrgRom => Some(luna_core::WatchSpace::PrgRom),
        MemoryKind::SnesWorkRam => Some(luna_core::WatchSpace::WorkRam),
        MemoryKind::SnesSaveRam => Some(luna_core::WatchSpace::SaveRam),
        _ => None,
    }
}

/// The coprocessor CPU the cartridge's debugger hook stands for, if any.
fn coproc_cpu(mapper: &dyn luna_core::Mapper) -> Option<BreakCpu> {
    let mut cpu = None;
    mapper.with_coproc_view(&mut |v| {
        cpu = Some(match v.regs() {
            luna_core::CoprocRegs::Sa1 { .. } => BreakCpu::Sa1,
            luna_core::CoprocRegs::Gsu { .. } => BreakCpu::Gsu,
            luna_core::CoprocRegs::Dsp { .. } => BreakCpu::Dsp,
        });
    });
    cpu
}

/// A step of the debugger (Mesen2's step commands), for
/// [`Emulator::step_kind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum StepKind {
    /// One instruction (an interrupt entry counts as one).
    Into,
    /// One instruction, or a whole call: on a `JSR` / `JSL`, run until the
    /// instruction after it is reached at the same stack depth.
    Over,
    /// Until the current routine returns: an `RTS`, `RTL` or `RTI` that
    /// leaves the stack above where it was.
    Out,
    /// Until the PPU starts the next scanline.
    Scanline,
    /// Until the PPU starts the next frame.
    Frame,
    /// N instructions (Mesen2's "break in N instructions").
    Instructions(u64),
    /// N scanlines.
    Scanlines(u64),
    /// N frames.
    Frames(u64),
}

/// What, besides the registered breakpoints, stops
/// [`Emulator::run_until_break`] (Mesen2's "break on" options and its
/// "run to NMI / IRQ"). A stop by one of them reports a [`BreakHit`]
/// whose `kind` names it and whose `id` is [`BREAK_SOURCE_ID`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BreakSources {
    /// Stop before a `BRK` runs.
    pub brk: bool,
    /// Stop before a `COP` runs.
    pub cop: bool,
    /// Stop before a `WDM` runs.
    pub wdm: bool,
    /// Stop before a `STP` runs.
    pub stp: bool,
    /// Stop on the first instruction of the NMI handler.
    pub nmi: bool,
    /// Stop on the first instruction of the IRQ handler.
    pub irq: bool,
    /// Stop when the PPU reaches this scanline.
    pub scanline: Option<u16>,
}

impl Default for Emulator {
    fn default() -> Self {
        Self::new()
    }
}

impl Emulator {
    /// Build a fresh emulator with no ROM loaded yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            snes: None,
            rom_info: None,
            instructions_executed: 0,
            stack_low: None,
            run_through_stp: false,
            rom_hash: 0,
            symbols: None,
            labels: labels::LabelStore::new(),
            default_labels: true,
            code_log: code_log::CodeLog::new(),
            code_logging: false,
            trace: trace_logger::TraceLogs::new(),
            rom_file: None,
            search_session: None,
            mem_search: None,
            edit_history: memory_view::EditHistory::new(),
            profile_frames: std::collections::BTreeMap::new(),
            profile_frames_done: 0,
            watch_stood_at: None,
            armed_traces: trace_arm::ArmedTraces::new(),
            profile_series: Vec::new(),
            profile_worst_keep: 0,
            profile_worst: Vec::new(),
            freezes: Vec::new(),
            call_stack: None,
            input_capture: None,
            forced_region: None,
            power_on: PowerOnState::Zero,
            bp_conditions: std::collections::BTreeMap::new(),
            break_sources: BreakSources {
                brk: false,
                cop: false,
                wdm: false,
                stp: false,
                nmi: false,
                irq: false,
                scanline: None,
            },
        }
    }

    /// Whether a ROM is currently loaded.
    #[must_use]
    pub const fn has_rom(&self) -> bool {
        self.snes.is_some()
    }

    /// The loaded cartridge's parsed metadata, or `None` before any load.
    /// Lets a caller that loaded through a helper (e.g. the CLI's shared
    /// `load_rom_into`) recover the [`RomInfo`] for a header print-out.
    #[must_use]
    pub const fn rom_info(&self) -> Option<&RomInfo> {
        self.rom_info.as_ref()
    }

    /// Load a ROM file. On success, the emulator is ready for
    /// stepping. Returns the parsed cartridge metadata for callers
    /// that want to surface it (window title, MCP `load_rom` tool).
    pub fn load_rom(&mut self, path: &Path) -> Result<RomInfo, ApiError> {
        let mut cart = Cartridge::load(path)?;
        // Beside-ROM + embedded firmware are handled by `Cartridge::load`;
        // additionally search the luna firmware folder so a once-installed
        // `dsp1b.rom` is found for any ROM, anywhere.
        if cart.needs_coprocessor_firmware()
            && let (Some(name), Some(dir)) =
                (cart.required_firmware_filename(), Self::firmware_dir())
            && let Ok(bytes) = std::fs::read(dir.join(name))
        {
            cart.set_coprocessor_firmware(bytes);
        }
        let info = self.load_cartridge(cart)?;
        Ok(self.load_sidecar_symbols(path, info))
    }

    /// Load the symbol and label files next to `rom`, in Mesen2's order:
    /// `<rom>.dbg` (ca65; it then stands for the others), `<rom>.sym`
    /// (WLA-DX's into the symbol table, bass's into the labels),
    /// `<rom>.mlb`. The outcome goes in `info` (and in the stored
    /// [`RomInfo`]). An explicit [`Self::load_symbols`] afterwards replaces
    /// the symbols.
    fn load_sidecar_symbols(&mut self, rom: &Path, mut info: RomInfo) -> RomInfo {
        self.rom_file = Some(rom.to_path_buf());
        // Mesen2's order: `<rom>.dbg` (which then stands for the others),
        // `<rom>.sym`, `<rom>.mlb`; each `Game.ext`, else `Game.sfc.ext`.
        let beside = |ext: &str| {
            [
                rom.with_extension(ext),
                std::path::PathBuf::from(format!("{}.{ext}", rom.display())),
            ]
            .into_iter()
            .find(|p| p.is_file())
        };
        if let Some(dbg) = beside("dbg") {
            match self.load_label_file(&dbg, true) {
                Ok(n) => info.labels_loaded = Some(n),
                Err(e) => info.labels_error = Some(format!("{}: {e}", dbg.display())),
            }
            self.rom_info = Some(info.clone());
            return info;
        }
        if let Some(sym) = beside("sym") {
            match std::fs::read_to_string(&sym) {
                Ok(text) if label_import::is_wla_sym(&text) || text.trim().is_empty() => {
                    info.symbols_loaded = Some(self.load_symbols_str(&text));
                }
                Ok(text) => match self.import_labels_bass(&text) {
                    Ok(n) => info.labels_loaded = Some(n),
                    Err(e) => info.labels_error = Some(format!("{}: {e}", sym.display())),
                },
                Err(e) => info.symbols_error = Some(format!("{}: {e}", sym.display())),
            }
            self.rom_info = Some(info.clone());
        }
        if let Some(mlb) = beside("mlb") {
            match self.load_labels(&mlb, true) {
                Ok(n) => info.labels_loaded = Some(n),
                Err(e) => info.labels_error = Some(format!("{}: {e}", mlb.display())),
            }
            self.rom_info = Some(info.clone());
        }
        info
    }

    /// luna's coprocessor-firmware folder (`<config>/luna/firmware`), where
    /// files like `dsp1b.rom` live. `None` if no config dir is available.
    #[must_use]
    pub fn firmware_dir() -> Option<std::path::PathBuf> {
        dirs::config_dir().map(|d| d.join("luna").join("firmware"))
    }

    /// Install a coprocessor-firmware file into the firmware folder under
    /// the canonical name for its kind (the firmware dir is created if
    /// needed). Front-ends call this from a CLI flag or a "locate firmware"
    /// prompt; afterwards `load_rom` finds it automatically. `target` picks
    /// the destination filename (e.g. `"dsp1b.rom"`).
    pub fn install_firmware(src: &Path, target: &str) -> Result<std::path::PathBuf, ApiError> {
        // Read and vet the source BEFORE touching the destination. The
        // previous `fs::copy` took whatever it was given: a shell variable
        // that expanded to an existing but empty file replaced a good
        // 8 KB dump with 0 bytes, reported success, and left every DSP-1
        // game running with an inert chip. A firmware dump is not
        // re-downloadable, so this path must never destroy a working one.
        let bytes = std::fs::read(src)
            .map_err(|e| ApiError::Firmware(format!("cannot read {}: {e}", src.display())))?;
        if let Some(want) = Self::expected_firmware_len(target)
            && bytes.len() != want
        {
            return Err(ApiError::Firmware(format!(
                "{} is {} bytes; '{target}' must be exactly {want} \u{2014} refusing to \
                 install, so the file already installed (if any) is untouched",
                src.display(),
                bytes.len()
            )));
        }
        let dir = Self::firmware_dir().ok_or_else(|| {
            ApiError::Io(std::io::Error::other("no config directory for firmware"))
        })?;
        std::fs::create_dir_all(&dir)?;
        let dest = dir.join(target);
        // Write beside the target and rename, so an interrupted or failing
        // write cannot truncate an install that was already good.
        let staging = dir.join(format!("{target}.incoming"));
        std::fs::write(&staging, &bytes)?;
        std::fs::rename(&staging, &dest)?;
        Ok(dest)
    }

    /// Exact byte length a firmware file must have to be that firmware, or
    /// `None` for a name luna has no expectation for.
    ///
    /// Size is checked, not content: the DSP-1 and DSP-1B dumps are both
    /// legitimate at this length and other regional variants may exist, so
    /// pinning a hash would lock out valid files to catch a case the length
    /// already catches.
    #[must_use]
    pub(crate) const fn expected_firmware_len(target: &str) -> Option<usize> {
        match target.as_bytes() {
            b"dsp1b.rom" | b"dsp1.rom" => Some(luna_cartridge::DSP1_FIRMWARE_LEN),
            _ => None,
        }
    }

    /// Lower-level entry point used by tests: load a ROM blob
    /// already parsed into bytes (skips filesystem I/O).
    pub fn load_rom_bytes(&mut self, bytes: Vec<u8>) -> Result<RomInfo, ApiError> {
        let cart = Cartridge::from_bytes(bytes)?;
        self.load_cartridge(cart)
    }

    /// Load a ROM blob with a **forced** mapper, bypassing header
    /// auto-detection. Needed for headerless homebrew test ROMs (e.g. the
    /// `PeterLemon` Super FX / GSU plot tests) that carry no chipset byte.
    pub fn load_rom_bytes_forced(
        &mut self,
        bytes: Vec<u8>,
        mapper: luna_core::MapperKind,
    ) -> Result<RomInfo, ApiError> {
        let cart = Cartridge::from_bytes_forced(bytes, mapper)?;
        self.load_cartridge(cart)
    }

    /// Load a ROM **file** with a forced mapper, bypassing header
    /// auto-detection. The path-based sibling of [`Self::load_rom_bytes_forced`]
    /// — reads the file, strips a copier header, searches the firmware folder
    /// like [`Self::load_rom`], then applies `mapper`. Lets a front-end open a
    /// checksum-invalid homebrew/test ROM (`PeterLemon` corpus) that
    /// auto-detection would reject (issue #88).
    pub fn load_rom_forced(
        &mut self,
        path: &Path,
        mapper: MapperKind,
    ) -> Result<RomInfo, ApiError> {
        let bytes = std::fs::read(path)?;
        let mut cart = Cartridge::from_bytes_forced(bytes, mapper)?;
        if cart.needs_coprocessor_firmware()
            && let (Some(name), Some(dir)) =
                (cart.required_firmware_filename(), Self::firmware_dir())
            && let Ok(fw) = std::fs::read(dir.join(name))
        {
            cart.set_coprocessor_firmware(fw);
        }
        let info = self.load_cartridge(cart)?;
        Ok(self.load_sidecar_symbols(path, info))
    }

    /// Force the video standard (NTSC / PAL) for every subsequent ROM load,
    /// overriding the cartridge header's country byte. `None` restores header
    /// auto-detection.
    ///
    /// The region decides the scanline count (262 NTSC / 312 PAL) and the
    /// frame rate, so it changes every timing-derived observable — which is
    /// the point: the golden harness runs the `PeterLemon` corpus as PAL to
    /// match krom's reference captures, and a differential investigation must
    /// be able to reproduce that exact configuration from the CLI (issue
    /// #109). Sticky across loads (like a front-end setting), NOT cleared by
    /// [`Emulator::reset`]; takes effect on the next load, not retroactively.
    pub const fn set_forced_region(&mut self, region: Option<Region>) {
        self.forced_region = region;
    }

    /// The active video-standard override, if any — see
    /// [`Emulator::set_forced_region`].
    #[must_use]
    pub const fn forced_region(&self) -> Option<Region> {
        self.forced_region
    }

    /// Choose what every RAM array (WRAM, VRAM, CGRAM, OAM, APU RAM) holds
    /// when the next ROM is loaded (issue #224): zero (default), ones, or
    /// seeded pseudo-random bytes — a boot bug that only shows on real
    /// hardware's garbage RAM shows here too, reproducibly. Takes effect
    /// on the next `load_rom*`; `reset` keeps memory as hardware does.
    pub const fn set_power_on(&mut self, state: PowerOnState) {
        self.power_on = state;
    }

    /// The power-on state the next `load_rom*` applies — see
    /// [`Emulator::set_power_on`].
    pub const fn power_on(&self) -> PowerOnState {
        self.power_on
    }

    fn load_cartridge(&mut self, mut cart: Cartridge) -> Result<RomInfo, ApiError> {
        if let Some(region) = self.forced_region {
            cart.header.region = region;
        }
        // Capture a stable hash of the ROM bytes before the cartridge is
        // consumed by `try_from_cartridge`; the save-state layer uses it to
        // refuse states produced against a different ROM. FNV-1a, not the
        // std DefaultHasher: the algorithm must not drift across toolchains
        // or a state written by one build is unreadable by the next.
        let rom_hash = fnv1a_64(&cart.rom);
        let info = RomInfo {
            title: cart.header.title.clone(),
            mapper: format!("{:?}", cart.header.mapper_kind),
            rom_bytes: cart.rom.len(),
            header_rom_size_kb: cart.header.rom_size_kb,
            sram_kb: cart.header.sram_size_kb,
            region: format!("{:?}", cart.header.region),
            fast_rom: cart.header.fast_rom,
            version: cart.header.version,
            checksum: cart.header.checksum,
            checksum_complement: cart.header.checksum_complement,
            checksum_valid: cart.header.checksum_valid(),
            checksum_computed: luna_cartridge::computed_checksum(&cart.rom),
            missing_firmware: if cart.needs_coprocessor_firmware() {
                cart.required_firmware_filename().map(str::to_string)
            } else {
                None
            },
            board_note: if matches!(cart.header.mapper_kind, MapperKind::Dsp1) {
                luna_core::coproc::Dsp1Board::for_cartridge(
                    cart.header.dsp_hirom,
                    cart.rom.len(),
                    (cart.header.sram_size_kb as usize) * 1024,
                )
                .mismatch(cart.rom.len())
                .map(str::to_string)
            } else {
                None
            },
            symbols_loaded: None,
            symbols_error: None,
            labels_loaded: None,
            labels_error: None,
        };
        // Unsupported coprocessor carts surface as a typed
        // `UnsupportedMapper` error (no longer a panic). The
        // `catch_unwind` stays as a backstop for any *other* panic
        // during construction / `reset`, so a malformed ROM can't tear
        // down the whole transport.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut snes = Snes::try_from_cartridge_with(cart, self.power_on)?;
            snes.reset();
            Ok::<_, luna_core::UnsupportedMapper>(snes)
        }));
        match result {
            Ok(Ok(snes)) => {
                self.snes = Some(snes);
                self.bp_conditions.clear();
                self.rom_info = Some(info.clone());
                self.instructions_executed = 0;
                self.armed_traces.clear();
                self.rom_hash = rom_hash;
                self.reset_labels();
                self.clear_code_log();
                self.mem_search = None;
                self.edit_history.clear();
                self.rom_file = None;
                let logging = self.code_logging;
                self.enable_code_log(logging);
                self.sync_symbol_rom_map();
                Ok(info)
            }
            Ok(Err(unsupported)) => Err(ApiError::UnsupportedMapper(unsupported)),
            Err(payload) => Err(ApiError::Panic(panic_message(&payload))),
        }
    }

    /// Reset the loaded emulator to its power-on state. Equivalent
    /// to running the SNES reset vector. Errors if no ROM is loaded.
    pub fn reset(&mut self) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        // The access counters are the session's: a reset starts their counts
        // again (Mesen2), it does not turn them off.
        let counters = snes.access_counters.take();
        let spc_counters = snes.apu_real.access_counters.take();
        let frozen = snes.frozen_writes.take();
        let spc_frozen = snes.apu_real.frozen_writes.take();
        snes.reset();
        snes.access_counters = counters;
        snes.apu_real.access_counters = spc_counters;
        snes.frozen_writes = frozen;
        snes.apu_real.frozen_writes = spc_frozen;
        snes.clear_access_counters();
        self.instructions_executed = 0;
        self.armed_traces.clear();
        // The stack watermark measures a run; a reset starts a new one.
        self.stack_low = None;
        // A reset rewinds frame_count to 0; a capture spanning it would have
        // incoherent frames, so drop it (issue #83).
        self.input_capture = None;
        Ok(())
    }

    /// Deepest native-mode stack reach so far, or `None` if no native-mode
    /// instruction has run yet. See [`StackLow`].
    #[must_use]
    pub fn stack_low(&self) -> Option<StackLow> {
        self.stack_low.clone().map(|mut l| {
            l.symbol = self.symbol_for_addr(l.pc);
            l
        })
    }

    /// Start a fresh stack measurement from here — e.g. after warming up to
    /// the frame a profile run actually cares about, so the figure is the
    /// game loop's rather than the boot's.
    pub fn clear_stack_low(&mut self) {
        self.stack_low = None;
    }

    /// Set the joypad button bitmask for controller `port`: `0` / `1` for
    /// the two ports, `2`-`4` for a Super Multitap's pads B-D (players 3-5
    /// with the tap on port 2 — see [`PortDevice::Multitap`]). The mask is the SNES JOY1L/JOY1H layout — bit 15 = B,
    /// 14 = Y, 13 = Select, 12 = Start, 11..8 = Up/Down/Left/Right,
    /// 7..4 = A/X/L/R, 3..0 = 0 (signature). The mask is latched on
    /// the next auto-read pulse (`VBlank` entry when `NMITIMEN.0` is
    /// set), so callers should hold the mask for at least one frame
    /// before reading state.
    pub fn set_joypad(&mut self, port: u8, mask: u16) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.cpu_regs.set_joypad(usize::from(port), mask);
        let frame = snes.frame_count;
        // Feed an in-progress capture (issue #83): records only the change,
        // keyed by the frame it lands on — the checkpoint the replay reads.
        if let Some(cap) = self.input_capture.as_mut() {
            cap.note(frame, port, mask);
        }
        Ok(())
    }

    /// The button mask joypad `port` (0 = pad 1, 1 = pad 2) holds now:
    /// what [`Self::set_joypad`] or an input script last gave it.
    pub fn joypad(&self, port: u8) -> Result<u16, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        match port {
            0 => Ok(snes.cpu_regs.joypad1),
            1 => Ok(snes.cpu_regs.joypad2),
            _ => Err(ApiError::BadArg(format!("joypad port {port}: 0 or 1"))),
        }
    }

    /// Start recording joypad input (issue #83): every subsequent
    /// [`Self::set_joypad`] change is logged as a `frame:mask` checkpoint.
    /// The masks currently in effect become the capture's baseline, so a
    /// button already held when recording starts is captured too. Replaces
    /// any capture already in progress.
    pub fn start_input_capture(&mut self) {
        let (frame, m0, m1) = self.snes.as_ref().map_or((0, 0, 0), |s| {
            (s.frame_count, s.cpu_regs.joypad1, s.cpu_regs.joypad2)
        });
        // Baseline last_mask = the default idle state, so an idle start adds
        // no entries but a held-at-start button (mask != 0) does.
        let mut cap = InputCapture {
            entries: Vec::new(),
            last_mask: [0, 0],
        };
        cap.note(frame, 0, m0);
        cap.note(frame, 1, m1);
        self.input_capture = Some(cap);
    }

    /// Whether a joypad-input capture is currently recording (issue #83).
    #[must_use]
    pub const fn is_capturing_input(&self) -> bool {
        self.input_capture.is_some()
    }

    /// Stop recording and return the captured joypad checkpoints, sorted by
    /// frame (issue #83). Render them as an `--input` script with
    /// [`input_capture_to_script`]. Returns an empty vec if not recording.
    pub fn take_input_capture(&mut self) -> Vec<InputCaptureEntry> {
        let mut entries = self
            .input_capture
            .take()
            .map_or_else(Vec::new, |c| c.entries);
        entries.sort_by_key(|e| e.frame);
        entries
    }

    /// Select the device on a controller port (`port` 0 = port 1, 1 = port 2):
    /// `true` = SNES Mouse, `false` = standard pad. A Mouse feeds its 16-bit
    /// signature to the auto-joypad-read (how `mouseInit` detects it) and its
    /// full 32-bit stream to the matching manual `$4016`/`$4017` serial read.
    pub fn set_port_mouse(&mut self, port: u8, on: bool) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        let dev = if on {
            luna_core::controller::PortDevice::Mouse
        } else {
            luna_core::controller::PortDevice::Pad
        };
        if port == 0 {
            snes.cpu_regs.port1 = dev;
        } else {
            snes.cpu_regs.port2 = dev;
        }
        Ok(())
    }

    /// Set the port-2 Mouse's this-frame signed motion (`+dx` right, `+dy`
    /// down) and buttons (bit 0 = left, bit 1 = right). Effective once
    /// the Mouse is selected via [`Self::set_port_device`] (or
    /// [`Self::set_port_mouse`]).
    pub fn set_mouse(&mut self, dx: i32, dy: i32, buttons: u8) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.cpu_regs.mouse.dx = dx;
        snes.cpu_regs.mouse.dy = dy;
        snes.cpu_regs.mouse.buttons = buttons;
        Ok(())
    }

    /// Set a controller port's device (0 = port 1, 1 = port 2) — pad, mouse,
    /// or super scope. The GUI's per-port device selector drives this.
    pub fn set_port_device(&mut self, port: u8, device: PortDevice) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        if port == 0 {
            snes.cpu_regs.port1 = device;
        } else {
            snes.cpu_regs.port2 = device;
        }
        Ok(())
    }

    /// The device currently on a controller port (pad with no ROM loaded).
    /// No front-end reads it today: the GUI keeps its own copy of the selection.
    pub fn port_device(&self, port: u8) -> PortDevice {
        self.snes.as_ref().map_or(PortDevice::Pad, |s| {
            if port == 0 {
                s.cpu_regs.port1
            } else {
                s.cpu_regs.port2
            }
        })
    }

    /// Set the Super Scope's aimed beam position (`x`/`y` in screen pixels) and
    /// buttons (bit0 = trigger, bit1 = cursor, bit2 = turbo, bit3 = pause).
    /// Effective when a port is set to [`PortDevice::SuperScope`].
    pub fn set_superscope(&mut self, x: i32, y: i32, buttons: u8) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        let s = &mut snes.cpu_regs.super_scope;
        s.cx = x;
        s.cy = y;
        s.trigger = buttons & 0x01 != 0;
        s.cursor = buttons & 0x02 != 0;
        s.turbo = buttons & 0x04 != 0;
        s.pause = buttons & 0x08 != 0;
        Ok(())
    }

    /// Step the CPU `count` instructions (or stop early if the CPU
    /// halts or panics). Returns the number actually executed.
    pub fn step(&mut self, count: u64) -> Result<u64, ApiError> {
        self.step_interruptible(count, &std::sync::atomic::AtomicBool::new(false))
    }

    /// Like [`Self::step`], but an external `interrupt` flag ends the run
    /// early — the same escape hatch [`Self::run_until_break_interruptible`]
    /// offers. A long `step` used to be unstoppable: an MCP session that
    /// asked for millions of instructions could not be paused, and every
    /// other tool waited behind the emulator lock until it finished.
    ///
    /// The flag is **not** cleared here: its owner decides when a raise
    /// stops counting, so a pause sent while this call was still queued
    /// behind the lock is honoured rather than wiped.
    pub fn step_interruptible(
        &mut self,
        count: u64,
        interrupt: &std::sync::atomic::AtomicBool,
    ) -> Result<u64, ApiError> {
        self.run_core(count, Some(interrupt), |_, _| None::<()>, |_| None)
            .map(|run| run.steps)
    }

    /// THE instruction loop — every stepping entry point is this loop with
    /// a different stop condition, so they cannot drift apart again (they
    /// had: `run_until_pc` skipped the instruction count, freezes, the call
    /// stack and the profile; two others skipped the profile fold).
    ///
    /// Runs up to `max_steps` instructions, ending early on a `STP`ped
    /// CPU (see [`Self::run_core_with`]), on `interrupt` (polled every 4096 instructions — invisible on
    /// the run, responsive within microseconds), or when `before` (checked
    /// ahead of each instruction, with the count executed so far) or
    /// `after` (checked once it completed) returns a stop value. Each
    /// instruction gets call-stack tracking and frame-edge freezes; the
    /// cumulative instruction count and the profile are settled once at
    /// the end. A core panic is caught and surfaced as [`ApiError::Panic`].
    fn run_core<T>(
        &mut self,
        max_steps: u64,
        interrupt: Option<&std::sync::atomic::AtomicBool>,
        before: impl FnMut(&Snes, u64) -> Option<T>,
        after: impl FnMut(&mut Snes) -> Option<T>,
    ) -> Result<RunCore<T>, ApiError> {
        let end_on_stp = !self.run_through_stp;
        self.run_core_with(end_on_stp, max_steps, interrupt, before, after)
    }

    /// [`Self::run_core`] with the `STP` policy spelled out. A stopped
    /// S-CPU does not stop the machine (ares loops `idle()` on it: the PPU,
    /// the APU and the frame counter run on), so what a run does at an
    /// `STP` is the caller's contract. `end_on_stp = true`: an
    /// instruction-bounded run (`step N`, `run_until_pc`, a breakpoint
    /// run) has no more instructions to count and ends there.
    /// `false`: a frame-bounded run keeps going, each idle tick being one
    /// step, until its frame completes.
    fn run_core_with<T>(
        &mut self,
        end_on_stp: bool,
        max_steps: u64,
        interrupt: Option<&std::sync::atomic::AtomicBool>,
        mut before: impl FnMut(&Snes, u64) -> Option<T>,
        mut after: impl FnMut(&mut Snes) -> Option<T>,
    ) -> Result<RunCore<T>, ApiError> {
        use std::sync::atomic::Ordering;
        if self.snes.is_none() {
            return Err(ApiError::NoRom);
        }
        let freezes = self.freezes.clone();
        let mut cstack = self.call_stack.take();
        let mut code_log = self
            .code_logging
            .then(|| std::mem::take(&mut self.code_log));
        let mut trace = self.trace.active().then(|| std::mem::take(&mut self.trace));
        let (labels, symbols) = (&self.labels, self.symbols.as_ref());
        let armed = &mut self.armed_traces;
        let first = self.instructions_executed;
        let mut arm_at = armed.next_at();
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        if let Some(t) = trace.as_ref() {
            t.arm(snes);
        }
        // A CPU left standing on a breakpoint runs again.
        snes.apu_real.resume_break();
        if let Some(debug) = snes.mapper.coproc_debug() {
            debug.resume();
        }
        let mut last_frame = snes.frame_count;
        let mut executed = 0u64;
        let mut stack_low = self.stack_low.clone();
        let _quiet = QuietPanics::new();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            while executed < max_steps && !(end_on_stp && snes.cpu.stopped) {
                if executed & 0xFFF == 0 && interrupt.is_some_and(|f| f.load(Ordering::Relaxed)) {
                    return (None, true);
                }
                if first + executed >= arm_at {
                    armed.fire(first + executed, snes);
                    arm_at = armed.next_at();
                }
                if let Some(stop) = before(snes, executed) {
                    return (Some(stop), false);
                }
                let pre = cstack.as_ref().map(|_| Self::call_track_pre(snes));
                let code_pre = code_log.as_ref().map(|_| code_log::CodePre::capture(snes));
                // Whose instruction this is, for the stack watermark below —
                // after the step, `pc` is already the next one.
                let sp_pc = (u32::from(snes.cpu.pb) << 16) | u32::from(snes.cpu.pc);
                let sp_before = snes.cpu.sp;
                let trace_pre = trace.as_ref().and_then(|t| t.pre(labels, symbols, snes));
                snes.step();
                executed += 1;
                if let (Some(t), Some(pre)) = (trace.as_mut(), trace_pre) {
                    t.post(labels, symbols, snes, pre);
                }
                // Deepest native-mode stack REACH (`OpenSNES` R3). Two rules,
                // both needed for the figure to mean anything:
                //
                // - only while native. In emulation mode the hardware pins S
                //   to page 1, so its value belongs to another régime and
                //   would permanently undercut a native stack.
                // - only when this instruction LOWERED S, i.e. pushed. A value
                //   merely inherited or loaded is not a reach: every ROM
                //   carries S = $01FF out of reset into native mode before
                //   `TXS` installs the real stack, and recording that would
                //   pin the mark at $01FF for the whole run, below any floor
                //   worth checking.
                if !snes.cpu.e
                    && snes.cpu.sp < sp_before
                    && stack_low
                        .as_ref()
                        .is_none_or(|l: &StackLow| snes.cpu.sp < l.sp)
                {
                    stack_low = Some(StackLow {
                        sp: snes.cpu.sp,
                        pc: sp_pc,
                        frame: snes.frame_count,
                        symbol: None,
                    });
                }
                if let (Some(stack), Some(pre)) = (cstack.as_mut(), pre) {
                    Self::call_track_post(snes, stack, pre);
                }
                if let (Some(log), Some(pre)) = (code_log.as_mut(), code_pre) {
                    log.record(snes, pre);
                }
                Self::apply_freezes_on_frame_edge(snes, &freezes, &mut last_frame);
                if let Some(stop) = after(snes) {
                    return (Some(stop), false);
                }
            }
            (None, false)
        }));
        self.call_stack = cstack;
        if let Some(t) = trace {
            self.trace = t;
        }
        if let Some(mut log) = code_log {
            if let Some(snes) = self.snes.as_mut() {
                log.collect_spc(snes);
            }
            self.code_log = log;
        }
        self.stack_low = stack_low;
        self.instructions_executed += executed;
        self.fold_profile_frames();
        match result {
            Ok((stop, interrupted)) => Ok(RunCore {
                steps: executed,
                stop,
                interrupted,
            }),
            Err(payload) => Err(ApiError::Panic(panic_message(&payload))),
        }
    }

    /// Run instructions until the PPU completes one frame (i.e.
    /// `frame_count` advances). Returns the number of instructions
    /// executed. Bounded by `max_steps` as a safety belt.
    pub fn step_until_frame(&mut self, max_steps: u64) -> Result<u64, ApiError> {
        self.step_until_frame_interruptible(max_steps, &std::sync::atomic::AtomicBool::new(false))
    }

    /// [`Self::step_until_frame`] that an external `interrupt` flag can end
    /// early (the MCP `pause`), like [`Self::step_interruptible`].
    pub fn step_until_frame_interruptible(
        &mut self,
        max_steps: u64,
        interrupt: &std::sync::atomic::AtomicBool,
    ) -> Result<u64, ApiError> {
        let start_frame = self.snes.as_ref().ok_or(ApiError::NoRom)?.frame_count;
        let run = self.run_core_with(
            false,
            max_steps,
            Some(interrupt),
            |snes, _| (snes.frame_count != start_frame).then_some(()),
            |_| None,
        )?;
        if self
            .snes
            .as_ref()
            .is_some_and(|s| s.frame_count != start_frame)
        {
            self.present_completed_frame();
        }
        Ok(run.steps)
    }

    /// Show the frame that just completed, whole. A step that ends past
    /// the frame wrap — a DMA spanning the boundary runs its whole length
    /// in one step — leaves the buffers holding the next frame's first
    /// rows over the old frame's last ones, a picture no screen showed.
    /// The picture readers return the completed one instead (the frame
    /// runs [`Self::step_until_frame`], [`Self::run_to_pc_or_frame`] and
    /// the input-script runs end with it), until the machine runs on and
    /// the beam draws again; the frame in progress is never touched.
    /// Returns whether the picture had been drawn over.
    pub fn present_completed_frame(&mut self) -> bool {
        self.snes
            .as_mut()
            .is_some_and(|snes| snes.ppu.present_completed_frame())
    }

    /// Probe CPU liveness from the current state: step up to `max_steps`
    /// instructions (stopping early if the CPU halts), recording how many
    /// **distinct** program addresses (`PB:PC`) were executed. A live game
    /// touches hundreds–thousands of addresses; a hung game spins over a
    /// handful — so a tiny `distinct_pcs` is the signal a frozen game is in
    /// an infinite loop (vs. STP, which `cpu_state().stopped` already
    /// reports). Mutates state (advances the CPU); a diagnostic, not part of
    /// normal stepping. Panic-safe (a crashing ROM returns `Err`).
    pub fn loop_probe(&mut self, max_steps: u64) -> Result<LoopProbe, ApiError> {
        let mut seen = std::collections::HashSet::new();
        let run = self.run_core(
            max_steps,
            None,
            |snes, _| {
                seen.insert((u32::from(snes.cpu.pb) << 16) | u32::from(snes.cpu.pc));
                None::<()>
            },
            |_| None,
        )?;
        Ok(LoopProbe {
            distinct_pcs: seen.len(),
            executed: run.steps,
        })
    }

    /// Let instruction-bounded runs (`step`, `run_until_break`…) go on
    /// through an `STP` rather than end on it. Off by default: a script
    /// counting instructions wants the stop. Frame-bounded runs
    /// ([`Self::step_until_frame`]) always go on.
    pub const fn set_run_through_stp(&mut self, on: bool) {
        self.run_through_stp = on;
    }

    /// Take a JSON-serialisable snapshot of the entire observable
    /// emulator state.
    pub fn state(&mut self) -> EmulatorState {
        let stack_low = self.stack_low.clone().map(|mut l| {
            l.symbol = self.symbol_for_addr(l.pc);
            l
        });
        let cpu = self
            .snes
            .as_ref()
            .map_or_else(default_cpu_state, |s| CpuState {
                a: s.cpu.a,
                x: s.cpu.x,
                y: s.cpu.y,
                sp: s.cpu.sp,
                pc: s.cpu.pc,
                pb: s.cpu.pb,
                db: s.cpu.db,
                dp: s.cpu.dp,
                p: s.cpu.p.bits(),
                e: s.cpu.e,
                stopped: s.cpu.stopped,
                waiting: s.cpu.waiting,
                sp_min: stack_low,
            });
        let ppu = self.snes.as_ref().map_or_else(default_ppu_state, |s| {
            let mut vram_nz = 0;
            for off in 0..0x10000u32 {
                if s.ppu.vram.peek(off as u16) != 0 {
                    vram_nz += 1;
                }
            }
            let mut cgram_nz = 0;
            for idx in 0..256u16 {
                if s.ppu.cgram.color(idx as u8) != 0 {
                    cgram_nz += 1;
                }
            }
            let mut oam_nz = 0;
            for off in 0..0x220u16 {
                if s.ppu.oam.peek(off) != 0 {
                    oam_nz += 1;
                }
            }
            // First 16 sprites = 64 bytes of low table + 4 bytes
            // of high table.
            let oam_low_excerpt: Vec<u8> = (0..64u16).map(|i| s.ppu.oam.peek(i)).collect();
            let oam_high_excerpt: Vec<u8> = (0..4u16).map(|i| s.ppu.oam.peek(0x200 + i)).collect();
            let cgram: Vec<u16> = (0..256u16).map(|i| s.ppu.cgram.color(i as u8)).collect();
            let oam_full: Vec<u8> = (0..0x220u16).map(|i| s.ppu.oam.peek(i)).collect();
            let bgs = std::array::from_fn(|i| BgInfo {
                tilemap_addr_words: s.ppu.bg[i].tilemap_addr_words,
                char_addr_words: s.ppu.bg[i].char_addr_words,
                h_scroll: s.ppu.bg[i].h_scroll,
                v_scroll: s.ppu.bg[i].v_scroll,
                tilemap_size: s.ppu.bg[i].tilemap_size,
            });
            PpuState {
                rendering: !s.ppu.skip_pixels,
                inidisp: s.ppu.inidisp,
                bgmode: s.ppu.bgmode,
                vram_addr_words: s.ppu.vram.address,
                inidisp_write_count: s.ppu.inidisp_write_count,
                backdrop: s.ppu.cgram.color(0),
                obsel: s.ppu.obsel,
                vram_non_zero: vram_nz,
                cgram_non_zero: cgram_nz,
                oam_non_zero: oam_nz,
                oam_low_excerpt,
                oam_high_excerpt,
                tm: s.ppu.tm,
                ts: s.ppu.ts,
                tmw: s.ppu.tmw,
                tsw: s.ppu.tsw,
                cgwsel: s.ppu.cgwsel,
                cgadsub: s.ppu.cgadsub,
                coldata_r: s.ppu.coldata_r,
                coldata_g: s.ppu.coldata_g,
                coldata_b: s.ppu.coldata_b,
                setini: s.ppu.setini,
                w12sel: s.ppu.w12sel,
                w34sel: s.ppu.w34sel,
                wobjsel: s.ppu.wobjsel,
                wbglog: s.ppu.wbglog,
                wobjlog: s.ppu.wobjlog,
                windows: [s.ppu.wh0, s.ppu.wh1, s.ppu.wh2, s.ppu.wh3],
                bgs,
                cgram,
                oam_full,
                mosaic: s.ppu.mosaic,
                m7sel: s.ppu.m7sel,
                m7a: s.ppu.m7a,
                m7b: s.ppu.m7b,
                m7c: s.ppu.m7c,
                m7d: s.ppu.m7d,
                m7x: s.ppu.m7x,
                m7y: s.ppu.m7y,
                m7_hofs: s.ppu.m7_hofs,
                m7_vofs: s.ppu.m7_vofs,
                mpy: s.ppu.mpy_result,
                stat77: s.ppu.stat77,
                stat78: s.ppu.stat78,
                ophct: s.ppu.ophct,
                opvct: s.ppu.opvct,
            }
        });
        let cpu_regs = self
            .snes
            .as_ref()
            .map_or_else(default_cpu_regs_state, |s| CpuRegsState {
                nmitimen: s.cpu_regs.nmitimen,
                hvbjoy: s.cpu_regs.hvbjoy_now(),
                nmi_flag: s.cpu_regs.nmi_flag,
                irq_flag: s.cpu_regs.irq_flag,
                wrio: s.cpu_regs.wrio,
                wrmpya: s.cpu_regs.wrmpya,
                wrmpyb: s.cpu_regs.wrmpyb,
                wrdiv: s.cpu_regs.wrdiv,
                wrdvdd: s.cpu_regs.wrdvdd,
                htime: s.cpu_regs.htime,
                vtime: s.cpu_regs.vtime,
                rdmpy: s.cpu_regs.rdmpy,
                rddiv: s.cpu_regs.rddiv,
                joy1: s.cpu_regs.joypad1_latched,
                joy2: s.cpu_regs.joypad2_latched,
                memsel: u8::from(s.fast_rom),
            });
        let dma = self
            .snes
            .as_ref()
            .map_or_else(default_dma_state, |s| DmaState {
                channels: std::array::from_fn(|i| {
                    let c = &s.dma.channels[i];
                    DmaChannelState {
                        params: c.dmap,
                        bbad: c.bbad,
                        a_addr: c.a_addr,
                        a_bank: c.a_bank,
                        das: c.das,
                        dasb: c.dasb,
                        a2a: c.a2a,
                        ntlr: c.ntlr,
                    }
                }),
                mdmaen: s.dma.mdmaen,
                hdmaen: s.dma.hdmaen,
            });
        let scheduler = self
            .snes
            .as_ref()
            .map_or_else(default_scheduler_state, |s| SchedulerState {
                ppu_line: s.ppu_line,
                mcycles_in_line: s.mcycles_in_line,
                frame_count: s.frame_count,
                nmis_serviced: s.nmis_serviced,
                last_nmi_frame: s.last_nmi_frame,
            });
        let apu = self
            .snes
            .as_ref()
            .map_or_else(default_apu_state, |s| ApuState {
                spc_pc: s.apu_real.cpu.pc,
                spc_stopped: s.apu_real.cpu.stopped,
                past_iplrom: s.apu_real.past_iplrom,
                to_cpu_ports: s.apu_real.to_cpu_ports,
                to_spc_ports: s.apu_real.to_spc_ports,
                mvol_l: s.apu_real.dsp.registers[0x0C] as i8,
                mvol_r: s.apu_real.dsp.registers[0x1C] as i8,
                kon: s.apu_real.dsp.registers[0x4C],
                endx: s.apu_real.dsp.registers[0x7C],
                active_voices: s
                    .apu_real
                    .dsp
                    .voices
                    .iter()
                    .filter(|v| {
                        v.envelope_mode != luna_apu::dsp::EnvelopeMode::Release || v.envelope != 0
                    })
                    .count() as u8,
                audio_queue_len: s.apu_real.audio_queue.len(),
                last_audio_sample: s.apu_real.audio_sample(),
                dsp_regs: s.apu_real.dsp.registers.to_vec(),
                dir_excerpt: {
                    let base = (s.apu_real.dsp.registers[0x5D] as usize) << 8;
                    let mut v = Vec::with_capacity(64);
                    for i in 0..64 {
                        v.push(s.apu_real.aram[(base + i) & 0xFFFF]);
                    }
                    v
                },
                voice_active: std::array::from_fn(|i| {
                    let v = &s.apu_real.dsp.voices[i];
                    v.envelope_mode != luna_apu::dsp::EnvelopeMode::Release || v.envelope != 0
                }),
                voice_phase: std::array::from_fn(|i| {
                    format!("{:?}", s.apu_real.dsp.voices[i].envelope_mode)
                }),
                voice_envelope: std::array::from_fn(|i| s.apu_real.dsp.voices[i].envelope),
                voice_block_addr: std::array::from_fn(|i| s.apu_real.dsp.voices[i].brr_address),
                voice_brr_dump: (0..8)
                    .map(|v| {
                        let base = s.apu_real.dsp.voices[v].brr_address as usize;
                        (0..36)
                            .map(|i| s.apu_real.aram[(base + i) & 0xFFFF])
                            .collect()
                    })
                    .collect(),
                voice_brr_history: (0..8)
                    .map(|v| s.apu_real.dsp.voices[v].buffer.to_vec())
                    .collect(),
                voice_pitch_acc: std::array::from_fn(|i| s.apu_real.dsp.voices[i].gaussian_offset),
                dsp: {
                    let r = &s.apu_real.dsp.registers;
                    // Per-voice register block is $x0-$x9 with x = voice.
                    let vreg = |v: usize, lo: usize| r[(v << 4) | lo];
                    DspState {
                        voices: (0..8)
                            .map(|i| {
                                let live = &s.apu_real.dsp.voices[i];
                                DspVoiceState {
                                    index: i as u8,
                                    keyed_on: live.envelope_mode
                                        != luna_apu::dsp::EnvelopeMode::Release
                                        || live.envelope != 0,
                                    vol_l: vreg(i, 0x0) as i8,
                                    vol_r: vreg(i, 0x1) as i8,
                                    pitch: (u16::from(vreg(i, 0x2))
                                        | (u16::from(vreg(i, 0x3)) << 8))
                                        & 0x3FFF,
                                    srcn: vreg(i, 0x4),
                                    adsr1: vreg(i, 0x5),
                                    adsr2: vreg(i, 0x6),
                                    gain: vreg(i, 0x7),
                                    envx: vreg(i, 0x8),
                                    outx: vreg(i, 0x9) as i8,
                                    envelope: live.envelope,
                                    envelope_phase: format!("{:?}", live.envelope_mode),
                                    brr_addr: live.brr_address,
                                    pitch_acc: live.gaussian_offset,
                                }
                            })
                            .collect(),
                        mvol_l: r[0x0C] as i8,
                        mvol_r: r[0x1C] as i8,
                        evol_l: r[0x2C] as i8,
                        evol_r: r[0x3C] as i8,
                        efb: r[0x0D] as i8,
                        kon: r[0x4C],
                        koff: r[0x5C],
                        flg: r[0x6C],
                        endx: r[0x7C],
                        pmon: r[0x2D],
                        non: r[0x3D],
                        eon: r[0x4D],
                        dir: r[0x5D],
                        esa: r[0x6D],
                        edl: r[0x7D],
                    }
                },
            });
        let stats = {
            let acc = self.snes.as_ref().map(|s| &s.mclk_acc);
            Stats {
                instructions_executed: self.instructions_executed,
                instructions_active: self
                    .instructions_executed
                    .saturating_sub(acc.map_or(0, |a| a.steps_idle)),
                total_mclk: self.snes.as_ref().map_or(0, |s| s.total_mclk),
                mclk: acc.map_or_else(MclkBuckets::default, |a| MclkBuckets::from(&a.cumulative)),
                last_frame: acc
                    .map_or_else(MclkBuckets::default, |a| MclkBuckets::from(&a.last_frame)),
            }
        };
        let sa1 = self
            .snes
            .as_ref()
            .and_then(|s| {
                s.mapper
                    .sa1_snapshot()
                    .map(|snap| (snap, s.mapper.sa1_stats()))
            })
            .map(|(snap, stats)| Sa1State {
                pc: snap.pc,
                pb: snap.pb,
                p: snap.p,
                running: snap.running,
                instructions_executed: stats.map_or(0, |st| st.instructions),
            });
        let gsu = self
            .snes
            .as_ref()
            .and_then(|s| s.mapper.superfx_snapshot())
            .map(|g| GsuState {
                present: true,
                version: g.vcr,
                running: g.running,
                r: g.r,
                sfr: g.sfr,
                pbr: g.pbr,
                rombr: g.rombr,
                rambr: g.rambr,
                cbr: g.cbr,
                scbr: g.scbr,
                scmr: g.scmr,
                scmr_ron: g.scmr_ron,
                scmr_ran: g.scmr_ran,
                scmr_ht: g.scmr_ht,
                scmr_md: g.scmr_md,
                colr: g.colr,
                por: g.por,
                bramr: g.bramr,
                cfgr: g.cfgr,
                clsr: g.clsr,
                instructions_executed: g.instructions_executed,
                bus_violations: g.bus_violations,
                bus_vector_fetches: g.bus_vector_fetches,
                ms0_at_21mhz: g.ms0_at_21mhz,
            });
        let dsp1_instructions = self
            .snes
            .as_ref()
            .and_then(|s| s.mapper.dsp1_instructions())
            .unwrap_or(0);
        let dsp1 = self
            .snes
            .as_ref()
            .and_then(|s| s.mapper.dsp1_snapshot())
            .map(|snap| Dsp1State {
                pc: snap.pc,
                sr: snap.sr,
                a: snap.a,
                b: snap.b,
                dr: snap.dr,
                rqm: snap.rqm,
                instructions_executed: dsp1_instructions,
            });
        EmulatorState {
            rom: self.rom_info.clone(),
            cpu,
            ppu,
            cpu_regs,
            scheduler,
            apu,
            stats,
            sa1,
            gsu,
            dma,
            dsp1,
            call_stack: self.call_stack.as_ref().map(|_| self.call_stack()),
        }
    }

    /// Render the current PPU framebuffer (the composited picture, 256 wide
    /// and 224 rows, or 239 in overscan) as a PNG-encoded byte vector.
    ///
    /// Default path (`force_display=false`) is zero-cost — it copies
    /// the persistent framebuffer that the scheduler has been
    /// populating one scanline at a time (gap G6 Phase 1). The
    /// force-display debug path still re-renders the whole frame
    /// via `render_frame_with` with `bypass_forced_blank: true`.
    pub fn render_frame_png(&self, force_display: bool) -> Result<Vec<u8>, ApiError> {
        self.require_picture()?;
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let height = snes.ppu.frame_height();
        let mut buf = Vec::with_capacity(FRAME_W * height * 3);
        if force_display {
            // Debug-only path: rebuild the frame with forced-blank
            // bypass so the user can see VRAM contents even when the
            // game is keeping the screen blanked.
            let opts = luna_ppu::RenderOptions {
                bypass_forced_blank: true,
            };
            let frame = luna_ppu::render_frame_with(&snes.ppu, opts);
            for px in frame {
                buf.extend_from_slice(&px);
            }
        } else {
            for px in snes.ppu.framebuffer() {
                buf.extend_from_slice(px);
            }
        }
        let img =
            image::RgbImage::from_raw(FRAME_W as u32, height as u32, buf).expect("size matches");
        let mut out = Vec::with_capacity(FRAME_W * height);
        let dyn_image: image::DynamicImage = img.into();
        dyn_image.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)?;
        Ok(out)
    }

    /// Render a single BG layer (`bg_idx` 0..=3) in isolation as a
    /// PNG-encoded byte vector — the `luna run --bg N` debug path.
    /// `force_display` bypasses INIDISP forced-blank.
    pub fn render_frame_bg_png(
        &self,
        bg_idx: usize,
        force_display: bool,
    ) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let opts = luna_ppu::RenderOptions {
            bypass_forced_blank: force_display,
        };
        let height = snes.ppu.frame_height();
        let mut buf = Vec::with_capacity(FRAME_W * height * 3);
        for px in luna_ppu::render_frame_bg_with(&snes.ppu, bg_idx, opts) {
            buf.extend_from_slice(&px);
        }
        let img =
            image::RgbImage::from_raw(FRAME_W as u32, height as u32, buf).expect("size matches");
        let mut out = Vec::with_capacity(FRAME_W * height);
        let dyn_image: image::DynamicImage = img.into();
        dyn_image.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)?;
        Ok(out)
    }

    /// Peek `count` bytes starting at the current CPU program counter
    /// (`PB:PC`), through the CPU bus view. Diagnostic (needs `&mut` for
    /// the bus). Wraps the core's `peek_pc_bytes`.
    pub fn peek_pc_bytes(&mut self, count: usize) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.peek_pc_bytes(count))
    }

    /// Decode all 128 OAM sprites (size, flips, and high-table bits
    /// resolved). Diagnostic surface so front-ends needn't import
    /// `luna-ppu`'s renderer to list sprites.
    pub fn decode_sprites(&self) -> Result<Vec<SpriteInfo>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(luna_ppu::decode_all_sprites(&snes.ppu)
            .iter()
            .enumerate()
            .map(|(index, s)| SpriteInfo {
                index,
                x: s.x,
                y: s.y,
                tile: s.tile,
                palette: s.palette,
                priority: s.priority,
                h_flip: s.h_flip,
                v_flip: s.v_flip,
                w: s.w,
                h: s.h,
            })
            .collect())
    }

    /// Render the current PPU framebuffer as raw **RGBA** bytes
    /// (`256 × frame_height × 4`, row-major, alpha forced to `0xFF`) — the
    /// uncompressed form a GUI uploads straight to a texture, sharing the
    /// exact render path as [`Emulator::render_frame_png`] so the CLI and
    /// GUI cannot disagree on pixels. `force_display` bypasses INIDISP
    /// forced-blank (debug: see VRAM even while the game blanks).
    pub fn render_frame_rgba(&self, force_display: bool) -> Result<Vec<u8>, ApiError> {
        self.require_picture()?;
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let mut out = Vec::with_capacity(FRAME_W * snes.ppu.frame_height() * 4);
        let mut push_rgb = |px: &[u8; 3]| {
            out.extend_from_slice(px);
            out.push(0xFF);
        };
        if force_display {
            let opts = luna_ppu::RenderOptions {
                bypass_forced_blank: true,
            };
            for px in luna_ppu::render_frame_with(&snes.ppu, opts) {
                push_rgb(&px);
            }
        } else {
            for px in snes.ppu.framebuffer() {
                push_rgb(px);
            }
        }
        Ok(out)
    }

    /// The picture as a screen shows it, Mesen2's way: 256 columns, or —
    /// when a row of it was drawn in hi-res, pseudo-512 or interlace and
    /// the native capture is on ([`Self::set_native_capture`]) — the whole
    /// frame at 512 × twice the rows, so hi-res text keeps both halves of
    /// each dot instead of their average. Raw RGBA, alpha `0xFF`.
    pub fn render_display_rgba(&self) -> Result<DisplayFrame, ApiError> {
        self.require_picture()?;
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let (width, height, px) = if snes.ppu.native_frame_is_wide() {
            (
                FRAME_W * 2,
                snes.ppu.native_frame_height(),
                snes.ppu.native_framebuffer(),
            )
        } else {
            (FRAME_W, snes.ppu.frame_height(), snes.ppu.framebuffer())
        };
        let mut rgba = Vec::with_capacity(width * height * 4);
        for p in px {
            rgba.extend_from_slice(p);
            rgba.push(0xFF);
        }
        Ok(DisplayFrame {
            width,
            height,
            rgba,
        })
    }

    /// Cheap 65C816 register snapshot for a debugger panel — reads the
    /// main CPU directly, without building (and cloning) a full
    /// [`Emulator::state`] every frame. Same data as
    /// [`EmulatorState::cpu`].
    pub fn cpu_state(&self) -> Result<CpuState, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let c = &snes.cpu;
        Ok(CpuState {
            a: c.a,
            x: c.x,
            y: c.y,
            sp: c.sp,
            pc: c.pc,
            pb: c.pb,
            db: c.db,
            dp: c.dp,
            p: c.p.bits(),
            e: c.e,
            stopped: c.stopped,
            waiting: c.waiting,
            sp_min: self.stack_low.clone().map(|mut l| {
                l.symbol = self.symbol_for_addr(l.pc);
                l
            }),
        })
    }

    /// Cheap SPC700 register snapshot for a debugger panel — reads the
    /// audio CPU directly, without building a full [`Emulator::state`]
    /// (which clones the whole DSP register file + BRR excerpts). The
    /// APU-core analogue of reading [`EmulatorState::cpu`].
    pub fn spc700_state(&self) -> Result<Spc700State, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let c = &snes.apu_real.cpu;
        Ok(Spc700State {
            a: c.a,
            x: c.x,
            y: c.y,
            sp: c.sp,
            pc: c.pc,
            psw: c.psw.0,
            stopped: c.stopped,
            sleeping: c.sleeping,
        })
    }

    /// Disassemble `count` SPC700 instructions starting at `start`.
    /// Instruction bytes are read from raw ARAM (side-effect-free — never
    /// touches the SPC I/O ports / timers), and the line at the live SPC
    /// program counter is flagged `is_pc`. For a disassembly panel.
    pub fn disassemble_spc(&self, start: u16, count: u16) -> Result<Vec<DisasmLine>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let aram = &snes.apu_real.aram;
        let read = |a: u16| aram[usize::from(a)];
        let pc = snes.apu_real.cpu.pc;
        let mut addr = start;
        let mut out = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let insn = luna_cpu_spc700::disassemble(read, addr);
            let bytes = (0..u16::from(insn.length))
                .map(|i| read(addr.wrapping_add(i)))
                .collect();
            let (label, comment) = self.line_label(MemoryKind::SpcMemory, u32::from(addr));
            out.push(DisasmLine {
                addr: u32::from(addr),
                bytes,
                text: insn.text,
                is_pc: addr == pc,
                // Annotated from the ARAM symbol space (issue #179) — CPU
                // .sym labels never claim ARAM addresses.
                symbol: self.symbols.as_ref().and_then(|t| t.nearest_spc(addr)),
                label,
                comment,
            });
            addr = addr.wrapping_add(u16::from(insn.length));
        }
        Ok(out)
    }

    /// Disassemble `count` 65C816 instructions starting at the 24-bit address
    /// `start`, with effective accumulator/index widths `m8`/`x8`. Bytes are
    /// read side-effect-free through `peek_memory`; the line at the live
    /// `PB:PC` is flagged `is_pc`. Tracks `REP`/`SEP` forward so immediate
    /// widths stay correct across a width change inside the window. For a
    /// CPU disassembly panel.
    pub fn disassemble_cpu(
        &mut self,
        start: u32,
        count: u16,
        m8: bool,
        x8: bool,
    ) -> Result<Vec<DisasmLine>, ApiError> {
        let pc_full = {
            let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
            (u32::from(snes.cpu.pb) << 16) | u32::from(snes.cpu.pc)
        };
        let bank = (start >> 16) as u8;
        let start_off = start as u16;
        // One side-effect-free peek of the whole window (instructions are
        // ≤4 bytes, so over-read a little to cover the last one).
        let span = u16::try_from(usize::from(count) * 4 + 3).unwrap_or(u16::MAX);
        let buf = self.peek_memory(bank, start_off, span)?;
        let read = |o: u16| {
            buf.get(usize::from(o.wrapping_sub(start_off)))
                .copied()
                .unwrap_or(0)
        };

        let (mut m8, mut x8) = (m8, x8);
        let mut off = start_off;
        let mut out = Vec::with_capacity(usize::from(count));
        for _ in 0..count {
            let insn = luna_cpu_65c816::disassemble(read, off, m8, x8);
            let bytes = (0..u16::from(insn.length))
                .map(|i| read(off.wrapping_add(i)))
                .collect();
            let addr_full = (u32::from(bank) << 16) | u32::from(off);
            let (label, comment) = self.line_label(MemoryKind::SnesMemory, addr_full);
            out.push(DisasmLine {
                addr: addr_full,
                bytes,
                text: insn.text,
                is_pc: addr_full == pc_full,
                symbol: self.symbols.as_ref().and_then(|t| t.nearest(addr_full)),
                label,
                comment,
            });
            // Track REP/SEP so later lines use the right immediate widths.
            match read(off) {
                0xC2 => {
                    let v = read(off.wrapping_add(1));
                    if v & 0x20 != 0 {
                        m8 = false;
                    }
                    if v & 0x10 != 0 {
                        x8 = false;
                    }
                }
                0xE2 => {
                    let v = read(off.wrapping_add(1));
                    if v & 0x20 != 0 {
                        m8 = true;
                    }
                    if v & 0x10 != 0 {
                        x8 = true;
                    }
                }
                _ => {}
            }
            off = off.wrapping_add(u16::from(insn.length));
        }
        Ok(out)
    }

    /// The emulated PPU frame counter — cheap, for a GUI's frame-boundary
    /// detection without a full [`Emulator::state`] snapshot.
    pub fn frame_count(&self) -> Result<u64, ApiError> {
        Ok(self.snes.as_ref().ok_or(ApiError::NoRom)?.frame_count)
    }

    /// Whether the screen is in INIDISP forced-blank (bit 7) right now —
    /// cheap accessor so a GUI can hold the last non-blank frame without
    /// snapshotting full state. The forced-blank *render* policy itself
    /// lives in [`Emulator::render_frame_rgba`]; this only reports it.
    pub fn forced_blank(&self) -> Result<bool, ApiError> {
        Ok(self.snes.as_ref().ok_or(ApiError::NoRom)?.ppu.inidisp & 0x80 != 0)
    }

    /// Whether the just-completed frame scanned out any visible (non-
    /// forced-blank) content. Unlike [`Emulator::forced_blank`] — the
    /// *instantaneous* INIDISP bit, which a Super FX title re-asserts
    /// every `VBlank` to prep its next double-buffer — this is a per-frame
    /// latch describing the frame whose framebuffer is now complete. A
    /// front-end should gate "publish this frame vs hold the last good
    /// one" on this, so frames that displayed content during active
    /// scanout but re-blanked at the boundary aren't dropped (the Star Fox
    /// "blink": its framebuffer is correct every frame, yet the
    /// instantaneous flag reads blank ~14 frames in 15).
    pub fn frame_showed_content(&self) -> Result<bool, ApiError> {
        Ok(self
            .snes
            .as_ref()
            .ok_or(ApiError::NoRom)?
            .ppu
            .frame_visible_content)
    }

    /// Cheap, exact hash of the current **displayed** framebuffer (the same
    /// `256 × 224` RGB pixels [`Emulator::render_frame_rgba`] emits with
    /// `force_display = false`). Comparing this across frames detects a
    /// wholly static screen *exactly and every frame* — both cheaper than
    /// re-rendering to RGBA and hashing (no conversion, no allocation) and
    /// more reliable than sampling every Nth frame, which can stride over a
    /// brief change. A hash that never moves across a run is a frozen
    /// display (vs. [`Emulator::frame_showed_content`], which reports
    /// forced-blank); the two together separate "rendering nothing" from
    /// "rendering the same thing forever".
    pub fn framebuffer_hash(&self) -> Result<u64, ApiError> {
        self.require_picture()?;
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(fnv1a_64(snes.ppu.framebuffer().as_flattened()))
    }

    /// Hash of the **displayed** RGBA frame ([`Self::render_frame_rgba`] at the
    /// given `force_display`) — the `fbhash` visual-regression key.
    ///
    /// **fbhash v2** (v1.21.0): FNV-1a 64 over the raw RGBA bytes, the same
    /// pinned function as `rom_hash`. v1 used `std`'s `DefaultHasher`, whose
    /// algorithm the standard library does not promise to keep across
    /// toolchain versions — while the guide told users to commit these
    /// values in `luna test` manifests. The pinned function is stable across
    /// toolchains and architectures by construction; `luna test --update`
    /// migrates a manifest's baselines. Hashes exactly the pixels a
    /// `--screenshot` at the same `force_display` would write, **before**
    /// PNG encoding, so the encoder's build-to-build variability never
    /// enters the key.
    pub fn frame_hash(&self, force_display: bool) -> Result<u64, ApiError> {
        let rgba = self.render_frame_rgba(force_display)?;
        Ok(fnv1a_64(&rgba))
    }

    /// Turn the computation of the picture on or off (on by default).
    ///
    /// Off, the emulated machine runs exactly as before — registers,
    /// VRAM / OAM / CGRAM, sprite evaluation and its `$213E` flags, every
    /// cycle — but no pixel is composed, which is over half the work of a
    /// run. Every call that reads the picture then returns an error
    /// instead of a stale frame: [`Self::render_frame_png`],
    /// [`Self::render_frame_rgba`], [`Self::framebuffer_hash`] and their
    /// native variants. Turn it back on and let a frame elapse to read
    /// one again.
    pub fn set_rendering(&mut self, on: bool) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.ppu.skip_pixels = !on;
        Ok(())
    }

    /// The error a picture reader returns while rendering is off.
    fn require_picture(&self) -> Result<(), ApiError> {
        match &self.snes {
            Some(snes) if snes.ppu.skip_pixels => Err(ApiError::BadArg(
                "the picture is not computed: rendering is off (set_rendering / --no-render)"
                    .into(),
            )),
            _ => Ok(()),
        }
    }

    /// Enable / disable the **native 512×448 capture** (issue #115).
    ///
    /// The PPU genuinely computes 512 horizontal samples in the hi-res modes
    /// (5/6 and pseudo-512) and two interlace fields per line — then collapses
    /// both by averaging into the 256×224 framebuffer every front-end shows.
    /// With capture on, the un-collapsed pixels are also kept, per scanline
    /// (so mid-frame register changes and HDMA effects are honoured exactly
    /// like the displayed frame): the sub/main subpixel pair side by side
    /// (lores dots duplicated), the two fields on rows `2y` / `2y+1`
    /// (duplicated when not interlaced). Off by default — it costs render
    /// time. Enable it, run at least one full frame, then read
    /// [`Self::render_frame_png_native`] / [`Self::frame_hash_native`].
    pub fn set_native_capture(&mut self, on: bool) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.ppu.set_native_capture(on);
        Ok(())
    }

    /// The native 512×448 frame as PNG bytes — see
    /// [`Self::set_native_capture`]. Errors if capture is not enabled.
    pub fn render_frame_png_native(&self) -> Result<Vec<u8>, ApiError> {
        self.require_picture()?;
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        if snes.ppu.native_framebuffer.is_empty() {
            return Err(ApiError::BadArg(
                "native capture is not enabled (set_native_capture / --native-res)".into(),
            ));
        }
        let (w, h) = (FRAME_W * 2, snes.ppu.native_frame_height());
        let mut buf = Vec::with_capacity(w * h * 3);
        for px in snes.ppu.native_framebuffer() {
            buf.extend_from_slice(px);
        }
        let img = image::RgbImage::from_raw(w as u32, h as u32, buf)
            .ok_or_else(|| ApiError::Io(std::io::Error::other("native frame size mismatch")))?;
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|e| ApiError::Io(std::io::Error::other(e.to_string())))?;
        Ok(png)
    }

    /// Hash of the native 512×448 frame — the exact-resolution regression key
    /// issue #115 asks for. Same construction as [`Self::frame_hash`]
    /// (fbhash v2: FNV-1a 64 over the raw RGB bytes). Errors if capture is
    /// not enabled.
    pub fn frame_hash_native(&self) -> Result<u64, ApiError> {
        self.require_picture()?;
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        if snes.ppu.native_framebuffer.is_empty() {
            return Err(ApiError::BadArg(
                "native capture is not enabled (set_native_capture / --native-res)".into(),
            ));
        }
        Ok(fnv1a_64(snes.ppu.native_framebuffer().as_flattened()))
    }

    /// The native capture as raw **RGB** bytes, row-major, 512 pixels wide
    /// and twice [`Self::frame_height`] rows — what
    /// [`Self::render_frame_png_native`] encodes. Errors if capture is not
    /// enabled.
    pub fn render_frame_rgb_native(&self) -> Result<Vec<u8>, ApiError> {
        self.require_picture()?;
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        if snes.ppu.native_framebuffer.is_empty() {
            return Err(ApiError::BadArg(
                "native capture is not enabled (set_native_capture / --native-res)".into(),
            ));
        }
        Ok(snes.ppu.native_framebuffer().as_flattened().to_vec())
    }

    /// Keep each layer alone while the picture is composed (`luna state
    /// --layer-shots`): from the next rendered scanline on, the compositor
    /// also records, per layer, the colour it puts on a screen (before
    /// colour math, master brightness applied) wherever it reaches the main
    /// or the sub screen — TM / TS and their windows applied — at the same
    /// instant as the picture, mid-frame changes and HDMA included. Run at
    /// least one full frame, then read [`Self::render_layer_png`] /
    /// [`Self::layer_overlaps`].
    pub fn set_layer_capture(&mut self, on: bool) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.ppu.set_layer_capture(on);
        Ok(())
    }

    /// The pixels of `layer` in the current frame (`None` = transparent).
    fn layer_pixels(&self, layer: Layer) -> Result<&[Option<luna_ppu::LayerPixel>], ApiError> {
        self.require_picture()?;
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let px = snes.ppu.layer_frame(layer as usize);
        if px.is_empty() {
            return Err(ApiError::BadArg(
                "layer capture is not enabled (set_layer_capture / --layer-shots)".into(),
            ));
        }
        Ok(px)
    }

    /// One layer of the current frame as an RGBA PNG, transparent where
    /// the layer shows nothing — see [`Self::set_layer_capture`].
    pub fn render_layer_png(&self, layer: Layer) -> Result<Vec<u8>, ApiError> {
        let px = self.layer_pixels(layer)?;
        let h = px.len() / FRAME_W;
        let buf: Vec<u8> = px
            .iter()
            .flat_map(|p| match p {
                Some(p) => [p.rgb[0], p.rgb[1], p.rgb[2], 0xFF],
                None => [0, 0, 0, 0],
            })
            .collect();
        let img = image::RgbaImage::from_raw(FRAME_W as u32, h as u32, buf)
            .ok_or_else(|| ApiError::Io(std::io::Error::other("layer frame size mismatch")))?;
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|e| ApiError::Io(std::io::Error::other(e.to_string())))?;
        Ok(png)
    }

    /// Where two of `layers` both show a pixel in the current frame: one
    /// entry per pair that overlaps, with the pixel count, the box around
    /// them, which of the two is in front, and each patch of touching
    /// pixels on its own.
    pub fn layer_overlaps(&self, layers: &[Layer]) -> Result<Vec<LayerOverlap>, ApiError> {
        let mut out = Vec::new();
        for (i, &a) in layers.iter().enumerate() {
            for &b in &layers[i + 1..] {
                let (pa, pb) = (self.layer_pixels(a)?, self.layer_pixels(b)?);
                let front: Vec<Option<bool>> = pa
                    .iter()
                    .zip(pb)
                    .map(|(p, q)| Some(p.as_ref()?.depth < q.as_ref()?.depth))
                    .collect();
                let regions = overlap_regions(&front);
                if regions.is_empty() {
                    continue;
                }
                out.push(LayerOverlap {
                    a,
                    b,
                    pixels: regions.iter().map(|r| r.pixels).sum(),
                    x0: regions.iter().map(|r| r.x0).min().unwrap_or(0),
                    y0: regions.iter().map(|r| r.y0).min().unwrap_or(0),
                    x1: regions.iter().map(|r| r.x1).max().unwrap_or(0),
                    y1: regions.iter().map(|r| r.y1).max().unwrap_or(0),
                    a_in_front: regions.iter().map(|r| r.a_in_front).sum(),
                    b_in_front: regions.iter().map(|r| r.b_in_front).sum(),
                    regions,
                });
            }
        }
        Ok(out)
    }

    /// Rows in the displayed frame: 224, or 239 while the game runs in
    /// overscan (SETINI bit 2, latched per frame). The width is always
    /// [`FRAME_W`]; the native capture is twice both.
    pub fn frame_height(&self) -> Result<usize, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(snes.ppu.frame_height())
    }

    /// Serialize the full running-machine state into a portable blob.
    ///
    /// The blob captures the mutable `Snes` state (CPU / PPU / APU / DMA /
    /// scheduler / WRAM) plus the cartridge mapper's mutable state (SRAM,
    /// coprocessor RAM / registers / CPU). It deliberately does **not**
    /// contain the ROM: a state is only ever loadable into an emulator
    /// already running the same ROM (enforced by [`Emulator::load_state`]
    /// via the recorded ROM hash). Errors with [`ApiError::NoRom`] if no
    /// ROM is loaded, or [`ApiError::SaveState`] on an encode failure.
    pub fn save_state(&self) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let core = bincode::serde::encode_to_vec(snes, bincode::config::standard())
            .map_err(|e| ApiError::SaveState(format!("core encode: {e}")))?;
        let mapper = snes.mapper.save_state();
        let bundle = SaveStateBundle {
            version: SAVE_STATE_VERSION,
            rom_hash: self.rom_hash,
            core,
            mapper,
        };
        bincode::serde::encode_to_vec(&bundle, bincode::config::standard())
            .map_err(|e| ApiError::SaveState(format!("bundle encode: {e}")))
    }

    /// Restore a blob produced by [`Emulator::save_state`] into the live
    /// emulator. The ROM must already be loaded and identical to the one
    /// the state was saved from (matched by hash) — this is a rewind of the
    /// running machine, not a ROM swap.
    ///
    /// Errors with [`ApiError::NoRom`] when no ROM is loaded, or
    /// [`ApiError::SaveState`] on a decode failure, a format-version
    /// mismatch, or a ROM-hash mismatch.
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), ApiError> {
        if self.snes.is_none() {
            return Err(ApiError::NoRom);
        }
        let (bundle, _): (SaveStateBundle, usize) =
            bincode::serde::decode_from_slice(data, luna_core::STATE_DECODE_CONFIG)
                .map_err(|e| ApiError::SaveState(format!("bundle decode: {e}")))?;
        if bundle.version != SAVE_STATE_VERSION {
            return Err(ApiError::SaveState(format!(
                "format version mismatch: state is v{}, this build expects v{SAVE_STATE_VERSION}",
                bundle.version
            )));
        }
        if bundle.rom_hash != self.rom_hash {
            return Err(ApiError::SaveState(
                "ROM mismatch: this save state was produced against a different ROM".to_string(),
            ));
        }
        let (mut restored, _): (Snes, usize) =
            bincode::serde::decode_from_slice(&bundle.core, luna_core::STATE_DECODE_CONFIG)
                .map_err(|e| ApiError::SaveState(format!("core decode: {e}")))?;
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        // The renderer indexes these by `line * width + x`: a state whose
        // buffers are not the size this build allocates must not get in.
        let fb = (restored.ppu.framebuffer.len(), snes.ppu.framebuffer.len());
        if fb.0 != fb.1 {
            return Err(ApiError::SaveState(format!(
                "framebuffer is {} pixels in the state, {} in this build",
                fb.0, fb.1
            )));
        }
        let native = restored.ppu.native_framebuffer.len();
        if native != 0 && native != fb.1 * 4 {
            return Err(ApiError::SaveState(format!(
                "native framebuffer is {native} pixels in the state, expected 0 or {}",
                fb.1 * 4
            )));
        }
        // Replay the mapper blob onto the LIVE mapper (it owns the ROM)
        // BEFORE anything else changes, keeping its current state to roll
        // back to: a refused blob must leave the running machine untouched,
        // never half-restored behind an `Ok`.
        let rollback = snes.mapper.save_state();
        if let Err(e) = snes.mapper.load_state(&bundle.mapper) {
            // `rollback` came from this very mapper, so it always loads.
            let _ = snes.mapper.load_state(&rollback);
            return Err(ApiError::SaveState(format!("mapper: {e}")));
        }
        // The deserialized `Snes` has a placeholder mapper (the trait object
        // is `serde(skip)`): move the live, now-restored one into it.
        restored.mapper = std::mem::replace(&mut snes.mapper, luna_core::null_mapper());
        // The access counters are the session's, and go back to zero on a
        // state load (Mesen2).
        restored.access_counters = snes.access_counters.take();
        restored.apu_real.access_counters = snes.apu_real.access_counters.take();
        restored.frozen_writes = snes.frozen_writes.take();
        restored.apu_real.frozen_writes = snes.apu_real.frozen_writes.take();
        restored.clear_access_counters();
        // What the session asked of the picture is not in a state: keep it.
        restored.ppu.skip_pixels = snes.ppu.skip_pixels;
        if snes.ppu.native_capture {
            restored.ppu.set_native_capture(true);
        }
        if !snes.ppu.layer_framebuffer.is_empty() {
            restored.ppu.set_layer_capture(true);
        }
        *snes = restored;
        // What the machine stands on is not what a watching run last
        // reported: it may be a routine's arrival it has never seen.
        self.watch_stood_at = None;
        Ok(())
    }

    /// Number of stereo samples currently waiting in the APU output
    /// queue — cheap, lets an audio-paced GUI drain exactly the host
    /// ring's free space and tell whether the ring (not the queue) was
    /// the limiter, without re-queuing rejected samples.
    pub fn audio_queue_len(&self) -> Result<usize, ApiError> {
        Ok(self
            .snes
            .as_ref()
            .ok_or(ApiError::NoRom)?
            .apu_real
            .audio_queue
            .len())
    }

    /// Turn the per-voice capture on or off. On, the DSP files each
    /// voice's own output — after its envelope and its left / right volume,
    /// before the main volume, the echo and the `FLG` mute — one stereo
    /// sample per DSP sample, from now on, up to sixty seconds (about a
    /// megabyte a second). Off drops what was captured. Read it with
    /// [`Self::take_voice_samples`]; [`Self::set_voice_capture_seconds`]
    /// asks for another length.
    pub fn set_voice_capture(&mut self, on: bool) -> Result<(), ApiError> {
        self.set_voice_capture_seconds(on.then_some(luna_apu::dsp::VOICE_TAP_DEFAULT_SECONDS))
    }

    /// The per-voice capture ([`Self::set_voice_capture`]) with room for
    /// `seconds` of audio, or off with `None`.
    pub fn set_voice_capture_seconds(&mut self, seconds: Option<u32>) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.apu_real.dsp.voice_tap = seconds.map(luna_apu::dsp::VoiceTap::with_seconds);
        Ok(())
    }

    /// Take what the per-voice capture holds so far. Sample `n` is the
    /// `n`-th since the capture began, so it lines up with the mixed output
    /// drained from the same point ([`Self::drain_audio`]). Empty when the
    /// capture is off.
    pub fn take_voice_samples(&mut self) -> Result<VoiceSamples, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes
            .apu_real
            .dsp
            .voice_tap
            .as_mut()
            .map_or_else(VoiceSamples::default, |tap| VoiceSamples {
                samples: std::mem::take(&mut tap.samples),
                dropped: tap.dropped,
            }))
    }

    /// Drain up to `max` stereo (i16, i16) audio samples from the
    /// APU's output queue. Returns the actual samples consumed.
    pub fn drain_audio(&mut self, max: usize) -> Result<Vec<(i16, i16)>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        let mut out = Vec::with_capacity(max.min(snes.apu_real.audio_queue.len()));
        snes.apu_real.drain_audio(&mut out, max);
        Ok(out)
    }

    /// Read `count` bytes starting at the 24-bit CPU address `bank:offset`,
    /// **side-effect-free**: charges no cycles (does not advance the master
    /// clock / APU) and never reads MMIO (no latch toggles, flag clears, or
    /// address-port advances). Safe to poll every frame from a debugger
    /// memory view. WRAM and ROM/SRAM/coproc-work-RAM return real bytes; the
    /// `$2000-$5FFF` register band reads back as `0`.
    pub fn peek_memory(&mut self, bank: u8, offset: u16, count: u16) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.dbg_peek_bytes(bank, offset, usize::from(count)))
    }

    /// [`Self::peek_memory`] that also reports how many bytes of the range
    /// nothing maps (issue #222). Those bytes read `$FF` exactly as the open
    /// bus does, so the count is the only way a caller can tell "the ROM
    /// holds `$FF` here" from "nothing lives at this address" (e.g.
    /// `$40:0000` on a `LoROM` cart).
    pub fn peek_memory_checked(
        &mut self,
        bank: u8,
        offset: u16,
        count: u16,
    ) -> Result<PeekBytes, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        let (bytes, unmapped) = snes.dbg_peek_bytes_checked(bank, offset, usize::from(count));
        Ok(PeekBytes { bytes, unmapped })
    }

    /// Debug poke (L8): write bytes into WRAM (`$7E-$7F` or the `$00-3F`/
    /// `$80-BF` low-RAM mirror) directly — inject a test state without a full
    /// save-state. Returns the bytes actually written: a byte at a non-WRAM
    /// address is silently skipped and not counted, so a count below
    /// `data.len()` means some of it did not land (see [`wram_poke_index`]
    /// to test an address first).
    pub fn poke_memory(&mut self, bank: u8, offset: u16, data: &[u8]) -> Result<usize, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.dbg_poke_bytes(bank, offset, data))
    }

    /// Force an NMI or an IRQ to be taken before the instruction the CPU
    /// stands on, now (an instruction boundary: call it between steps).
    ///
    /// A synthetic extra edge, not hardware: a real console raises the NMI
    /// once per `VBlank`, so a frame can see two here. A refused injection
    /// is not an error: `delivered` is `false` and `reason` says why
    /// (`NMITIMEN.7` clear for an NMI, the `I` flag set for an IRQ, `STP`).
    /// Nothing else of the machine changes, and a save state is unaffected.
    pub fn inject_interrupt(&mut self, kind: InterruptKind) -> Result<InjectOutcome, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        let done = match kind {
            InterruptKind::Nmi => snes.inject_nmi(),
            InterruptKind::Irq => snes.inject_irq(),
        };
        Ok(match done {
            Ok(()) => InjectOutcome {
                delivered: true,
                reason: None,
            },
            Err(why) => InjectOutcome {
                delivered: false,
                reason: Some(why.to_string()),
            },
        })
    }

    /// Direct write into PPU VRAM at byte address `offset` (wraps at
    /// 64 KB). Bypasses the bus like [`Self::poke_memory`] — state
    /// injection, no cycles, no MMIO side effects (issue #178).
    pub fn poke_vram(&mut self, offset: u16, data: &[u8]) -> Result<usize, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        for (i, &b) in data.iter().enumerate() {
            let at = offset.wrapping_add(i as u16);
            snes.ppu.vram.poke(at, b);
            snes.ppu.note_vram_poke(at, snes.frame_count);
        }
        Ok(data.len())
    }

    /// Direct write into CGRAM at byte address `offset` (wraps at 512
    /// bytes; each palette entry is a little-endian BGR555 word).
    pub fn poke_cgram(&mut self, offset: u16, data: &[u8]) -> Result<usize, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        for (i, &b) in data.iter().enumerate() {
            snes.ppu.cgram.poke(offset.wrapping_add(i as u16), b);
        }
        Ok(data.len())
    }

    /// Direct write into OAM at byte address `offset` (wraps at the
    /// 544-byte table: 512 low + 32 high).
    pub fn poke_oam(&mut self, offset: u16, data: &[u8]) -> Result<usize, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        for (i, &b) in data.iter().enumerate() {
            snes.ppu.oam.poke(offset.wrapping_add(i as u16), b);
        }
        Ok(data.len())
    }

    /// Direct write into the SPC700's ARAM at `offset` (wraps at 64 KB).
    pub fn poke_aram(&mut self, offset: u16, data: &[u8]) -> Result<usize, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        for (i, &b) in data.iter().enumerate() {
            snes.apu_real.aram[usize::from(offset.wrapping_add(i as u16))] = b;
        }
        Ok(data.len())
    }

    /// Canonicalise a freezable WRAM address: `$7E`/`$7F` pass through,
    /// the `$00-3F`/`$80-BF` low-8KB mirrors fold to `$7E`, anything
    /// else is a `BadArg`.
    fn freeze_canonical_addr(addr: u32) -> Result<u32, ApiError> {
        let bank = (addr >> 16) & 0xFF;
        let off = addr & 0xFFFF;
        match bank {
            0x7E | 0x7F => Ok(addr & 0x00FF_FFFF),
            b if (b <= 0x3F || (0x80..=0xBF).contains(&b)) && off < 0x2000 => Ok(0x7E_0000 | off),
            _ => Err(ApiError::BadArg(format!(
                "freeze address {addr:#08X} is not WRAM ($7E/$7F or a low-RAM mirror)"
            ))),
        }
    }

    /// Canonical WRAM address → flat `0..0x20000` offset.
    const fn wram_addr_to_offset(addr: u32) -> usize {
        (((addr >> 16) as usize & 1) << 16) | (addr as usize & 0xFFFF)
    }

    /// Pin `value` at a WRAM address, re-applied at every frame boundary
    /// in every run path (cheat-style, issue #178) — and applied once
    /// immediately. Adding an address twice replaces its value.
    pub fn freeze_add(&mut self, addr: u32, value: u8) -> Result<(), ApiError> {
        let addr = Self::freeze_canonical_addr(addr)?;
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        match self.freezes.iter_mut().find(|(a, _)| *a == addr) {
            Some(entry) => entry.1 = value,
            None => self.freezes.push((addr, value)),
        }
        snes.wram[Self::wram_addr_to_offset(addr)] = value;
        Ok(())
    }

    /// Remove a freeze by address. Returns `true` if one existed.
    pub fn freeze_remove(&mut self, addr: u32) -> Result<bool, ApiError> {
        let addr = Self::freeze_canonical_addr(addr)?;
        let before = self.freezes.len();
        self.freezes.retain(|(a, _)| *a != addr);
        Ok(self.freezes.len() != before)
    }

    /// The active freeze list.
    #[must_use]
    pub fn freeze_list(&self) -> Vec<FreezeEntry> {
        self.freezes
            .iter()
            .map(|&(addr, value)| FreezeEntry { addr, value })
            .collect()
    }

    /// Enable / disable call-stack tracking (issue #180). Off by default
    /// — tracking costs one opcode peek per executed instruction.
    /// Enabling starts an empty stack (calls made before enabling are
    /// unknowable); enabling while already on is a no-op; disabling
    /// drops the stack.
    pub fn enable_call_stack(&mut self, on: bool) {
        match (on, self.call_stack.is_some()) {
            (true, false) => self.call_stack = Some(Vec::new()),
            (false, _) => self.call_stack = None,
            (true, true) => {}
        }
    }

    /// The tracked call stack, oldest frame first (empty when tracking
    /// is off), symbol-annotated from the loaded `.sym` table. Cheap —
    /// deliberately NOT part of the expensive [`Self::state`] scan
    /// (though `state()` embeds it when tracking is on).
    #[must_use]
    pub fn call_stack(&self) -> Vec<CallFrame> {
        let Some(stack) = &self.call_stack else {
            return Vec::new();
        };
        stack
            .iter()
            .map(|f| CallFrame {
                symbol: self.symbols.as_ref().and_then(|t| t.nearest(f.pc)),
                ..f.clone()
            })
            .collect()
    }

    /// Pre-step capture for call-stack tracking: the opcode about to
    /// execute, the live PC, and the NMI-service count (to detect an
    /// NMI dispatched inside the step).
    fn call_track_pre(snes: &mut Snes) -> (u8, u32, u64, u64) {
        let pb = snes.cpu.pb;
        let pc = snes.cpu.pc;
        let op = snes.dbg_peek_bytes(pb, pc, 1)[0];
        (
            op,
            (u32::from(pb) << 16) | u32::from(pc),
            snes.nmis_serviced,
            snes.cpu.interrupts_serviced,
        )
    }

    /// Post-step: a step that took an NMI or an IRQ (the CPU's count of
    /// them moved) ran no instruction and pushes that frame; otherwise the
    /// pre-captured opcode is a push (JSR $20 / JSR (a,x) $FC / JSL $22 /
    /// BRK $00 / COP $02), a pop (RTS $60 / RTL $6B / RTI $40), or
    /// neither. Bounded at 256 frames (oldest dropped) and tolerant of
    /// RTS-without-JSR.
    fn call_track_post(snes: &Snes, stack: &mut Vec<CallFrame>, pre: (u8, u32, u64, u64)) {
        const CAP: usize = 256;
        let (op, from, nmis_before, interrupts_before) = pre;
        let cur = (u32::from(snes.cpu.pb) << 16) | u32::from(snes.cpu.pc);
        let mut push = |kind: CallKind| {
            if stack.len() >= CAP {
                stack.remove(0);
            }
            stack.push(CallFrame {
                pc: cur,
                from,
                kind,
                symbol: None,
            });
        };
        if snes.cpu.interrupts_serviced != interrupts_before {
            push(if snes.nmis_serviced == nmis_before {
                CallKind::Irq
            } else {
                CallKind::Nmi
            });
            return;
        }
        match op {
            0x20 | 0xFC => push(CallKind::Jsr),
            0x22 => push(CallKind::Jsl),
            0x00 | 0x02 => push(CallKind::Interrupt),
            0x60 | 0x6B | 0x40 => {
                stack.pop();
            }
            _ => {}
        }
    }

    /// Re-apply the freeze list when the frame counter advanced — called
    /// from EVERY run path (`step`, `step_until_frame`, `loop_probe`,
    /// `run_until_break_interruptible`) so a freeze behaves identically
    /// under the CLI, MCP and the GUI. The check is one `u64` compare
    /// per executed instruction: effectively free.
    fn apply_freezes_on_frame_edge(snes: &mut Snes, freezes: &[(u32, u8)], last_frame: &mut u64) {
        if freezes.is_empty() || snes.frame_count == *last_frame {
            return;
        }
        *last_frame = snes.frame_count;
        for &(addr, value) in freezes {
            snes.wram[Self::wram_addr_to_offset(addr)] = value;
        }
    }

    /// Memory search (L9): every 24-bit `$7E-$7F` WRAM address whose bytes
    /// match `pattern`. Empty `pattern` → no hits.
    pub fn search_memory(&self, pattern: &[u8]) -> Result<Vec<u32>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        if pattern.is_empty() {
            return Ok(Vec::new());
        }
        let wram = &snes.wram[..];
        // A pattern longer than WRAM can never match — and the naive
        // `0..=len - pattern` range would index past the end (an MCP caller
        // passing 128 KB + 1 bytes panicked the request handler).
        if pattern.len() > wram.len() {
            return Ok(Vec::new());
        }
        let mut hits = Vec::new();
        for i in 0..=wram.len() - pattern.len() {
            if &wram[i..i + pattern.len()] == pattern {
                hits.push(Self::wram_offset_to_addr(i));
            }
        }
        Ok(hits)
    }

    /// A flat WRAM offset (`0..0x20000`) as its canonical 24-bit bus
    /// address: `$7E:0000-FFFF` then `$7F:0000-FFFF`. (The old
    /// `0x7E_0000 + i` form leaked `$7F` hits as impossible `$7E:1xxxx`
    /// addresses — issue #177's opening bug.)
    const fn wram_offset_to_addr(i: usize) -> u32 {
        if i < 0x1_0000 {
            0x7E_0000 + i as u32
        } else {
            0x7F_0000 + (i as u32 - 0x1_0000)
        }
    }

    /// Read one search-width value at flat WRAM offset `off`.
    fn search_read(wram: &[u8], width: SearchWidth, off: u32) -> u16 {
        let off = off as usize;
        match width {
            SearchWidth::U8 => u16::from(wram[off]),
            SearchWidth::U16 => u16::from_le_bytes([wram[off], wram[off + 1]]),
        }
    }

    /// Start a narrowing memory-search session over all of WRAM ("find
    /// my variable", issue #177): snapshot the current 128 KiB and mark
    /// every offset a candidate. Returns the candidate count. Replaces
    /// any previous session.
    pub fn search_begin(&mut self, width: SearchWidth) -> Result<usize, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let prev = snes.wram.to_vec();
        let last = prev.len()
            - match width {
                SearchWidth::U8 => 0,
                SearchWidth::U16 => 1,
            };
        let candidates: Vec<u32> = (0..last as u32).collect();
        let n = candidates.len();
        self.search_session = Some(SearchSession {
            width,
            prev,
            candidates,
        });
        Ok(n)
    }

    /// Narrow the live session: keep candidates whose **current** value
    /// satisfies `op` — against `value` (`Eq`/`Ne`/`Lt`/`Gt`, required)
    /// or against the previous snapshot (`Changed`/`Unchanged`). The
    /// snapshot then advances to the current WRAM. Returns the surviving
    /// candidate count. Typical loop: begin → play → `Changed` → play →
    /// `Unchanged`/`Eq value` → … until a handful remain.
    pub fn search_refine(&mut self, op: SearchOp, value: Option<u16>) -> Result<usize, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let session = self.search_session.as_mut().ok_or_else(|| {
            ApiError::BadArg("no search session — call search_begin first".into())
        })?;
        let needs_value = matches!(
            op,
            SearchOp::Eq | SearchOp::Ne | SearchOp::Lt | SearchOp::Gt
        );
        if needs_value && value.is_none() {
            return Err(ApiError::BadArg(format!("op {op:?} needs a value")));
        }
        let wram = &snes.wram[..];
        let width = session.width;
        let prev = std::mem::take(&mut session.prev);
        session.candidates.retain(|&off| {
            let cur = Self::search_read(wram, width, off);
            match op {
                SearchOp::Eq => cur == value.unwrap_or_default(),
                SearchOp::Ne => cur != value.unwrap_or_default(),
                SearchOp::Lt => cur < value.unwrap_or_default(),
                SearchOp::Gt => cur > value.unwrap_or_default(),
                SearchOp::Changed => cur != Self::search_read(&prev, width, off),
                SearchOp::Unchanged => cur == Self::search_read(&prev, width, off),
            }
        });
        session.prev = wram.to_vec();
        Ok(session.candidates.len())
    }

    /// The live session's surviving candidates (up to `limit`) with
    /// their current values, as canonical `$7E`/`$7F` addresses.
    pub fn search_results(&self, limit: usize) -> Result<Vec<SearchHit>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let session = self.search_session.as_ref().ok_or_else(|| {
            ApiError::BadArg("no search session — call search_begin first".into())
        })?;
        let wram = &snes.wram[..];
        Ok(session
            .candidates
            .iter()
            .take(limit)
            .map(|&off| SearchHit {
                addr: Self::wram_offset_to_addr(off as usize),
                value: Self::search_read(wram, session.width, off),
            })
            .collect())
    }

    /// Controlled execution (L10): step until the CPU PC reaches `pc`
    /// (`pb << 16 | pc`) or `max_steps` instructions elapse. Returns `true`
    /// if `pc` was reached (checked BEFORE each step, so a current match
    /// returns immediately). Panic-safe (a crashing ROM returns `Err`).
    pub fn run_until_pc(&mut self, pc: u32, max_steps: u64) -> Result<bool, ApiError> {
        self.run_until_pc_interruptible(pc, max_steps, &std::sync::atomic::AtomicBool::new(false))
    }

    /// [`Self::run_until_pc`] that an external `interrupt` flag can end
    /// early (the MCP `pause`). Same service level as [`Self::step`]:
    /// instructions are counted, freezes / call stack / profile apply.
    pub fn run_until_pc_interruptible(
        &mut self,
        pc: u32,
        max_steps: u64,
        interrupt: &std::sync::atomic::AtomicBool,
    ) -> Result<bool, ApiError> {
        let at = |snes: &Snes| (u32::from(snes.cpu.pb) << 16) | u32::from(snes.cpu.pc);
        let run = self.run_core(
            max_steps,
            Some(interrupt),
            |snes, _| (at(snes) == pc).then_some(()),
            |_| None,
        )?;
        // Budget exhausted exactly on the target still counts as reached.
        Ok(run.stop.is_some() || self.snes.as_ref().is_some_and(|s| at(s) == pc))
    }

    /// Where the beam is: `(scanline, master clocks into the line)`. Cheap,
    /// unlike [`Self::state`] — what a run that stops on a routine reports
    /// for each hit (issue #269).
    pub fn beam(&self) -> Result<(u16, u16), ApiError> {
        let s = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok((
            s.ppu_line,
            s.mcycles_in_line.min(u32::from(u16::MAX)) as u16,
        ))
    }

    /// Is `cur` the instruction at `target`? The same address, or its
    /// bank-bit-7 mirror: a `LoROM` / `HiROM` label linked in `$00-$7D`
    /// runs in `$80-$FD` under `FastROM`, and the reverse. Not for WRAM
    /// (`$7E-$7F` has no mirror) nor `ExHiROM`, whose two halves hold
    /// different code.
    const fn exec_at(cur: u32, target: u32, mirrored: bool) -> bool {
        cur == target
            || (mirrored && cur ^ target == 0x80_0000 && !matches!((cur >> 16) & 0x7F, 0x7E | 0x7F))
    }

    /// Step until execution reaches one of `pcs` (`pb << 16 | pc`, the
    /// bank-bit-7 mirror included), the PPU frame advances, or
    /// `max_steps` instructions elapse — whichever comes first
    /// (issue #269). The building block of a run that watches a routine
    /// while it replays a frame-indexed input script.
    ///
    /// A PC is *reached* when the instruction there is about to execute:
    /// a CPU parked in `WAI` in front of it is not there yet, and neither
    /// is one about to take an interrupt instead. `skip_first`
    /// lets the caller leave a PC it was just told about; without it the
    /// same hit is reported again.
    pub fn run_to_pc_or_frame(
        &mut self,
        pcs: &[u32],
        max_steps: u64,
        skip_first: bool,
    ) -> Result<PcStop, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let start_frame = snes.frame_count;
        let mirrored = self.rom_info.as_ref().is_none_or(|r| r.mapper != "ExHiRom");
        let run = self.run_core_with(
            false,
            max_steps,
            None,
            |snes, executed| {
                if snes.frame_count != start_frame {
                    return Some(PcStop::Frame);
                }
                if (executed == 0 && skip_first) || snes.cpu.waiting {
                    return None;
                }
                // An interrupt latched at the end of the last instruction
                // is what the next step runs, not the instruction the PC
                // stands on: that one runs after the `RTI`, and is the
                // arrival. Without this, a routine interrupted on its
                // first instruction was reached twice.
                if snes.cpu.pending_nmi || snes.cpu.pending_irq {
                    return None;
                }
                let cur = (u32::from(snes.cpu.pb) << 16) | u32::from(snes.cpu.pc);
                pcs.iter()
                    .position(|&pc| Self::exec_at(cur, pc, mirrored))
                    .map(PcStop::Pc)
            },
            |_| None,
        )?;
        let stop = run.stop.unwrap_or(PcStop::Budget);
        if stop == PcStop::Frame {
            self.present_completed_frame();
        }
        Ok(stop)
    }

    /// Run to the `hit`-th arrival on `pc` (`pb << 16 | pc`, the bank-bit-7
    /// mirror included) and force `kind` there, before that instruction:
    /// the machine form of `--inject-nmi-at` / `--inject-irq-at`. Gives up
    /// when `max_frames` frames have elapsed, or `interrupt` is raised.
    /// An interrupt that is refused (see [`Self::inject_interrupt`]) still
    /// reports `reached`.
    pub fn inject_interrupt_at(
        &mut self,
        kind: InterruptKind,
        pc: u32,
        hit: u64,
        max_frames: u64,
        interrupt: &std::sync::atomic::AtomicBool,
    ) -> Result<InjectedAt, ApiError> {
        const CHUNK: u64 = 200_000;
        let start = self.frame_count()?;
        let mut seen = 0u64;
        let mut skip = false;
        loop {
            let frame = self.frame_count()?;
            let stopped = self.snes.as_ref().is_some_and(|s| s.cpu.stopped);
            if frame.saturating_sub(start) >= max_frames
                || stopped
                || interrupt.load(std::sync::atomic::Ordering::Relaxed)
            {
                return Ok(InjectedAt {
                    reached: false,
                    hits_seen: seen,
                    outcome: None,
                    frame,
                    line: self.beam().map_or(0, |(line, _)| line),
                });
            }
            match self.run_to_pc_or_frame(&[pc], CHUNK, skip)? {
                PcStop::Pc(_) => {
                    seen += 1;
                    skip = true;
                    if seen == hit {
                        let outcome = self.inject_interrupt(kind)?;
                        return Ok(InjectedAt {
                            reached: true,
                            hits_seen: seen,
                            outcome: Some(outcome),
                            frame: self.frame_count()?,
                            line: self.beam().map_or(0, |(line, _)| line),
                        });
                    }
                }
                PcStop::Frame | PcStop::Budget => skip = false,
            }
        }
    }

    /// Run until the Super FX starts a job (`go` = `true`) or finishes one
    /// (`go` = `false`), or `max_steps` main-CPU instructions elapse
    /// (`OpenSNES` R4).
    ///
    /// Stepping a GSU job otherwise means diffing a 200 000-line trace to
    /// find its edges. `Ok(true)` = the transition happened.
    ///
    /// The edge is sampled per main-CPU instruction, which is the grain the
    /// run loop has; a job shorter than one 65816 instruction would be
    /// missed, and no real one is.
    pub fn run_until_gsu(&mut self, go: bool, max_steps: u64) -> Result<bool, ApiError> {
        self.run_until_gsu_interruptible(go, max_steps, &std::sync::atomic::AtomicBool::new(false))
    }

    /// [`Self::run_until_gsu`] that an external `interrupt` flag can end
    /// early (the MCP `pause`).
    pub fn run_until_gsu_interruptible(
        &mut self,
        go: bool,
        max_steps: u64,
        interrupt: &std::sync::atomic::AtomicBool,
    ) -> Result<bool, ApiError> {
        let running = |snes: &Snes| snes.mapper.superfx_snapshot().is_some_and(|g| g.running);
        if self
            .snes
            .as_ref()
            .is_none_or(|s| s.mapper.superfx_snapshot().is_none())
        {
            return Err(ApiError::BadArg(
                "run_until_gsu: this cartridge has no Super FX".to_string(),
            ));
        }
        // Watch for the transition, not the level: starting the call while
        // the GSU already runs must not report "reached" without a job
        // boundary having gone past.
        let mut prev = self.snes.as_ref().is_some_and(running);
        let run = self.run_core(
            max_steps,
            Some(interrupt),
            |_, _| None,
            |snes| {
                let now = running(snes);
                let hit = now != prev && now == go;
                prev = now;
                hit.then_some(())
            },
        )?;
        Ok(run.stop.is_some())
    }

    // -----------------------------------------------------------------
    // WLA-DX symbol tables (issue #67, epic #63)
    // -----------------------------------------------------------------

    /// Load a WLA-DX `.sym` file, replacing any previous table. Returns
    /// the number of labels parsed. Once loaded, `disassemble_cpu`
    /// annotates lines with the nearest label and
    /// [`Self::resolve_symbol`] maps names to addresses for the
    /// address-taking APIs.
    pub fn load_symbols(&mut self, path: &std::path::Path) -> Result<usize, ApiError> {
        let table = SymbolTable::load(path)?;
        let n = table.len();
        self.install_symbols(symbols::SymbolSpace::Cpu, table);
        Ok(n)
    }

    /// Replace one space of the loaded table, keeping the other — so a
    /// CPU `.sym` load never clobbers loaded SPC symbols and vice versa
    /// (issue #179).
    fn install_symbols(&mut self, space: symbols::SymbolSpace, table: SymbolTable) {
        match &mut self.symbols {
            Some(existing) => existing.replace_space(space, table),
            None => self.symbols = Some(table),
        }
        self.sync_symbol_rom_map();
    }

    /// Give the symbol table the loaded cartridge's ROM mirrors, so a PC
    /// folds onto a label only through banks that show the same ROM byte
    /// (a 4 MB `LoROM`'s `$82` is not its `$C2`). Mappers whose banking
    /// registers move the ROM (SA-1, S-DD1, SPC7110, …) keep the bank-only
    /// rule: a map read now would be wrong later in the run.
    fn sync_symbol_rom_map(&mut self) {
        let (Some(table), Some(snes)) = (self.symbols.as_mut(), self.snes.as_ref()) else {
            return;
        };
        let fixed = matches!(
            snes.mapper.kind(),
            MapperKind::LoRom
                | MapperKind::HiRom
                | MapperKind::ExHiRom
                | MapperKind::SuperFx
                | MapperKind::Dsp1
        );
        table.set_rom_map(fixed.then(|| {
            symbols::RomMirrorMap::from_resolver(|a| match snes.mapper.debug_resolve(a) {
                Some((luna_core::CartMemory::Rom, o)) => Some(o),
                _ => None,
            })
        }));
    }

    /// Load a wla-spc700 `.sym` into the ARAM symbol space (issue #179):
    /// `disassemble_spc` becomes annotated and the SPC-side tools accept
    /// symbol names. Keeps the CPU-space table intact.
    pub fn load_symbols_spc(&mut self, path: &std::path::Path) -> Result<usize, ApiError> {
        let table = SymbolTable::load_spc(path)?;
        let n = table.len();
        self.install_symbols(symbols::SymbolSpace::Aram, table);
        Ok(n)
    }

    /// [`Self::load_symbols_spc`] from text instead of a file.
    pub fn load_symbols_spc_str(&mut self, text: &str) -> usize {
        let table = SymbolTable::parse_spc(text);
        let n = table.len();
        self.install_symbols(symbols::SymbolSpace::Aram, table);
        n
    }

    /// Resolve an ARAM-space label to its 16-bit offset.
    #[must_use]
    pub fn resolve_symbol_spc(&self, name: &str) -> Option<u16> {
        self.symbols.as_ref()?.resolve_spc(name)
    }

    /// Nearest ARAM label at or below `addr` (`name` or `name+0xNN`).
    #[must_use]
    pub fn symbol_for_aram_addr(&self, addr: u16) -> Option<String> {
        self.symbols.as_ref()?.nearest_spc(addr)
    }

    /// Parse a `.sym` table from a string (the file-less form used by
    /// tests and by transports that already hold the text).
    pub fn load_symbols_str(&mut self, text: &str) -> usize {
        let table = SymbolTable::parse(text);
        let n = table.len();
        self.install_symbols(symbols::SymbolSpace::Cpu, table);
        n
    }

    /// Drop the loaded symbol table.
    pub fn clear_symbols(&mut self) {
        self.symbols = None;
    }

    /// Resolve a label name to its 24-bit `bank:offset` address. `None`
    /// for an unknown name and for an ambiguous one; a front-end that
    /// reports the miss calls [`Self::lookup_symbol`] for the reason.
    #[must_use]
    pub fn resolve_symbol(&self, name: &str) -> Option<u32> {
        self.lookup_symbol(name).ok()
    }

    /// [`Self::resolve_symbol`] with the reason for a miss: the name is
    /// unknown, or it stands for several `name.<suffix>` labels (see
    /// [`SymbolTable::lookup`]). A name the `.sym` does not know is then
    /// looked for among the debugger labels, at the bus address
    /// [`Self::label_address`] gives.
    pub fn lookup_symbol(&self, name: &str) -> Result<u32, SymbolError> {
        let found = self.symbols.as_ref().map_or_else(
            || Err(SymbolError::Unknown(name.to_string())),
            |t| t.lookup(name),
        );
        match found {
            Err(SymbolError::Unknown(_)) => self
                .label_address(name, MemoryKind::SnesMemory)
                .ok()
                .flatten()
                .ok_or_else(|| SymbolError::Unknown(name.to_string())),
            other => other,
        }
    }

    /// The size in bytes the loaded `.sym` records for a label (see
    /// [`SymbolTable::size_of`]): what tells a 16-bit variable from a byte.
    #[must_use]
    pub fn symbol_size(&self, name: &str) -> Option<u32> {
        self.symbols.as_ref().and_then(|t| t.size_of(name))
    }

    /// Nearest label at or below `addr` in the same bank (`name` or
    /// `name+0xNN`), when a table is loaded.
    #[must_use]
    pub fn symbol_for_addr(&self, addr: u32) -> Option<String> {
        self.symbols.as_ref().and_then(|t| t.nearest(addr))
    }

    /// Clone of the loaded symbol table (tables are small — a debugger
    /// consumer can annotate outside the emulator lock).
    #[must_use]
    pub fn symbols_cloned(&self) -> Option<SymbolTable> {
        self.symbols.clone()
    }

    // -----------------------------------------------------------------
    // Breakpoint / watchpoint registry (issue #66, epic #63)
    // -----------------------------------------------------------------

    /// Get (installing on first use) the breakpoint registry.
    fn bp_registry(&mut self) -> Result<&mut luna_core::BreakpointSet, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes
            .breakpoints
            .get_or_insert_with(|| Box::new(luna_core::BreakpointSet::new())))
    }

    /// Register an exec breakpoint at a 24-bit `PB:PC`, optionally named
    /// (e.g. after the symbol it was created from). Returns its id.
    pub fn bp_add_exec(&mut self, pc: u32, name: Option<&str>) -> Result<u32, ApiError> {
        let name = name.map(str::to_string);
        Ok(self.bp_registry()?.add_exec(pc, name))
    }

    /// Register an SPC700 exec breakpoint at ARAM address `pc`: see
    /// [`Self::bp_add_exec_on`].
    pub fn bp_add_spc_exec(&mut self, pc: u16, name: Option<&str>) -> Result<u32, ApiError> {
        self.bp_add_exec_on(BreakCpu::Spc, u32::from(pc), name)
    }

    /// Register an exec breakpoint on `cpu` at `pc` (24-bit for the
    /// 65C816 and the SA-1, 16-bit for the SPC700). Returns its id.
    ///
    /// A [`Self::run_until_break`] stops with that CPU standing at the
    /// start of the instruction (a hit whose `cpu` names it); the 65C816,
    /// when another CPU stopped, at the end of the instruction it was
    /// running. Refused for a coprocessor the cartridge does not have.
    pub fn bp_add_exec_on(
        &mut self,
        cpu: BreakCpu,
        pc: u32,
        name: Option<&str>,
    ) -> Result<u32, ApiError> {
        self.require_cpu(cpu)?;
        let name = name.map(str::to_string);
        Ok(self.bp_registry()?.add_exec_on(cpu, pc, name))
    }

    /// Register a *forbid* range (Mesen2's forbid breakpoints) over
    /// `lo..=hi` of `memory` for `cpu`: while that CPU runs an instruction
    /// that starts inside it, its breakpoints, watchpoints and (on the
    /// 65C816) its `BRK` / `COP` / `WDM` / `STP` break sources do not halt
    /// the run. Marks still mark; steps, NMI / IRQ entry and the scanline
    /// source are not affected. A condition ([`Self::bp_set_condition`])
    /// limits it to when it holds. Returns its id.
    ///
    /// `memory` is the CPU's own address space (`SnesMemory`, `SpcMemory`,
    /// `Sa1Memory`, `GsuMemory`, `DspProgramRom` for the DSP-1), or on the
    /// 65C816 the memory the instruction's address resolves to
    /// (`SnesPrgRom`, `SnesWorkRam`, `SnesSaveRam`), which covers every
    /// mirror of it.
    pub fn bp_add_forbid(
        &mut self,
        cpu: BreakCpu,
        memory: MemoryKind,
        lo: u32,
        hi: u32,
        name: Option<&str>,
    ) -> Result<u32, ApiError> {
        use luna_core::WatchSpace;
        self.require_cpu(cpu)?;
        let space = match (cpu, memory) {
            (BreakCpu::Snes, MemoryKind::SnesMemory)
            | (BreakCpu::Spc, MemoryKind::SpcMemory)
            | (BreakCpu::Sa1, MemoryKind::Sa1Memory)
            | (BreakCpu::Gsu, MemoryKind::GsuMemory)
            | (BreakCpu::Dsp, MemoryKind::DspProgramRom) => WatchSpace::Bus,
            (BreakCpu::Snes, kind) if memory_space(kind).is_some() => {
                memory_space(kind).unwrap_or(WatchSpace::Bus)
            }
            _ => {
                return Err(ApiError::BadArg(format!(
                    "{}: not where {} code runs",
                    memory.name(),
                    cpu_label(cpu)
                )));
            }
        };
        let size = self.memory_size(memory)? as u32;
        if lo > hi || hi >= size {
            return Err(ApiError::BadArg(format!(
                "{}: range ${lo:X}..=${hi:X} outside its {size} bytes",
                memory.name()
            )));
        }
        let name = name.map(str::to_string);
        Ok(self.bp_registry()?.add_forbid(cpu, space, lo, hi, name))
    }

    /// Refuse a coprocessor the cartridge does not have.
    fn require_cpu(&self, cpu: BreakCpu) -> Result<(), ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let present = match cpu {
            BreakCpu::Snes | BreakCpu::Spc => true,
            chip => coproc_cpu(&*snes.mapper) == Some(chip),
        };
        if present {
            Ok(())
        } else {
            Err(ApiError::BadArg(format!(
                "this cartridge has no {}",
                cpu_label(cpu)
            )))
        }
    }

    /// Register a memory watchpoint over the inclusive 24-bit bus range
    /// `lo..=hi`, firing on reads and/or writes. Returns its id.
    ///
    /// `mirror` (issue #91, exposed in #176 — previously always on): the
    /// watch also fires on accesses that reach the range through a WRAM /
    /// MMIO bank mirror (`$00:2100` vs the FastROM-bank `$80:2100`). Pass
    /// `false` for a bank-exact watch.
    pub fn bp_add_mem(
        &mut self,
        lo: u32,
        hi: u32,
        on_read: bool,
        on_write: bool,
        mirror: bool,
        name: Option<&str>,
    ) -> Result<u32, ApiError> {
        if lo > hi {
            return Err(ApiError::BadArg(format!(
                "watch range lo ({lo:#08X}) > hi ({hi:#08X})"
            )));
        }
        if !on_read && !on_write {
            return Err(ApiError::BadArg(
                "watchpoint must fire on reads, writes, or both".into(),
            ));
        }
        let name = name.map(str::to_string);
        Ok(self
            .bp_registry()?
            .add_mem(lo, hi, on_read, on_write, mirror, name))
    }

    /// Register a watchpoint over the byte range `lo..=hi` of `memory`,
    /// firing on reads and/or writes. Returns its id. The hit's `addr` is
    /// the offset in that memory and its `space` the memory.
    ///
    /// - [`MemoryKind::SnesMemory`] is [`Self::bp_add_mem`] (mirrors on).
    /// - `SnesVideoRam`, `SnesCgRam`, `SnesSpriteRam`: the CPU's or a
    ///   DMA's accesses through the PPU's ports, at the address the PPU
    ///   actually uses (VMAIN's remap, the picture-time redirects). A VRAM
    ///   read is the word the read buffer fetches.
    /// - `SpcMemory` (the SPC700's bus), `SpcRam`, `SpcRom` (the IPL ROM,
    ///   reads only): the SPC700's data accesses, its code fetches left
    ///   out. The SPC700 stops just after the access, in the middle of its
    ///   instruction if need be (a [`BreakKind::SpcRead`] /
    ///   [`BreakKind::SpcWrite`] hit, `pc` the instruction's address);
    ///   `SpcRam` does not see the `$F0-$FF` registers.
    pub fn bp_add_watch(
        &mut self,
        memory: MemoryKind,
        lo: u32,
        hi: u32,
        on_read: bool,
        on_write: bool,
        name: Option<&str>,
    ) -> Result<u32, ApiError> {
        use luna_core::WatchSpace;
        let space = match memory {
            MemoryKind::SnesMemory => {
                return self.bp_add_mem(lo, hi, on_read, on_write, true, name);
            }
            MemoryKind::SnesVideoRam => WatchSpace::Vram,
            MemoryKind::SnesCgRam => WatchSpace::Cgram,
            MemoryKind::SnesSpriteRam => WatchSpace::Oam,
            MemoryKind::SpcMemory | MemoryKind::Sa1Memory | MemoryKind::GsuMemory => {
                WatchSpace::Bus
            }
            MemoryKind::SpcRam => WatchSpace::Aram,
            MemoryKind::SpcRom => WatchSpace::Ipl,
            MemoryKind::DspDataRam => WatchSpace::DspDataRam,
            other => {
                return Err(ApiError::BadArg(format!(
                    "{}: no watchpoints on this memory yet",
                    other.name()
                )));
            }
        };
        if !on_read && !on_write {
            return Err(ApiError::BadArg(
                "watchpoint must fire on reads, writes, or both".into(),
            ));
        }
        match memory {
            MemoryKind::Sa1Memory => self.require_cpu(BreakCpu::Sa1)?,
            MemoryKind::GsuMemory => self.require_cpu(BreakCpu::Gsu)?,
            MemoryKind::DspDataRam => self.require_cpu(BreakCpu::Dsp)?,
            _ => {}
        }
        if memory == MemoryKind::SpcRom && on_write {
            return Err(ApiError::BadArg(
                "SpcRom: the IPL ROM is read-only (a write there lands in SpcRam)".into(),
            ));
        }
        let size = self.memory_size(memory)? as u32;
        if lo > hi || hi >= size {
            return Err(ApiError::BadArg(format!(
                "{}: range ${lo:X}..=${hi:X} outside its {size} bytes",
                memory.name()
            )));
        }
        let name = name.map(str::to_string);
        let bp = self.bp_registry()?;
        Ok(match memory {
            MemoryKind::SpcMemory | MemoryKind::SpcRam | MemoryKind::SpcRom => {
                bp.add_mem_on(BreakCpu::Spc, space, lo, hi, on_read, on_write, name)
            }
            MemoryKind::Sa1Memory => {
                bp.add_mem_on(BreakCpu::Sa1, space, lo, hi, on_read, on_write, name)
            }
            MemoryKind::GsuMemory => {
                bp.add_mem_on(BreakCpu::Gsu, space, lo, hi, on_read, on_write, name)
            }
            MemoryKind::DspDataRam => {
                bp.add_mem_on(BreakCpu::Dsp, space, lo, hi, on_read, on_write, name)
            }
            _ => bp.add_mem_in(space, lo, hi, on_read, on_write, false, name),
        })
    }

    /// Enable / disable a breakpoint without removing it (issue #176) —
    /// keeps its id, name and hit count. Returns `true` if the id exists.
    pub fn bp_set_enabled(&mut self, id: u32, enabled: bool) -> Result<bool, ApiError> {
        Ok(self.bp_registry()?.set_enabled(id, enabled))
    }

    /// Remove a breakpoint by id. Returns `true` if it existed.
    pub fn bp_remove(&mut self, id: u32) -> Result<bool, ApiError> {
        self.bp_conditions.remove(&id);
        Ok(self.bp_registry()?.remove(id))
    }

    /// Remove every breakpoint.
    pub fn bp_clear(&mut self) -> Result<(), ApiError> {
        self.bp_conditions.clear();
        self.bp_registry()?.clear();
        Ok(())
    }

    /// Give breakpoint `id` a condition in Mesen2's expression language
    /// (see [`expr`]), or remove it with `None` / an empty string. The
    /// breakpoint then fires only when the condition is non-zero; an
    /// evaluation that fails (division by zero, label out of scope) does
    /// not fire it. Labels resolve now. An expression that does not parse
    /// is refused. Returns `false` for an unknown id.
    ///
    /// The condition sees the access: on an exec breakpoint `value` is the
    /// opcode and `address` the PC, before the instruction runs; on a
    /// watchpoint `value` and `address` are the byte and address of the
    /// access, and the registers and memory those of the end of the
    /// accessing instruction (luna runs instructions whole).
    pub fn bp_set_condition(&mut self, id: u32, condition: Option<&str>) -> Result<bool, ApiError> {
        let text = condition.map(str::trim).filter(|t| !t.is_empty());
        let cpu = match self.bp_registry()?.cpu_of(id) {
            Some(BreakCpu::Spc) => expr::ExprCpu::Spc,
            Some(BreakCpu::Snes) => expr::ExprCpu::Snes,
            Some(BreakCpu::Sa1) => expr::ExprCpu::Sa1,
            Some(BreakCpu::Gsu) => expr::ExprCpu::Gsu,
            Some(BreakCpu::Dsp) => expr::ExprCpu::Dsp,
            None => return Ok(false),
        };
        let compiled = match text {
            Some(t) => Some(self.compile_expression(t, cpu).ok_or_else(|| {
                ApiError::BadArg(format!("condition `{t}` is not a valid expression"))
            })?),
            None => None,
        };
        if !self
            .bp_registry()?
            .set_condition(id, text.map(str::to_string))
        {
            return Ok(false);
        }
        match compiled {
            Some(e) => self.bp_conditions.insert(id, e),
            None => self.bp_conditions.remove(&id),
        };
        Ok(true)
    }

    /// Choose what else than the breakpoints stops
    /// [`Self::run_until_break`] (see [`BreakSources`]).
    pub const fn set_break_sources(&mut self, sources: BreakSources) {
        self.break_sources = sources;
    }

    /// The break sources in force.
    #[must_use]
    pub const fn break_sources(&self) -> BreakSources {
        self.break_sources
    }

    /// Make breakpoint `id` a *mark* (Mesen2's "mark" breakpoints): when it
    /// fires it is counted and the run goes on. Returns `false` for an unknown id.
    pub fn bp_set_mark(&mut self, id: u32, mark: bool) -> Result<bool, ApiError> {
        let registry = self.bp_registry()?;
        if mark && registry.is_forbid(id) {
            return Err(ApiError::BadArg(
                "a forbid range cannot be a mark: it only stops halts".into(),
            ));
        }
        if let Some(cpu) = registry.cpu_of(id).filter(|c| mark && *c != BreakCpu::Snes) {
            return Err(ApiError::BadArg(format!(
                "marks are for 65C816 breakpoints; an {} breakpoint halts",
                cpu_label(cpu)
            )));
        }
        Ok(registry.set_mark(id, mark))
    }

    /// Snapshot the registered breakpoints.
    pub fn bp_list(&self) -> Result<Vec<BreakpointInfo>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(snes
            .breakpoints
            .as_ref()
            .map(|b| b.list())
            .unwrap_or_default())
    }

    /// Run at full emulation speed until a registered breakpoint fires or
    /// `max_steps` instructions elapse.
    ///
    /// Semantics:
    /// - **exec breakpoints** halt BEFORE the instruction at the target PC
    ///   executes. Resume-friendly: the check is skipped for the very first
    ///   instruction of the run, so calling again after a hit moves past it.
    /// - **memory watchpoints** halt AFTER the accessing instruction
    ///   completes (instruction-atomic, like luna's interrupt model); the
    ///   hit reports the exact accessing PC, address and value.
    ///
    /// A stale unconsumed watchpoint hit from a previous plain `step()` run
    /// is discarded at entry.
    ///
    /// Service level matches [`Self::step`]: executed instructions count
    /// into the cumulative stats, a `STOP`ped CPU ends the run early, and a
    /// core panic is caught and surfaced as [`ApiError::Panic`] (so a GUI
    /// driving loop keeps its emu-dead latch semantics).
    pub fn run_until_break(&mut self, max_steps: u64) -> Result<RunOutcome, ApiError> {
        self.run_until_break_interruptible(max_steps, &std::sync::atomic::AtomicBool::new(false))
    }

    /// Like [`Self::run_until_break`], but an external `interrupt` flag ends the
    /// run early (issue #92): a front-end holds the flag *outside* the emulator
    /// lock and raises it (a `pause`) to stop an in-progress run without racing
    /// for the lock. Pass a large `max_steps` for an effectively unbounded run
    /// that only a breakpoint, a `STOP`, or `interrupt` stops. The returned
    /// [`RunOutcome`] has `interrupted == true` when the flag ended it.
    pub fn run_until_break_interruptible(
        &mut self,
        max_steps: u64,
        interrupt: &std::sync::atomic::AtomicBool,
    ) -> Result<RunOutcome, ApiError> {
        self.run_until_break_with(max_steps, interrupt, false, &mut |_, _| false)
    }

    /// Write an SPC700 register: `a`, `x`, `y`, `sp`, `pc`, `psw` (or `p`).
    /// Meant for a stopped SPC700 (a breakpoint or a step): between two of
    /// its instructions.
    pub fn set_spc_register(&mut self, reg: &str, val: u32) -> Result<(), ApiError> {
        let c = &mut self.snes.as_mut().ok_or(ApiError::NoRom)?.apu_real.cpu;
        match reg.to_ascii_lowercase().as_str() {
            "a" => c.a = val as u8,
            "x" => c.x = val as u8,
            "y" => c.y = val as u8,
            "sp" | "s" => c.sp = val as u8,
            "pc" => c.pc = val as u16,
            "psw" | "p" => c.psw.0 = val as u8,
            other => {
                return Err(ApiError::BadArg(format!(
                    "unknown SPC700 register `{other}`"
                )));
            }
        }
        Ok(())
    }

    /// One of Mesen2's SPC700 steps (into, over, out): run until the
    /// SPC700 ends it, a breakpoint fires, or `max_steps` 65C816
    /// instructions elapse. The stop is a [`BreakKind::Step`] hit on the
    /// SPC700, at the instruction the SPC700 stands on.
    pub fn step_spc(&mut self, kind: SpcStepKind, max_steps: u64) -> Result<RunOutcome, ApiError> {
        self.step_spc_interruptible(kind, max_steps, &std::sync::atomic::AtomicBool::new(false))
    }

    /// [`Self::step_spc`] that an external `interrupt` flag ends early.
    pub fn step_spc_interruptible(
        &mut self,
        kind: SpcStepKind,
        max_steps: u64,
        interrupt: &std::sync::atomic::AtomicBool,
    ) -> Result<RunOutcome, ApiError> {
        self.snes
            .as_mut()
            .ok_or(ApiError::NoRom)?
            .apu_real
            .start_step(kind);
        let out = self.run_until_break_interruptible(max_steps, interrupt);
        if let Some(snes) = self.snes.as_mut() {
            snes.apu_real.cancel_step();
        }
        out
    }

    /// Run one step of `kind` (Mesen2's step commands), at full speed. A
    /// breakpoint or break source met on the way stops it first; otherwise
    /// it ends with a [`BreakKind::Step`] hit, or with no hit when
    /// `max_steps` instructions ran out.
    ///
    /// luna runs instructions whole, so there is no CPU-cycle or PPU-cycle
    /// step: the finest step is one instruction.
    pub fn step_kind(&mut self, kind: StepKind, max_steps: u64) -> Result<RunOutcome, ApiError> {
        self.step_kind_interruptible(kind, max_steps, &std::sync::atomic::AtomicBool::new(false))
    }

    /// [`Self::step_kind`] that an external `interrupt` flag (a `pause`)
    /// ends early, as [`Self::run_until_break_interruptible`].
    pub fn step_kind_interruptible(
        &mut self,
        kind: StepKind,
        max_steps: u64,
        interrupt: &std::sync::atomic::AtomicBool,
    ) -> Result<RunOutcome, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let (pc, sp) = (
            (u32::from(snes.cpu.pb) << 16) | u32::from(snes.cpu.pc),
            snes.cpu.sp,
        );
        let (line0, frame0) = (snes.ppu_line, snes.frame_count);
        let op = memory::View(snes).bus_peek(pc, 0);
        // Step over a call: the instruction after it, back at this depth.
        let call_len = match op {
            0x20 | 0xFC => Some(3),
            0x22 => Some(4),
            _ => None,
        };
        let mut left = match kind {
            StepKind::Instructions(n) | StepKind::Scanlines(n) | StepKind::Frames(n) => n,
            _ => 1,
        };
        if left == 0 {
            return Ok(RunOutcome {
                steps: 0,
                hit: None,
                interrupted: false,
            });
        }
        let (mut line, mut frame) = (line0, frame0);
        let mut done = |snes: &Snes, ran: Option<u8>| -> bool {
            let at = (u32::from(snes.cpu.pb) << 16) | u32::from(snes.cpu.pc);
            let mut tick = |moved: bool| {
                if moved {
                    left -= 1;
                }
                left == 0
            };
            match kind {
                StepKind::Into | StepKind::Instructions(_) => tick(true),
                StepKind::Over => match call_len {
                    Some(len) => {
                        let back = (pc & 0xFF_0000) | ((pc + len) & 0xFFFF);
                        at == back && snes.cpu.sp >= sp
                    }
                    None => true,
                },
                StepKind::Out => matches!(ran, Some(0x60 | 0x6B | 0x40)) && snes.cpu.sp > sp,
                StepKind::Scanline | StepKind::Scanlines(_) => {
                    let moved = snes.ppu_line != line;
                    line = snes.ppu_line;
                    tick(moved)
                }
                StepKind::Frame | StepKind::Frames(_) => {
                    let moved = snes.frame_count != frame;
                    frame = snes.frame_count;
                    tick(moved)
                }
            }
        };
        let need_opcode = kind == StepKind::Out;
        self.run_until_break_with(max_steps, interrupt, need_opcode, &mut done)
    }

    /// [`Self::run_until_break_interruptible`] that also stops, with a
    /// [`BreakKind::Step`] hit, when `done` says so after an instruction
    /// (`done(snes, opcode)` gets the machine and the opcode that ran, or
    /// `None` for an interrupt served): the step kinds are built on it.
    fn run_until_break_with(
        &mut self,
        max_steps: u64,
        interrupt: &std::sync::atomic::AtomicBool,
        need_opcode: bool,
        done: &mut dyn FnMut(&Snes, Option<u8>) -> bool,
    ) -> Result<RunOutcome, ApiError> {
        // The flag is the CALLER's: clearing it here wiped a pause that had
        // been raised while this call was still waiting for the emulator
        // lock, so the run then ignored it and could not be stopped at all.
        // Owners clear it when a request starts, before taking the lock.
        if let Some(bp) = self
            .snes
            .as_mut()
            .ok_or(ApiError::NoRom)?
            .breakpoints
            .as_mut()
        {
            bp.take_pending(); // discard stale
        }
        let at = |snes: &Snes| (u32::from(snes.cpu.pb) << 16) | u32::from(snes.cpu.pc);
        let conditions = self.bp_conditions.clone();
        let sources = self.break_sources;
        let forbids = self
            .snes
            .as_ref()
            .and_then(|s| s.breakpoints.as_ref())
            .map(|b| b.forbids())
            .unwrap_or_default();
        // The SPC700's breakpoints live in the APU for this run only, so a
        // plain step never freezes it; the PPU reports its writes only
        // while a watchpoint needs them.
        if let Some(snes) = self.snes.as_mut() {
            let ppu = snes
                .breakpoints
                .as_ref()
                .is_some_and(|b| b.has_ppu_watches());
            let counting = snes.access_counters.is_some();
            snes.ppu.debug_accesses = (ppu || counting).then(Vec::new);
            let exec_on = |cpu| {
                snes.breakpoints
                    .as_ref()
                    .map(|b| b.exec_on(cpu))
                    .unwrap_or_default()
            };
            let spc = exec_on(BreakCpu::Spc);
            let chip = coproc_cpu(&*snes.mapper);
            let chip_exec = chip.map(exec_on).unwrap_or_default();
            let listed = snes
                .breakpoints
                .as_ref()
                .map(|b| b.list())
                .unwrap_or_default();
            // A CPU's forbid ranges ride on its breakpoints' conditions: a
            // match inside one does not freeze the chip.
            let forbids_of = |cpu| -> Vec<(u32, u32, Option<expr::Expression>)> {
                forbids
                    .iter()
                    .filter(|f| f.cpu == cpu && f.space == luna_core::WatchSpace::Bus)
                    .map(|f| (f.lo, f.hi, conditions.get(&f.id).cloned()))
                    .collect()
            };
            let spc_forbids = std::sync::Arc::new(forbids_of(BreakCpu::Spc));
            let condition = |id: u32| {
                let e = conditions.get(&id).cloned();
                (e.is_some() || !spc_forbids.is_empty()).then(|| {
                    let forbids = spc_forbids.clone();
                    let check: luna_apu::SpcCondition =
                        std::sync::Arc::new(move |apu: &luna_apu::Apu, access| {
                            let pc = u32::from(if access.is_some() {
                                apu.instruction_pc()
                            } else {
                                apu.cpu.pc
                            });
                            e.as_ref().is_none_or(|e| expr::spc_holds(e, apu, access))
                                && !forbids.iter().any(|(lo, hi, f)| {
                                    (*lo..=*hi).contains(&pc)
                                        && f.as_ref()
                                            .is_none_or(|f| expr::spc_holds(f, apu, access))
                                })
                        });
                    check
                })
            };
            snes.apu_real.breaks = spc
                .into_iter()
                .map(|(id, pc)| luna_apu::SpcBreak {
                    id,
                    pc: pc as u16,
                    condition: condition(id),
                })
                .collect();
            let chip_forbids = std::sync::Arc::new(chip.map(forbids_of).unwrap_or_default());
            let coproc_condition = |id: u32| {
                let e = conditions.get(&id).cloned();
                (e.is_some() || !chip_forbids.is_empty()).then(|| {
                    let forbids = chip_forbids.clone();
                    let check: luna_core::CoprocCondition = std::sync::Arc::new(
                        move |view: &dyn luna_core::CoprocView, access, oppc| {
                            e.as_ref()
                                .is_none_or(|e| expr::coproc_holds(e, view, access, oppc))
                                && !forbids.iter().any(|(lo, hi, f)| {
                                    (*lo..=*hi).contains(&oppc)
                                        && f.as_ref().is_none_or(|f| {
                                            expr::coproc_holds(f, view, access, oppc)
                                        })
                                })
                        },
                    );
                    check
                })
            };
            if let Some(debug) = snes.mapper.coproc_debug() {
                debug.breaks = chip_exec
                    .into_iter()
                    .map(|(id, pc)| luna_core::CoprocBreak {
                        id,
                        pc,
                        condition: coproc_condition(id),
                    })
                    .collect();
                debug.watches = listed
                    .iter()
                    .filter(|b| Some(b.cpu) == chip && !b.exec && !b.forbid && b.enabled)
                    .map(|b| luna_core::CoprocWatch {
                        id: b.id,
                        lo: b.lo,
                        hi: b.hi,
                        read: b.on_read,
                        write: b.on_write,
                        condition: coproc_condition(b.id),
                    })
                    .collect();
            }
            snes.apu_real.watches = listed
                .into_iter()
                .filter(|b| b.cpu == BreakCpu::Spc && !b.exec && !b.forbid && b.enabled)
                .map(|b| luna_apu::SpcWatch {
                    id: b.id,
                    region: match b.space {
                        luna_core::WatchSpace::Aram => luna_apu::SpcRegion::Ram,
                        luna_core::WatchSpace::Ipl => luna_apu::SpcRegion::Rom,
                        _ => luna_apu::SpcRegion::Bus,
                    },
                    lo: b.lo as u16,
                    hi: b.hi as u16,
                    read: b.on_read,
                    write: b.on_write,
                    condition: condition(b.id),
                })
                .collect();
        }
        let before_step: std::cell::Cell<(bool, bool, u16)> = std::cell::Cell::default();
        let opcode: std::cell::Cell<u8> = std::cell::Cell::default();
        // Marks that fired: shared by the two checks below.
        let marks: std::cell::RefCell<Vec<BreakHit>> = std::cell::RefCell::default();
        // The first hit that passes its condition: a mark is recorded and
        // the run goes on, anything else stops it.
        // The access a 65C816 hit's condition sees.
        let access_of = |view: memory::View<'_>, hit: &BreakHit| {
            let address = hit.addr.unwrap_or(hit.pc);
            expr::ExprAccess {
                value: i64::from(hit.value.unwrap_or_else(|| view.bus_peek(hit.pc, 0))),
                address: i64::from(address),
                memaddress: if hit.space == luna_core::WatchSpace::Bus {
                    view.absolute(address).map_or(-1, |l| i64::from(l.offset))
                } else {
                    i64::from(address)
                },
                write: hit.kind == BreakKind::Write,
                dma: hit.dma,
                dummy: false,
                oppc: i64::from(hit.pc),
            }
        };
        // Whether a 65C816 halt at `hit` falls in a forbid range: the
        // instruction's address (or the memory it resolves to) inside it,
        // and its condition holding.
        let forbidden = |snes: &Snes, hit: &BreakHit| -> bool {
            let view = memory::View(snes);
            forbids.iter().filter(|f| f.cpu == BreakCpu::Snes).any(|f| {
                let at = match f.space {
                    luna_core::WatchSpace::Bus => Some(hit.pc),
                    space => view
                        .absolute(hit.pc)
                        .and_then(|l| (memory_space(l.kind) == Some(space)).then_some(l.offset)),
                };
                at.is_some_and(|a| (f.lo..=f.hi).contains(&a))
                    && conditions
                        .get(&f.id)
                        .is_none_or(|c| expr::evaluate_on(c, &access_of(view, hit), view).holds())
            })
        };
        let decide = |snes: &Snes, hits: Vec<BreakHit>| -> Option<BreakHit> {
            let bp = snes.breakpoints.as_ref()?;
            let view = memory::View(snes);
            for hit in hits {
                if let Some(cond) = conditions.get(&hit.id)
                    && !expr::evaluate_on(cond, &access_of(view, &hit), view).holds()
                {
                    continue;
                }
                // A mark is recorded even inside a forbid range.
                if bp.is_mark(hit.id) {
                    marks.borrow_mut().push(hit);
                    continue;
                }
                if forbidden(snes, &hit) {
                    continue;
                }
                return Some(hit);
            }
            None
        };
        let out = self
            .run_core(
                max_steps,
                Some(interrupt),
                // An exec breakpoint on the CURRENT instruction does not fire at
                // entry (else a resume would never leave it).
                |snes, executed| {
                    // What this step is about to do, for the check after it.
                    before_step.set((snes.cpu.pending_nmi, snes.cpu.pending_irq, snes.ppu_line));
                    if need_opcode {
                        opcode.set(memory::View(snes).bus_peek(at(snes), 0));
                    }
                    if executed == 0 {
                        return None;
                    }
                    let source = |kind| BreakHit {
                        id: BREAK_SOURCE_ID,
                        kind,
                        cpu: BreakCpu::Snes,
                        pc: at(snes),
                        addr: None,
                        value: None,
                        dma: false,
                        space: luna_core::WatchSpace::Bus,
                    };
                    // An interrupt about to be served runs no opcode.
                    let opcodes = sources.brk || sources.cop || sources.wdm || sources.stp;
                    if opcodes && !snes.cpu.pending_nmi && !snes.cpu.pending_irq {
                        let kind = match memory::View(snes).bus_peek(at(snes), 0) {
                            0x00 if sources.brk => Some(BreakKind::Brk),
                            0x02 if sources.cop => Some(BreakKind::Cop),
                            0x42 if sources.wdm => Some(BreakKind::Wdm),
                            0xDB if sources.stp => Some(BreakKind::Stp),
                            _ => None,
                        };
                        if let Some(kind) = kind
                            && !forbidden(snes, &source(kind))
                        {
                            return Some(source(kind));
                        }
                    }
                    let hits = snes.breakpoints.as_ref()?.check_exec(at(snes));
                    if hits.is_empty() {
                        return None;
                    }
                    decide(snes, hits)
                },
                |snes| {
                    let (nmi, irq, line) = before_step.get();
                    let source = |kind| BreakHit {
                        id: BREAK_SOURCE_ID,
                        kind,
                        cpu: BreakCpu::Snes,
                        pc: at(snes),
                        addr: None,
                        value: None,
                        dma: false,
                        space: luna_core::WatchSpace::Bus,
                    };
                    let kind_of = |write: Option<bool>| match write {
                        None => BreakKind::Exec,
                        Some(true) => BreakKind::Write,
                        Some(false) => BreakKind::Read,
                    };
                    let space_of = |id| {
                        snes.breakpoints
                            .as_ref()
                            .and_then(|b| b.list().into_iter().find(|i| i.id == id))
                            .map_or(luna_core::WatchSpace::Bus, |i| i.space)
                    };
                    if let Some(hit) = snes.apu_real.break_hit
                        && hit.id == luna_apu::SPC_STEP_ID
                    {
                        return Some(BreakHit {
                            id: BREAK_SOURCE_ID,
                            kind: BreakKind::Step,
                            cpu: BreakCpu::Spc,
                            pc: u32::from(hit.pc),
                            addr: None,
                            value: None,
                            dma: false,
                            space: luna_core::WatchSpace::Bus,
                        });
                    }
                    if let Some(hit) = snes.apu_real.break_hit {
                        return Some(BreakHit {
                            id: hit.id,
                            kind: kind_of(hit.access.map(|a| a.write)),
                            cpu: BreakCpu::Spc,
                            pc: u32::from(hit.pc),
                            addr: hit.access.map(|a| u32::from(a.addr)),
                            value: hit.access.map(|a| a.value),
                            dma: false,
                            space: space_of(hit.id),
                        });
                    }
                    if let (Some(hit), Some(cpu)) =
                        (snes.mapper.coproc_hit(), coproc_cpu(&*snes.mapper))
                    {
                        return Some(BreakHit {
                            id: hit.id,
                            kind: kind_of(hit.access.map(|a| a.write)),
                            cpu,
                            pc: hit.pc,
                            addr: hit.access.map(|a| a.addr),
                            value: hit.access.map(|a| a.value),
                            dma: false,
                            space: space_of(hit.id),
                        });
                    }
                    let ran = (!nmi && !irq).then(|| opcode.get());
                    if done(snes, ran) {
                        return Some(source(BreakKind::Step));
                    }
                    if nmi && sources.nmi {
                        return Some(source(BreakKind::Nmi));
                    }
                    if irq && !nmi && sources.irq {
                        return Some(source(BreakKind::Irq));
                    }
                    if sources
                        .scanline
                        .is_some_and(|l| line != l && snes.ppu_line == l)
                    {
                        return Some(source(BreakKind::Scanline));
                    }
                    let hits = snes.breakpoints.as_mut()?.take_pending();
                    if hits.is_empty() {
                        return None;
                    }
                    decide(snes, hits)
                },
            )
            .map(|run| RunOutcome {
                steps: run.steps,
                hit: run.stop,
                interrupted: run.interrupted,
            })?;
        let marks = marks.into_inner();
        if let Some(snes) = self.snes.as_mut() {
            snes.apu_real.breaks.clear();
            snes.apu_real.watches.clear();
            if let Some(debug) = snes.mapper.coproc_debug() {
                debug.disarm();
            }
            if snes.access_counters.is_none() {
                snes.ppu.debug_accesses = None;
            }
        }
        if let Some(bp) = self.snes.as_mut().and_then(|s| s.breakpoints.as_mut())
            && out.hit.is_none_or(|h| h.id != BREAK_SOURCE_ID)
        {
            for hit in &marks {
                bp.count_hit(hit.id);
            }
            if let Some(hit) = out.hit {
                bp.count_hit(hit.id);
            }
        }
        Ok(out)
    }

    /// Controlled execution (L10): set a CPU register by name — one of
    /// `a/x/y/sp/dp/pc/pb/db/p` (case-insensitive). Unknown name → `BadArg`.
    pub fn set_cpu_register(&mut self, reg: &str, val: u32) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        let c = &mut snes.cpu;
        match reg.to_ascii_lowercase().as_str() {
            "a" => c.a = val as u16,
            "x" => c.x = val as u16,
            "y" => c.y = val as u16,
            "sp" | "s" => c.sp = val as u16,
            "dp" | "d" => c.dp = val as u16,
            "pc" => c.pc = val as u16,
            "pb" | "k" => c.pb = val as u8,
            "db" | "dbr" => c.db = val as u8,
            "p" => c.p.0 = val as u8,
            "e" => c.e = val != 0,
            other => return Err(ApiError::BadArg(format!("unknown register `{other}`"))),
        }
        Ok(())
    }

    /// Breakpoint (L7): step until an instruction WRITES `addr_full`
    /// (`bank << 16 | offset`), or `max_steps` elapse. Returns the
    /// `(pc, value)` of the writing instruction, or `None` if not hit.
    pub fn run_until_mem_write(
        &mut self,
        addr_full: u32,
        max_steps: u64,
    ) -> Result<Option<(u32, u8)>, ApiError> {
        self.run_until_mem_write_interruptible(
            addr_full,
            max_steps,
            &std::sync::atomic::AtomicBool::new(false),
        )
    }

    /// [`Self::run_until_mem_write`] that an external `interrupt` flag can
    /// end early (returns `Ok(None)`, like an exhausted budget).
    pub fn run_until_mem_write_interruptible(
        &mut self,
        addr_full: u32,
        max_steps: u64,
        interrupt: &std::sync::atomic::AtomicBool,
    ) -> Result<Option<(u32, u8)>, ApiError> {
        self.run_until_mem_access(addr_full, MemEventKind::Write, max_steps, interrupt)
    }

    /// Breakpoint (L7): like [`Self::run_until_mem_write`] but for READS.
    pub fn run_until_mem_read(
        &mut self,
        addr_full: u32,
        max_steps: u64,
    ) -> Result<Option<(u32, u8)>, ApiError> {
        self.run_until_mem_read_interruptible(
            addr_full,
            max_steps,
            &std::sync::atomic::AtomicBool::new(false),
        )
    }

    /// [`Self::run_until_mem_read`] that an external `interrupt` flag can
    /// end early (returns `Ok(None)`, like an exhausted budget).
    pub fn run_until_mem_read_interruptible(
        &mut self,
        addr_full: u32,
        max_steps: u64,
        interrupt: &std::sync::atomic::AtomicBool,
    ) -> Result<Option<(u32, u8)>, ApiError> {
        self.run_until_mem_access(addr_full, MemEventKind::Read, max_steps, interrupt)
    }

    fn run_until_mem_access(
        &mut self,
        addr_full: u32,
        want: MemEventKind,
        max_steps: u64,
        interrupt: &std::sync::atomic::AtomicBool,
    ) -> Result<Option<(u32, u8)>, ApiError> {
        // A temporary watchpoint on exactly this address, consumed through the
        // same guarded loop as `run_until_break` — unlike the previous
        // mem-trace-based implementation, a mem trace the caller enabled
        // survives this call untouched, and a core panic surfaces as `Err`.
        // Mirror folding stays OFF to keep this legacy path's exact-address
        // semantics; other registered breakpoints are skipped over, as before.
        let on_read = matches!(want, MemEventKind::Read);
        let id = self
            .bp_registry()?
            .add_mem(addr_full, addr_full, on_read, !on_read, false, None);
        let mut remaining = max_steps;
        let outcome = loop {
            match self.run_until_break_interruptible(remaining, interrupt) {
                Ok(out) if out.interrupted => break Ok(None),
                Ok(out) => {
                    remaining = remaining.saturating_sub(out.steps);
                    match out.hit {
                        Some(hit) if hit.id == id => {
                            break Ok(Some((hit.pc, hit.value.unwrap_or(0))));
                        }
                        // A hit always costs >= 1 step, so skipping foreign
                        // breakpoints cannot loop forever.
                        Some(_) if remaining > 0 => {}
                        _ => break Ok(None),
                    }
                }
                Err(e) => break Err(e),
            }
        };
        // Always drop the temporary watchpoint, including on the Err path.
        let _ = self.bp_remove(id);
        outcome
    }

    /// Enable APU mailbox (`$2140-$2143`) event logging. Every CPU
    /// read or write of those ports from this point onward is captured
    /// in an in-memory ring buffer that the caller can drain with
    /// [`Emulator::take_mailbox_log`]. Cheap when disabled.
    pub fn enable_mailbox_log(&mut self) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_mailbox_log();
        Ok(())
    }

    /// Take ownership of the accumulated mailbox events, resetting the
    /// buffer to empty. Returns an empty `Vec` if logging is disabled
    /// or no events were captured.
    pub fn take_mailbox_log(&mut self) -> Result<Vec<MailboxEvent>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.take_mailbox_log())
    }

    /// Enable SA-1 MMIO (`$2200-$23FF`) event logging. Every CPU read or
    /// write of an SA-1 register from this point is captured for draining
    /// with [`Emulator::take_sa1_log`]. Cheap when disabled.
    pub fn enable_sa1_log(&mut self) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_sa1_log();
        Ok(())
    }

    /// Take ownership of the accumulated SA-1 MMIO events, resetting the
    /// buffer. Returns an empty `Vec` if logging is disabled.
    pub fn take_sa1_log(&mut self) -> Result<Vec<Sa1LogEvent>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.take_sa1_log())
    }

    /// Enable SA-1-*side* execution logging (the SA-1's own `$2200-$23FF`
    /// accesses with its PC). Complements [`Emulator::enable_sa1_log`].
    /// No-op for non-SA-1 carts.
    pub fn enable_sa1_side_log(&mut self) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_sa1_side_log();
        Ok(())
    }

    /// Drain the SA-1-side execution log (empty if disabled / not SA-1).
    pub fn take_sa1_side_log(&mut self) -> Result<Vec<Sa1SideEvent>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.take_sa1_side_log())
    }

    /// Enable a full SA-1 instruction trace (pre-opcode register snapshot
    /// per SA-1 instruction, capped at `max_events`). No-op for non-SA-1.
    pub fn enable_sa1_trace(&mut self, max_events: usize) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_sa1_trace(max_events);
        Ok(())
    }

    /// Drain the SA-1 instruction trace (empty if disabled / not SA-1).
    pub fn take_sa1_trace(&mut self) -> Result<Vec<Sa1TraceEvent>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.take_sa1_trace())
    }

    /// Enable a per-opcode Super FX (GSU) instruction trace (PC + register
    /// file per opcode), for diffing the GSU stream against a reference.
    pub fn enable_superfx_trace(&mut self, max_events: usize) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_superfx_trace(max_events);
        Ok(())
    }

    /// Drain the Super FX instruction trace (empty if disabled / not GSU).
    pub fn take_superfx_trace(&mut self) -> Result<Vec<SuperFxTraceEvent>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.take_superfx_trace())
    }

    /// Enable the DSP-1 (`µPD77C25`) trace (issue #158): microcode
    /// execution AND the CPU-side DR/SR port traffic in one interleaved
    /// stream, so the command handshake is diagnosable ("did the byte
    /// land before or after RQM cleared?"). Parity with the Super FX and
    /// SA-1 traces.
    pub fn enable_dsp1_trace(
        &mut self,
        max_events: usize,
        ports_only: bool,
    ) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_dsp1_trace(max_events, ports_only);
        Ok(())
    }

    /// Drain the DSP-1 trace (empty if disabled / not a DSP-1 cart).
    pub fn take_dsp1_trace(&mut self) -> Result<Vec<Dsp1TraceEvent>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.take_dsp1_trace())
    }

    /// DSP-1 microcode instructions executed since power-on — the
    /// coproc-liveness counter a harness asserts `>= 1` on, without
    /// enabling a trace. `None` when the cart has no DSP-1. Also exposed
    /// as `dsp1.instructions_executed` in [`Emulator::state`].
    pub fn dsp1_instructions(&self) -> Result<Option<u64>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(snes.dsp1_instructions())
    }

    /// Enable a per-opcode SPC700 instruction trace (PC + registers per
    /// opcode), for diffing the SPC700 stream against a Mesen2 reference
    /// (e.g. the SMRPG/CT Akao CPU↔SPC handshake divergence).
    pub fn enable_spc_trace(&mut self, max_events: usize) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_spc_trace(max_events);
        Ok(())
    }

    /// Drain the SPC700 instruction trace (empty if disabled).
    pub fn take_spc_trace(&mut self) -> Result<Vec<Spc700TraceEvent>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.take_spc_trace())
    }

    /// Diagnostic: the coprocessor's work RAM (Super FX Game Pak RAM) read
    /// directly, bypassing the SNES-side ownership gating that returns
    /// open-bus while the GSU owns it. `None` if the cart has no coproc RAM.
    /// Lets a front-end compare luna's CPU-prepared GSU inputs vs a reference.
    pub fn coproc_ram(&self) -> Result<Option<Vec<u8>>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(snes.mapper.coproc_ram().map(<[u8]>::to_vec))
    }

    /// Battery-backed cartridge SRAM — the raw contents of a `.srm` file.
    /// Empty if the cart has none. Unlike a save-state (in-run snapshot),
    /// this is the cross-run-persistent battery data, for power-cycle tests.
    pub fn sram(&self) -> Vec<u8> {
        self.snes
            .as_ref()
            .map(|s| s.mapper.sram().to_vec())
            .unwrap_or_default()
    }

    /// Load battery SRAM (e.g. read from a `.srm` file). Copies up to the
    /// cartridge's SRAM size.
    pub fn load_sram(&mut self, data: &[u8]) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.mapper.load_sram(data);
        Ok(())
    }

    /// Video region of the loaded cart (NTSC with no ROM): the region a
    /// front-end's "Auto" aspect ratio follows ([`video::AspectRatio::Auto`]).
    pub fn region(&self) -> Region {
        self.snes.as_ref().map_or(Region::Ntsc, |s| s.region)
    }

    /// Nominal display frame rate of the loaded cart's region — NTSC
    /// 60.0988 Hz / PAL 50.007 Hz. Front-ends pace presentation to this so
    /// the emulator runs at real time (defaults to NTSC with no ROM).
    pub fn frame_rate_hz(&self) -> f64 {
        match self.snes.as_ref().map(|s| s.region) {
            Some(luna_cartridge::Region::Pal) => 50.0070,
            _ => 60.0988,
        }
    }

    /// Diagnostic: a full copy of the 128 KiB WRAM (`$7E0000`-`$7FFFFF`).
    /// For byte-level cross-emulator diffing once `wram_page_hashes` has
    /// localised the first diverging frame + page.
    pub fn wram_snapshot(&self) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(snes.wram.to_vec())
    }

    /// Diagnostic: per-page FNV-1a hashes of the 128 KiB WRAM (`$7E0000`-
    /// `$7FFFFF`), one `u64` per `page_size` bytes (default 4 KiB → 32
    /// pages). Frame-aligned (NMI-count) hashing of these is the
    /// confound-free way to bisect a CPU-state divergence vs a reference
    /// emulator: WRAM-at-vblank-N is the same game-frame in both, so the
    /// first diverging page pins the first real divergence — unlike scene-
    /// level windows which the boot-frame offset confounds. `page_size` must
    /// be a power of two that divides `0x20000`.
    pub fn wram_page_hashes(&self, page_size: usize) -> Result<Vec<u64>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let ps = if page_size == 0 { 0x1000 } else { page_size };
        if !ps.is_power_of_two() || 0x2_0000 % ps != 0 {
            return Err(ApiError::BadArg(format!(
                "page_size must be a power of two dividing 0x20000, got {page_size:#x}"
            )));
        }
        Ok(snes.wram.chunks_exact(ps).map(fnv1a_64).collect())
    }

    /// Enable the DMA→VRAM transfer-time trace: every byte an MDMA writes
    /// to `$2118/$2119` is captured as (source A-bus address → VMADD word
    /// → byte) AT transfer time. Lets a coprocessor framebuffer
    /// (Super FX) be checked against the VRAM it produced without the
    /// double-buffer confound of a post-hoc source dump.
    pub fn enable_dma_trace(&mut self, max_events: usize) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.dma.enable_dma_trace(max_events);
        Ok(())
    }

    /// Enable the DSP register-write trace (issue #122): every write to
    /// a `$00-$7F` DSP register is captured with an SPC-cycle timestamp
    /// (counted from this call), up to `max_events`. Answers "did my KON/KOFF sequence reach the
    /// chip in the order I intended?" — invisible in a WAV capture.
    pub fn enable_dsp_trace(&mut self, max_events: usize) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.apu_real.dsp.write_log = Some(luna_apu::dsp::DspWriteLog {
            events: Vec::new(),
            notes: Vec::new(),
            max_events,
            pending: Default::default(),
        });
        snes.apu_real.dsp.trace_cycles = 0;
        snes.apu_real.dsp.trace_frame = snes.frame_count;
        Ok(())
    }

    /// Drain the DSP register-write trace (empty if disabled).
    pub fn take_dsp_trace(&mut self) -> Result<Vec<DspWriteEvent>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(match snes.apu_real.dsp.write_log.as_mut() {
            Some(log) => std::mem::take(&mut log.events),
            None => Vec::new(),
        })
    }

    /// Drain the notes the DSP trace saw: one per voice bit raised by a
    /// `KON` (`$4C`) write, with that voice's `SRCN`, `PITCH`, volumes,
    /// `ADSR1`, `ADSR2` and `GAIN` as they stand when the voice really
    /// starts (the KON delay of the pipeline), the `KON` write's frame and
    /// cycle and the start cycle (empty if the trace is disabled). Notes
    /// still waiting for their start are completed with the registers as
    /// they stand now. Enabled by [`Self::enable_dsp_trace`].
    pub fn take_dsp_notes(&mut self) -> Result<Vec<DspNoteEvent>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.apu_real.dsp.flush_pending_notes();
        Ok(match snes.apu_real.dsp.write_log.as_mut() {
            Some(log) => std::mem::take(&mut log.notes),
            None => Vec::new(),
        })
    }

    /// Drain the DMA→VRAM trace (empty if disabled).
    pub fn take_dma_trace(&mut self) -> Result<Vec<DmaTraceEvent>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.dma.take_dma_trace())
    }

    /// Dump all 64 KB of PPU VRAM (byte-addressed). For diagnosing the
    /// framebuffer DMA → VRAM → display path of coprocessor renderers.
    pub fn vram_bytes(&self) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok((0u32..0x1_0000)
            .map(|a| snes.ppu.vram.peek(a as u16))
            .collect())
    }

    /// All 64 KB of APU audio RAM (ARAM), for diagnosing the SPC700 sound
    /// driver — e.g. comparing the CPU↔SPC700 `$2140-$2143` handshake or
    /// disassembling a stuck driver against a reference.
    pub fn aram_bytes(&self) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(snes.apu_real.aram.to_vec())
    }

    /// Export the current APU state as a 66 048-byte `.spc` sound file
    /// (`SNES-SPC700 Sound File Data v0.30`): the live SPC700 registers,
    /// all 64 KB of ARAM, the 128 DSP registers, and the IPL ROM — the
    /// The S-DSP's raw 128-byte register file (issue #212) — the same
    /// bytes [`Self::export_spc`] embeds in the `.spc` blob, without
    /// building it. Read-only, no side effects. Index by register
    /// address (`$0C` = MVOLL, `$6C` = FLG, `$7D` = EDL, `$x0-$x7` =
    /// per-voice, …).
    pub fn dsp_registers(&self) -> Result<[u8; 128], ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(snes.apu_real.dsp.registers)
    }

    /// exact snapshot any SPC player needs to resume playback. Capture it
    /// once the game's music driver is running (step far enough in, and
    /// inject Start to pass title screens). A minimal ID666 text tag is
    /// filled from the cartridge title.
    pub fn export_spc(&self) -> Result<Vec<u8>, ApiError> {
        // Null-pad a UTF-8 string into a fixed-width ID666 text field.
        fn put_text(dst: &mut [u8], s: &str) {
            let n = s.len().min(dst.len());
            dst[..n].copy_from_slice(&s.as_bytes()[..n]);
        }

        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let apu = &snes.apu_real;
        let mut buf = vec![0u8; 0x1_0200];
        // 0x00: 33-byte signature, then 0x1A 0x1A.
        buf[0x00..0x21].copy_from_slice(b"SNES-SPC700 Sound File Data v0.30");
        buf[0x21] = 0x1A;
        buf[0x22] = 0x1A;
        buf[0x23] = 0x1A; // ID666 tag present (text format)
        buf[0x24] = 30; // minor version

        // 0x25: SPC700 register file at the dump moment.
        let c = &apu.cpu;
        buf[0x25..0x27].copy_from_slice(&c.pc.to_le_bytes());
        buf[0x27] = c.a;
        buf[0x28] = c.x;
        buf[0x29] = c.y;
        buf[0x2A] = c.psw.0;
        buf[0x2B] = c.sp;
        // 0x2C..0x2E reserved (zero).

        // 0x2E: ID666 text tag.
        let title = self.rom_info.as_ref().map_or("", |r| r.title.trim_end());
        put_text(&mut buf[0x2E..0x4E], title); // song title
        put_text(&mut buf[0x4E..0x6E], title); // game title
        put_text(&mut buf[0x6E..0x7E], "luna"); // dumper
        put_text(&mut buf[0xA9..0xAC], "180"); // seconds before fade
        put_text(&mut buf[0xAC..0xB1], "10000"); // fade length (ms)
        // 0xD2 emulator used: 0 = unknown.

        // 0x100: 64 KB ARAM. 0x10100: 128 DSP registers.
        buf[0x100..0x1_0100].copy_from_slice(&apu.aram[..]);
        buf[0x1_0100..0x1_0180].copy_from_slice(&apu.dsp.registers);
        // 0x10180..0x101C0 unused. 0x101C0: 64-byte IPL ROM.
        buf[0x1_01C0..0x1_0200].copy_from_slice(&luna_cpu_spc700::IPL_ROM);
        Ok(buf)
    }

    /// Enable per-instruction CPU tracing. Every subsequent
    /// [`Emulator::step`] / [`Emulator::step_until_frame`] tick
    /// captures a register-file snapshot until `max_events` events
    /// have been recorded. Drain with [`Emulator::take_cpu_trace_log`].
    pub fn enable_cpu_trace(&mut self, max_events: usize) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_cpu_trace(max_events);
        Ok(())
    }

    /// Take ownership of the accumulated CPU trace events.
    pub fn take_cpu_trace_log(&mut self) -> Result<Vec<CpuTraceEvent>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.take_cpu_trace_log())
    }

    /// Current cumulative instruction count since the last reset /
    /// rom-load. Used by the CLI to gate "start tracing at instr N".
    #[must_use]
    pub const fn instructions_executed(&self) -> u64 {
        self.instructions_executed
    }

    /// Enable per-access memory tracing. Every CPU bus read/write
    /// from this point matching `bank_filter` (or every access when
    /// `None`) is captured into the log until `max_events` is
    /// Start collecting the distinct GSU PCs executed (`OpenSNES` R3), so
    /// a coverage tool can count `.sfx` code. No-op without a GSU.
    pub fn enable_gsu_pc_set(&mut self) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.mapper.enable_superfx_pc_set();
        Ok(())
    }

    /// The GSU PCs executed since collection was enabled, sorted.
    ///
    /// A separate set from [`Self::profile_pcs`] on purpose: a GSU PC and a
    /// 65816 PC can be the same number and mean different code, so a
    /// coverage tool must not union them blindly.
    pub fn gsu_pc_set(&self) -> Result<Vec<u32>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(snes.mapper.superfx_pc_set().unwrap_or_default())
    }

    /// Cumulative SA-1 accounting since power-on (`OpenSNES` R5), or `None`
    /// without an SA-1. Diff two readings to measure a window.
    pub fn sa1_stats(&self) -> Result<Option<Sa1Stats>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(snes.mapper.sa1_stats())
    }

    /// Drain the Super FX job records — one per GO→STOP (`OpenSNES` R3).
    ///
    /// A renderer's frame budget is measured per job, not per frame: a
    /// frame may run several, and `stall_cycles` separates "the job was
    /// slow" from "the job was blocked waiting for the CPU to hand the
    /// cartridge back", which a total cannot.
    pub fn take_gsu_jobs(&mut self) -> Result<Vec<SuperFxJob>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.mapper.take_superfx_jobs().unwrap_or_default())
    }

    /// Start capturing CPU cartridge accesses made while the Super FX owns
    /// the bus (`OpenSNES` R2).
    ///
    /// The access itself is already faithful — ROM reads return the busy
    /// vector, Game Pak RAM reads open bus — and `gsu.bus_violations`
    /// counts them without this. What the capture adds is the PC, frame and
    /// line of each one: which routine forgot, not merely that one did.
    pub fn enable_gsu_bus_trace(&mut self, max_events: usize) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_gsu_bus_trace(max_events);
        Ok(())
    }

    /// Drain the capture: `(events, seen)`, where `seen` counts every
    /// access including those dropped once `max_events` was reached.
    pub fn take_gsu_bus_trace(&mut self) -> Result<(Vec<GsuBusEvent>, u64), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.take_gsu_bus_trace())
    }

    /// reached. Drain with [`Emulator::take_mem_trace_log`].
    pub fn enable_mem_trace(
        &mut self,
        max_events: usize,
        bank_filter: Option<u8>,
        offset_filter: Option<(u16, u16)>,
    ) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_mem_trace(max_events, bank_filter, offset_filter);
        Ok(())
    }

    /// [`Self::enable_mem_trace`] with the full filter set (issue #226):
    /// bank, offset range, an explicit offset list, writes-only. Every
    /// event carries its [`MemOrigin`] — DMA / HDMA writes to the B-bus
    /// (`$21xx`) and the A-bus land in the same stream as CPU accesses,
    /// stamped with the burst / line start clock and the PC of the
    /// instruction whose access ran them.
    pub fn enable_mem_trace_filtered(
        &mut self,
        max_events: usize,
        filter: MemTraceFilter,
    ) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_mem_trace_filtered(max_events, filter);
        Ok(())
    }

    /// Take ownership of the accumulated memory access events.
    pub fn take_mem_trace_log(&mut self) -> Result<Vec<MemTraceEvent>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.take_mem_trace_log())
    }

    /// Enable capture of `$21FC` Nocash-TTY writes (the SDK debug channel
    /// behind `SNES_NOCASH` / `SNES_ASSERT`). A headless harness can then read
    /// the program's own log / assertion output without a GUI debugger.
    pub fn enable_nocash_log(&mut self) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_nocash_log();
        Ok(())
    }

    /// Drain the captured `$21FC` Nocash byte stream.
    pub fn take_nocash_log(&mut self) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.take_nocash_log())
    }

    /// Enable capture of `WDM` (`$42`) executions — the SDK breakpoint /
    /// assert channel (`SNES_ASSERT` → `WDM $00`). Complements the `$21FC`
    /// Nocash log: `$21FC` carries text, `WDM` carries the binary
    /// "assertion fired here" signal `(pc_full, operand)`.
    pub fn enable_wdm_log(&mut self) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.cpu.enable_wdm_log();
        Ok(())
    }

    /// Start the per-PC profiler (issue #227): from now on every step
    /// credits its master cycles — bus + internal cycles plus the DMA /
    /// HDMA / refresh stalls charged during it — to the instruction's
    /// address. Restarting empties it. Off until called; `load_rom`
    /// turns it off.
    pub fn enable_profile(&mut self) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.enable_profile();
        self.profile_frames.clear();
        self.profile_frames_done = 0;
        self.profile_series.clear();
        self.profile_worst.clear();
        self.profile_worst_keep = 0;
        Ok(())
    }

    /// [`Self::enable_profile`], keeping the per-symbol rows of the `n`
    /// heaviest frames (by `active_mclk`) for the report's `worst_frames`
    /// (issue #270): the answer to "what was running in the frame that
    /// overran", which the per-symbol maxima cannot give because they do
    /// not fall on the same frame.
    pub fn enable_profile_worst(&mut self, n: usize) -> Result<(), ApiError> {
        self.enable_profile()?;
        self.profile_worst_keep = n;
        Ok(())
    }

    /// Stop the profiler and drop its samples.
    pub fn disable_profile(&mut self) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        snes.disable_profile();
        self.profile_frames.clear();
        self.profile_frames_done = 0;
        self.profile_series.clear();
        self.profile_worst.clear();
        Ok(())
    }

    /// The row a profiled PC folds onto. A PC executing from RAM goes to the
    /// label of the routine the `.sym` links there (the PC and the label
    /// both in one of its `[ramsections]`: a game's RAM-resident routines
    /// are named); in no such section (code copied at run time onto the
    /// stack, say) it goes to its own `[code in RAM]` page row, since a data
    /// label near it says nothing about code. Any other PC goes to the
    /// nearest loaded `.sym` label at or below it in the same bank — and,
    /// for a PC in ROM, in the banks that mirror it, never a RAM label —
    /// else its 256-byte page.
    fn profile_key(syms: Option<&SymbolTable>, pc: u32) -> (String, u32) {
        if let Some(page) = ram_page(pc) {
            if let Some((name, addr)) = syms.and_then(|t| t.ram_code_label(pc)) {
                return (name.to_string(), addr);
            }
            return (
                format!("[code in RAM] ${:02X}:{:04X}", page >> 16, page & 0xFFFF),
                page,
            );
        }
        syms.and_then(|t| {
            t.nearest_label(pc)
                .map(|(name, addr)| (name.to_string(), addr))
        })
        .unwrap_or_else(|| {
            let page = pc & 0x00FF_FF00;
            (
                format!("${:02X}:{:04X} (no symbol)", page >> 16, page & 0xFFFF),
                page,
            )
        })
    }

    /// Fold the profiler's completed frames onto rows (`OpenSNES` R-B):
    /// each frame's per-PC cost sums per row, then feeds that row's
    /// max / sum. Cheap when profiling is off.
    fn fold_profile_frames(&mut self) {
        let Some(snes) = self.snes.as_mut() else {
            return;
        };
        if snes.profile.is_none() {
            return;
        }
        let frames = snes.take_profile_frames();
        // Both drains stop at the frame in progress, so they cover the
        // same frames.
        let times = snes.take_profile_frame_times();
        let first_new = self.profile_series.len();
        self.profile_series
            .extend(times.iter().map(ProfileFrame::from));
        let syms = self.symbols.as_ref();
        let mut per_row: std::collections::HashMap<(String, u32), u64> =
            std::collections::HashMap::new();
        for (frame, costs) in frames {
            per_row.clear();
            for (pc, mclk) in costs {
                *per_row.entry(Self::profile_key(syms, pc)).or_default() += mclk;
            }
            // Keep this frame's rows if it is among the heaviest so far.
            if self.profile_worst_keep > 0
                && let Some(time) = self.profile_series[first_new..]
                    .iter()
                    .find(|t| t.frame == frame)
            {
                let lightest = self
                    .profile_worst
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, w)| w.time.active_mclk)
                    .map(|(i, w)| (i, w.time.active_mclk));
                let full = self.profile_worst.len() >= self.profile_worst_keep;
                if !full || lightest.is_some_and(|(_, m)| time.active_mclk > m) {
                    let mut entries: Vec<ProfileFrameRow> = per_row
                        .iter()
                        .map(|((symbol, addr), &mclk)| ProfileFrameRow {
                            symbol: symbol.clone(),
                            addr: *addr,
                            mclk,
                        })
                        .collect();
                    entries.sort_by(|a, b| b.mclk.cmp(&a.mclk).then(a.addr.cmp(&b.addr)));
                    let worst = ProfileWorstFrame {
                        time: *time,
                        entries,
                    };
                    match lightest {
                        Some((i, _)) if full => self.profile_worst[i] = worst,
                        _ => self.profile_worst.push(worst),
                    }
                }
            }
            for (key, mclk) in per_row.drain() {
                let acc = self.profile_frames.entry(key).or_default();
                if mclk > acc.max {
                    acc.max = mclk;
                    acc.max_frame = frame;
                }
                acc.sum = acc.sum.saturating_add(mclk);
                acc.frames += 1;
            }
            self.profile_frames_done += 1;
        }
    }

    /// Every 24-bit PC at which the profiler has credited an instruction
    /// since it was enabled, sorted ascending and deduplicated — the
    /// executed-PC set a code-coverage tool folds onto lines (`OpenSNES` R-C).
    /// Does not drain the profiler. Errors if profiling is off.
    pub fn profile_pcs(&self) -> Result<Vec<u32>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let prof = snes
            .profile
            .as_ref()
            .ok_or_else(|| ApiError::BadArg("profiling is not enabled".into()))?;
        let mut pcs: Vec<u32> = prof
            .samples
            .iter()
            .filter(|(_, s)| s.instructions > 0)
            .map(|(&pc, _)| pc)
            .collect();
        pcs.sort_unstable();
        Ok(pcs)
    }

    /// Take the raw per-PC samples (the profiler stays on, emptied).
    pub fn take_profile_raw(&mut self) -> Result<Profile, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.take_profile())
    }

    /// Take the profile folded by symbol (issue #227): each PC goes to the
    /// nearest loaded `.sym` label at or below it in the same bank
    /// (`c0:8afc` `HiROM` labels match code running in bank `$C0`; a `LoROM`
    /// label in `$00-$3F` also catches the `FastROM` mirror in `$80-$BF`
    /// and vice versa); PCs no label covers fold onto their 256-byte
    /// page. Rows come heaviest `mclk` first. Empties the profiler.
    pub fn take_profile(&mut self) -> Result<ProfileReport, ApiError> {
        self.fold_profile_frames();
        let raw = self.take_profile_raw()?;
        let frames_done = std::mem::take(&mut self.profile_frames_done);
        let mut per_frame = std::mem::take(&mut self.profile_frames);
        let syms = self.symbols.as_ref();
        let mut folded: std::collections::HashMap<(String, u32), (ProfileSample, u32)> =
            std::collections::HashMap::new();
        for (&pc, s) in &raw.samples {
            let key = Self::profile_key(syms, pc);
            let slot = folded.entry(key).or_default();
            slot.0.instructions += s.instructions;
            slot.0.mclk += s.mclk;
            slot.0.idle_mclk += s.idle_mclk;
            slot.1 += 1;
        }
        let total_mclk = raw.total_mclk();
        let instructions = raw.samples.values().map(|s| s.instructions).sum();
        let mut entries: Vec<ProfileEntry> = folded
            .into_iter()
            .map(|((symbol, addr), (s, pcs))| {
                let per_frame = per_frame
                    .remove(&(symbol.clone(), addr))
                    .filter(|acc| acc.frames > 0)
                    .map(|acc| ProfilePerFrame {
                        max: acc.max,
                        max_frame: acc.max_frame,
                        mean: acc.sum / frames_done.max(1),
                        frames: acc.frames,
                    });
                ProfileEntry {
                    symbol,
                    addr,
                    instructions: s.instructions,
                    mclk: s.mclk,
                    idle_mclk: s.idle_mclk,
                    pct: if total_mclk == 0 {
                        0.0
                    } else {
                        s.mclk as f64 * 100.0 / total_mclk as f64
                    },
                    wram: ram_page(addr).is_some(),
                    pcs,
                    per_frame,
                }
            })
            .collect();
        entries.sort_by(|a, b| b.mclk.cmp(&a.mclk).then(a.addr.cmp(&b.addr)));
        let mut worst_frames = std::mem::take(&mut self.profile_worst);
        worst_frames.sort_by(|a, b| {
            b.time
                .active_mclk
                .cmp(&a.time.active_mclk)
                .then(a.time.frame.cmp(&b.time.frame))
        });
        Ok(ProfileReport {
            total_mclk,
            instructions,
            frames: frames_done,
            entries,
            frame_series: std::mem::take(&mut self.profile_series),
            worst_frames,
        })
    }

    /// Drain the captured `WDM` events as `(pc_full, operand)` per hit.
    pub fn take_wdm_log(&mut self) -> Result<Vec<(u32, u8)>, ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        Ok(snes.cpu.take_wdm_log())
    }

    /// Direct read of the SPC700's ARAM. Read-only, no bus side
    /// effects. `count` up to `0x10000` reads the whole 64 KB in one
    /// call (larger values are clamped — the address space wraps).
    pub fn peek_aram(&self, offset: u16, count: u32) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let count = count.min(0x1_0000);
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            out.push(snes.apu_real.aram[offset.wrapping_add(i as u16) as usize]);
        }
        Ok(out)
    }

    /// Direct read of PPU VRAM. `offset` is a *byte* address (0..0xFFFF
    /// — VRAM is 64 KB), `count` how many consecutive bytes to read —
    /// up to `0x10000` for the whole VRAM in one call (larger values are
    /// clamped; the address space wraps). Read-only, no bus side effects.
    pub fn peek_vram(&self, offset: u16, count: u32) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let count = count.min(0x1_0000);
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            out.push(snes.ppu.vram.peek(offset.wrapping_add(i as u16)));
        }
        Ok(out)
    }

    /// All 256 CGRAM entries as raw BGR555 words (index 0 = backdrop).
    /// Cheap, read-only — the Palette Viewer's per-frame source, avoiding
    /// the full `state()` VRAM occupancy scan.
    pub fn peek_cgram(&self) -> Result<Vec<u16>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok((0..256u16).map(|i| snes.ppu.cgram.color(i as u8)).collect())
    }

    /// All 544 OAM bytes (512-byte low table + 32-byte high table) as raw
    /// bytes (issue #89). Cheap, read-only — the same bytes `state().ppu.
    /// oam_full` exposes, without the rest of the `state()` snapshot. The
    /// per-frame source for a sprite/OAM viewer.
    pub fn peek_oam(&self) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok((0..0x220u16).map(|i| snes.ppu.oam.peek(i)).collect())
    }

    /// The byte the PPU holds of the write-only register `reg` (`$2100`-
    /// `$2133`), as the game last wrote it: no side effect, no open bus.
    ///
    /// Supported: `$2100` INIDISP, `$2101` OBSEL, `$2105` BGMODE, `$2106`
    /// MOSAIC, `$211A` M7SEL, `$2123`-`$212B` (W12SEL, W34SEL, WOBJSEL,
    /// WH0-WH3, WBGLOG, WOBJLOG), `$212C`-`$212F` (TM, TS, TMW, TSW),
    /// `$2130` CGWSEL, `$2131` CGADSUB, `$2133` SETINI. The others are
    /// refused: the PPU does not keep their byte (VRAM/OAM/CGRAM ports,
    /// `$2107`-`$2110` decoded into bases and scrolls, the Mode-7 pairs,
    /// `$2132` COLDATA split per channel), or it is read-only.
    pub fn peek_ppu_register(&self, reg: u16) -> Result<u8, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        let p = &snes.ppu;
        Ok(match reg {
            0x2100 => p.inidisp,
            0x2101 => p.obsel,
            0x2105 => p.bgmode,
            0x2106 => p.mosaic,
            0x211A => p.m7sel,
            0x2123 => p.w12sel,
            0x2124 => p.w34sel,
            0x2125 => p.wobjsel,
            0x2126 => p.wh0,
            0x2127 => p.wh1,
            0x2128 => p.wh2,
            0x2129 => p.wh3,
            0x212A => p.wbglog,
            0x212B => p.wobjlog,
            0x212C => p.tm,
            0x212D => p.ts,
            0x212E => p.tmw,
            0x212F => p.tsw,
            0x2130 => p.cgwsel,
            0x2131 => p.cgadsub,
            0x2133 => p.setini,
            _ => {
                return Err(ApiError::BadArg(format!(
                    "PPU register ${reg:04X} is not one the PPU keeps as a byte; \
                     supported: {PPU_REGISTERS_SUPPORTED}"
                )));
            }
        })
    }

    /// `count` consecutive write-only PPU registers from `first`, one byte
    /// each ([`Emulator::peek_ppu_register`]); the first one the PPU does
    /// not keep as a byte refuses the whole read.
    pub fn peek_ppu_registers(&self, first: u16, count: u32) -> Result<Vec<u8>, ApiError> {
        (0..count)
            .map(|i| {
                let reg = u16::try_from(u32::from(first) + i).map_err(|_| {
                    ApiError::BadArg(format!("PPU register ${first:04X}+{count} runs past $FFFF"))
                })?;
                self.peek_ppu_register(reg)
            })
            .collect()
    }

    /// Render BG `bg_idx` (0..3)'s full tilemap to an RGBA image for the
    /// GUI Tilemap Viewer. Debug render — ignores scroll/priority/blank,
    /// shows raw palette colours, but honours per-tile flip + bases. In
    /// Mode 7 `bg_idx` is ignored and the 128×128 field is rendered.
    pub fn render_tilemap_rgba(&self, bg_idx: usize) -> Result<TilemapImage, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(luna_ppu::render_bg_tilemap(&snes.ppu, bg_idx))
    }

    /// PNG-encode BG `bg_idx`'s tilemap (the [`render_tilemap_rgba`]
    /// image). For `luna assets-dump` / a tilemap viewer's "export".
    ///
    /// [`render_tilemap_rgba`]: Self::render_tilemap_rgba
    pub fn render_tilemap_png(&self, bg_idx: usize) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        tilemap_to_png(&luna_ppu::render_bg_tilemap(&snes.ppu, bg_idx))
    }

    /// PNG of the whole 64 KB of VRAM decoded as a 16-wide tile sheet at
    /// `bpp` (2/4/8) using CGRAM sub-palette `palette_row`. An asset rip
    /// of every tile currently loaded.
    pub fn render_vram_tiles_png(&self, bpp: u8, palette_row: u8) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        tilemap_to_png(&luna_ppu::render_vram_tiles(&snes.ppu, bpp, palette_row))
    }

    /// PNG of the 256-colour CGRAM as a 16×16 swatch grid (`cell` px per
    /// swatch).
    pub fn render_palette_png(&self, cell: u32) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        tilemap_to_png(&luna_ppu::render_cgram_palette(&snes.ppu, cell))
    }

    /// PNG sprite sheet: all 128 OAM sprites decoded at native size with
    /// their OBJ palettes, transparent where index 0. RGBA (with alpha).
    pub fn render_sprite_sheet_png(&self) -> Result<Vec<u8>, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        tilemap_to_png(&luna_ppu::render_obj_sheet(&snes.ppu))
    }

    /// The BG `bg_idx` bits-per-pixel for the current BGMODE (2/4/8; 0 if
    /// the layer is disabled in this mode). Lets a consumer pick a
    /// sensible default `bpp` for [`render_vram_tiles_png`].
    ///
    /// [`render_vram_tiles_png`]: Self::render_vram_tiles_png
    pub fn bg_bpp(&self, bg_idx: usize) -> Result<u8, ApiError> {
        let snes = self.snes.as_ref().ok_or(ApiError::NoRom)?;
        Ok(luna_ppu::bg_bpp(snes.ppu.bgmode, bg_idx))
    }
}

/// PNG-encode a [`TilemapImage`]'s RGBA buffer (with alpha — sprite
/// sheets carry transparency).
fn tilemap_to_png(img: &TilemapImage) -> Result<Vec<u8>, ApiError> {
    let buf = image::RgbaImage::from_raw(img.width, img.height, img.rgba.clone())
        .expect("rgba length matches width*height*4");
    let mut out = Vec::new();
    image::DynamicImage::from(buf)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)?;
    Ok(out)
}

/// PNG-encode a row-major **RGB** buffer of `width × height` pixels — for
/// a front-end that composes its own picture out of rendered frames.
pub fn encode_png_rgb(width: u32, height: u32, rgb: Vec<u8>) -> Result<Vec<u8>, ApiError> {
    let buf = image::RgbImage::from_raw(width, height, rgb).ok_or_else(|| {
        ApiError::BadArg(format!(
            "an RGB picture of {width}x{height} needs {} bytes",
            u64::from(width) * u64::from(height) * 3
        ))
    })?;
    let mut out = Vec::new();
    image::DynamicImage::from(buf)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)?;
    Ok(out)
}

const fn default_cpu_state() -> CpuState {
    CpuState {
        a: 0,
        x: 0,
        y: 0,
        sp: 0,
        pc: 0,
        pb: 0,
        db: 0,
        dp: 0,
        p: 0,
        e: false,
        stopped: false,
        waiting: false,
        sp_min: None,
    }
}

const fn default_ppu_state() -> PpuState {
    PpuState {
        rendering: true,
        inidisp: 0,
        bgmode: 0,
        vram_addr_words: 0,
        inidisp_write_count: 0,
        backdrop: 0,
        obsel: 0,
        vram_non_zero: 0,
        cgram_non_zero: 0,
        oam_non_zero: 0,
        oam_low_excerpt: Vec::new(),
        oam_high_excerpt: Vec::new(),
        tm: 0,
        ts: 0,
        tmw: 0,
        tsw: 0,
        cgwsel: 0,
        cgadsub: 0,
        coldata_r: 0,
        coldata_g: 0,
        coldata_b: 0,
        setini: 0,
        w12sel: 0,
        w34sel: 0,
        wobjsel: 0,
        wbglog: 0,
        wobjlog: 0,
        windows: [0; 4],
        bgs: [BgInfo {
            tilemap_addr_words: 0,
            char_addr_words: 0,
            h_scroll: 0,
            v_scroll: 0,
            tilemap_size: 0,
        }; 4],
        cgram: Vec::new(),
        oam_full: Vec::new(),
        mosaic: 0,
        m7sel: 0,
        m7a: 0,
        m7b: 0,
        m7c: 0,
        m7d: 0,
        m7x: 0,
        m7y: 0,
        m7_hofs: 0,
        m7_vofs: 0,
        mpy: 0,
        stat77: 0,
        stat78: 0,
        ophct: 0,
        opvct: 0,
    }
}

const fn default_cpu_regs_state() -> CpuRegsState {
    CpuRegsState {
        nmitimen: 0,
        hvbjoy: 0,
        nmi_flag: false,
        irq_flag: false,
        wrio: 0,
        wrmpya: 0,
        wrmpyb: 0,
        wrdiv: 0,
        wrdvdd: 0,
        htime: 0,
        vtime: 0,
        rdmpy: 0,
        rddiv: 0,
        joy1: 0,
        joy2: 0,
        memsel: 0,
    }
}

const fn default_dma_state() -> DmaState {
    DmaState {
        channels: [DmaChannelState {
            params: 0,
            bbad: 0,
            a_addr: 0,
            a_bank: 0,
            das: 0,
            dasb: 0,
            a2a: 0,
            ntlr: 0,
        }; 8],
        mdmaen: 0,
        hdmaen: 0,
    }
}

const fn default_scheduler_state() -> SchedulerState {
    SchedulerState {
        ppu_line: 0,
        mcycles_in_line: 0,
        frame_count: 0,
        nmis_serviced: 0,
        last_nmi_frame: None,
    }
}

fn default_apu_state() -> ApuState {
    ApuState {
        spc_pc: 0,
        spc_stopped: false,
        past_iplrom: false,
        to_cpu_ports: [0; 4],
        to_spc_ports: [0; 4],
        mvol_l: 0,
        mvol_r: 0,
        kon: 0,
        endx: 0,
        active_voices: 0,
        audio_queue_len: 0,
        last_audio_sample: (0, 0),
        dsp_regs: vec![0; 128],
        dir_excerpt: vec![0; 64],
        voice_active: [false; 8],
        voice_phase: std::array::from_fn(|_| "Off".to_string()),
        voice_envelope: [0; 8],
        voice_block_addr: [0; 8],
        voice_brr_dump: vec![vec![0; 36]; 8],
        voice_brr_history: vec![vec![0; 4]; 8],
        voice_pitch_acc: [0; 8],
        dsp: DspState {
            voices: (0..8)
                .map(|i| DspVoiceState {
                    index: i,
                    keyed_on: false,
                    vol_l: 0,
                    vol_r: 0,
                    pitch: 0,
                    srcn: 0,
                    adsr1: 0,
                    adsr2: 0,
                    gain: 0,
                    envx: 0,
                    outx: 0,
                    envelope: 0,
                    envelope_phase: "Off".to_string(),
                    brr_addr: 0,
                    pitch_acc: 0,
                })
                .collect(),
            mvol_l: 0,
            mvol_r: 0,
            evol_l: 0,
            evol_r: 0,
            efb: 0,
            kon: 0,
            koff: 0,
            flg: 0,
            endx: 0,
            pmon: 0,
            non: 0,
            eon: 0,
            dir: 0,
            esa: 0,
            edl: 0,
        },
    }
}

fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&'static str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "(unknown panic payload)".to_string()
    }
}

// =============================================================================
// Tests
// =============================================================================

#[cfg(test)]
mod tests;
