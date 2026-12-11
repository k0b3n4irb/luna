//! MCP server for Luna — wraps `luna-api::Emulator` and exposes its
//! methods as MCP tools via [`rmcp`].
//!
//! Designed so Claude (or any MCP-aware client) can drive the
//! emulator end-to-end:
//!
//! - `load_rom { path }` → loads a cartridge, returns its metadata.
//! - `reset` → power-on reset.
//! - `step { count }` → advance the CPU N instructions.
//! - `step_until_frame { max_steps }` → advance to the next PPU
//!   frame boundary or hit the cap.
//! - `state` → JSON snapshot of every observable bit of emulator
//!   state (CPU regs, PPU regs + occupancy, APU/SPC, scheduler).
//! - `screenshot { force_display? }` → PNG of the current
//!   framebuffer, returned base64-encoded so MCP clients can render
//!   it inline.
//! - `drain_audio { max }` → consume up to N stereo (i16,i16)
//!   samples from the APU queue, returned as a flat
//!   `[l0, r0, l1, r1, …]` array.
//! - `peek_memory { bank, offset, count }` → read through the bus.
//! - `peek_aram { offset, count }` → direct SPC700 ARAM read.
//! - `peek_vram { offset, count }` → direct VRAM read.
//! - `poke_memory { bank, offset, data }` → inject WRAM bytes.
//! - `search_memory { pattern }` → find a byte pattern in WRAM.
//! - `run_until_pc { pc, max_steps }` → step to a target PC.
//! - `inject_interrupt_at { kind, address|symbol, hit, max_frames }` → run to
//!   an arrival and force an NMI / IRQ before it.
//! - `race_sweep { from, to, kinds?, until_pc|until_frame, compare, … }` → force an
//!   interrupt before each instruction of a range and compare the outcome.
//! - `run_until_gsu_stop` / `run_until_gsu_go { max_steps }` → step to a
//!   Super FX job boundary.
//! - `set_cpu_register { reg, val }` → set a CPU register.
//!
//! Interactive-debugger surface (issue #65 / epic #63 — feeds the
//! `OpenSNES` snesdbg-retirement workflows):
//!
//! - `disasm_cpu { addr?, lines?, m8?, x8? }` → 65C816 disassembly
//!   (defaults: live PC + live M/X widths).
//! - `disasm_spc { addr?, lines? }` → SPC700 disassembly (default:
//!   live SPC PC).
//! - `save_state` / `load_state { state_base64 }` → full-machine
//!   save-state round-trip (versioned, ROM-hash-guarded).
//! - `peek_cgram` → all 256 CGRAM BGR555 words.
//! - `render_tilemap { bg }` / `render_vram_tiles { bpp?, palette_row? }`
//!   / `render_palette { cell? }` / `render_sprite_sheet` → debug PNGs,
//!   base64-encoded.
//! - `enable_cpu_trace { max_events }` / `take_cpu_trace` → per-
//!   instruction CPU trace ring.
//! - `enable_mem_trace { max_events, bank?, lo?, hi?, offsets?, writes_only? }` /
//!   `take_mem_trace` → per-bus-access memory trace with filters.
//! - `set_mouse { dx, dy, buttons }` / `set_superscope { x, y, buttons }`
//!   → pointer-device input.
//! - `enable_profile` / `take_profile` → master cycles per symbol (issue #227).
//! - `enable_hw_strict` / `take_hw_faults` → the hardware strict journal
//!   (what a real console would refuse or corrupt, rules R1-R6, R8-R13).
//! - `enable_vram_provenance` / `take_vram_provenance` → the sprite tiles the
//!   picture draws that no write filled (S1) or that were uploaded under
//!   another OBSEL layout (S4), with the write that last touched each.
//! - `enable_nocash_log` / `take_nocash_log` and `enable_wdm_log` /
//!   `take_wdm_log` → the SDK assert/log channels ($21FC Nocash TTY
//!   text + WDM assert hits).
//!
//! Transport is stdio ([`serve_stdio_with`]), the only one implemented.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use base64::Engine;
use luna_api::{
    ApiError, Emulator, EmulatorState, InputCaptureEntry, RomInfo, input_capture_to_script,
};
use rmcp::{
    ErrorData, ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    schemars,
    transport::io::stdio,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

/// MCP service wrapper around a single-process Luna `Emulator`.
///
/// All tools take a shared `Arc<Mutex<Emulator>>` lock for the
/// duration of the call. That's fine for the stdio transport (one
/// client at a time); a multi-client HTTP transport would need a
/// per-session emulator.
#[derive(Clone)]
pub struct LunaServer {
    emulator: Arc<Mutex<Emulator>>,
    /// Pause flag for an in-progress `run` (issue #92). Held *outside* the
    /// emulator mutex so the `pause` tool can raise it without waiting for the
    /// running tool to release the lock (rmcp dispatches each request on its
    /// own task, so `pause` runs concurrently with `run`).
    interrupt: Arc<AtomicBool>,
    /// The `max_events` passed to the last `enable_dsp1_trace` — needed by
    /// `take_dsp1_trace {decode_commands}` to tell a capped (truncated)
    /// drain from a complete one before decoding transactions.
    dsp1_trace_max: Arc<std::sync::atomic::AtomicUsize>,
    tool_router: ToolRouter<Self>,
}

// ---------------- Tool parameter types ----------------

/// `load_rom` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct LoadRomParams {
    /// Absolute path to a `.sfc` / `.smc` ROM file on the local
    /// filesystem.
    pub path: String,
    /// Force the mapper instead of header auto-detection — needed for
    /// headerless / checksum-invalid homebrew. One of `lorom`, `hirom`,
    /// `exhirom`, `sa1`, `superfx`, `dsp1`, `sdd1`; `spc7110` is recognised
    /// but not emulated, the load refuses it.
    #[serde(default)]
    pub force_mapper: Option<String>,
    /// Force the video standard (`ntsc` or `pal`), overriding the header's
    /// country byte. Omitting it restores auto-detection.
    #[serde(default)]
    pub force_region: Option<String>,
    /// What RAM holds before the ROM boots (issue #224): `zero` (default),
    /// `ones`, `random` (a derived seed, echoed as `power_on_seed` so the
    /// run replays) or `random=<seed>`. The CLI `--power-on` grammar.
    #[serde(default)]
    pub power_on: Option<String>,
}

/// `load_rom_bytes` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct LoadRomBytesParams {
    /// The raw `.sfc` / `.smc` image, base64-encoded (standard alphabet).
    pub rom_base64: String,
    /// Force the mapper instead of header auto-detection (same values as
    /// `load_rom`).
    #[serde(default)]
    pub force_mapper: Option<String>,
    /// Force the video standard (`ntsc` or `pal`). Omitting it restores
    /// auto-detection.
    #[serde(default)]
    pub force_region: Option<String>,
    /// What RAM holds before the ROM boots (issue #224): `zero` (default),
    /// `ones`, `random` (a derived seed, echoed as `power_on_seed` so the
    /// run replays) or `random=<seed>`. The CLI `--power-on` grammar.
    #[serde(default)]
    pub power_on: Option<String>,
}

/// `set_port_device` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SetPortDeviceParams {
    /// Controller port: `0` = P1, `1` = P2.
    pub port: u8,
    /// Device to plug in: `pad` (or `joypad`), `mouse`, `superscope`,
    /// `multitap`, or `none` for an unplugged port.
    pub device: String,
}

/// `frame_hash` parameters.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct FrameHashParams {
    /// Render as if the display were on even during forced blank (the
    /// screenshot `force_display` policy). Ignored when `native` is set.
    #[serde(default)]
    pub force_display: bool,
    /// Hash the native 512×448 capture instead of the composited 256×224
    /// frame. Requires `set_native_capture {enabled: true}` before the
    /// frame renders. Native and non-native hashes use different
    /// constructions — never compare one against the other.
    #[serde(default)]
    pub native: bool,
}

/// `set_native_capture` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SetNativeCaptureParams {
    /// `true` to start capturing at native 512×448 resolution (hi-res /
    /// interlace modes render meaningfully; everything else is doubled).
    pub enabled: bool,
}

/// `wram_page_hashes` parameters.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct WramPageHashesParams {
    /// Page size in bytes — a power of two dividing 128 KiB (0x20000).
    /// Omit (or 0) for the default 4 KiB pages (32 hashes).
    #[serde(default)]
    pub page_size: usize,
}

/// `wram_snapshot` parameters.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct WramSnapshotParams {
    /// Also return the full 128 KiB WRAM image base64-encoded. Off by
    /// default — the hash alone answers "did anything change?".
    #[serde(default)]
    pub include_data: bool,
}

/// `loop_probe` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct LoopProbeParams {
    /// Instructions to execute while collecting distinct PCs. Mutates
    /// state (the CPU advances).
    pub max_steps: u64,
}

/// Shared parameters for the capped `enable_*_trace` tools
/// (dma / dsp / `sa1_trace` / superfx / spc).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EnableRingTraceParams {
    /// Cap on recorded events. The DMA and S-DSP traces stop recording
    /// once it is reached; the SA-1, Super FX and SPC700 traces are rings
    /// that drop their oldest half each time they fill, so they hold the
    /// most recent events.
    pub max_events: usize,
}

/// `enable_dsp1_trace` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EnableDsp1TraceParams {
    /// Hard cap on recorded events.
    pub max_events: usize,
    /// Record only the CPU-side DR/SR port traffic, skipping microcode
    /// `exec` events — the handshake view without the firehose.
    #[serde(default)]
    pub ports_only: bool,
}

/// `take_dsp1_trace` parameters.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct TakeDsp1TraceParams {
    /// Also decode the drained port traffic into DSP-1 command
    /// transactions (command byte, word counts, status vs. the known
    /// command table).
    #[serde(default)]
    pub decode_commands: bool,
}

/// `step` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct StepParams {
    /// Number of CPU instructions to execute.
    pub count: u64,
}

/// `set_joypad` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SetJoypadParams {
    /// Controller index: `0` = Player 1 (`$4218/$4219`),
    /// `1` = Player 2 (`$421A/$421B`), `2`-`4` = a Super Multitap's pads
    /// B-D (players 3-5 with the tap on port 2).
    pub port: u8,
    /// 16-bit JOY1 bitmask. Bit layout (high → low):
    /// B, Y, Select, Start, Up, Down, Left, Right, A, X, L, R,
    /// 0, 0, 0, 0. So `0x1000` = Start, `0x8000` = B,
    /// `0xF000` = Start + Select + Y + B, etc.
    pub mask: u16,
}

/// `step_until_frame` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct StepUntilFrameParams {
    /// Maximum instructions to execute before bailing out (safety
    /// belt against runaway loops). 1 000 000 is a reasonable
    /// default for "one game frame".
    pub max_steps: u64,
}

/// `screenshot` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema, Default)]
pub struct ScreenshotParams {
    /// When `true`, render with `INIDISP` forced-blank ignored and
    /// master brightness clamped to `$0F` — useful to peek at VRAM
    /// even when a game keeps the screen blanked. Defaults to false.
    #[serde(default)]
    pub force_display: bool,
    /// Capture at native 512×448 (hi-res / interlace detail). Requires
    /// `set_native_capture {enabled: true}` before the frame renders.
    /// Mutually exclusive with `bg`.
    #[serde(default)]
    pub native: bool,
    /// Render a single background layer (1..=4, the GUI/CLI convention)
    /// instead of the composited frame — isolates which layer holds a
    /// glitch. Mutually exclusive with `native`.
    #[serde(default)]
    pub bg: Option<u8>,
}

/// `drain_audio` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct DrainAudioParams {
    /// Maximum stereo samples to drain.
    pub max: usize,
}

/// `peek_memory` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct PeekMemoryParams {
    /// 8-bit CPU bank (`$00..$FF`). Ignored when `symbol` is given.
    #[serde(default)]
    pub bank: u8,
    /// 16-bit offset within that bank. Ignored when `symbol` is given.
    #[serde(default)]
    pub offset: u16,
    /// Read at a loaded WLA-DX symbol instead of `bank:offset`
    /// (requires `load_symbols`).
    #[serde(default)]
    pub symbol: Option<String>,
    /// Number of bytes to read.
    pub count: u16,
}

/// `peek_aram` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct PeekAramParams {
    /// 16-bit offset within the SPC700's 64 KB ARAM.
    #[serde(default)]
    pub offset: u16,
    /// Read at a loaded ARAM-space symbol instead of `offset`.
    #[serde(default)]
    pub symbol: Option<String>,
    /// Number of bytes to read — up to `0x10000` for the whole ARAM in
    /// one call (the address space wraps; larger counts are clamped).
    pub count: u32,
}

/// `peek_coproc_ram` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct PeekCoprocRamParams {
    /// Byte offset into the coprocessor work RAM.
    #[serde(default)]
    pub offset: u32,
    /// Number of bytes to read (clamped to the RAM's end).
    pub count: u32,
}

/// `peek_vram` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct PeekVramParams {
    /// 16-bit word/byte offset within the 64 KB VRAM.
    pub offset: u16,
    /// Number of bytes to read — up to `0x10000` for the whole VRAM in
    /// one call (the address space wraps; larger counts are clamped).
    pub count: u32,
}

/// `poke_memory` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct PokeMemoryParams {
    /// 8-bit CPU bank (`$7E-$7F` or a `$00-3F`/`$80-BF` low-RAM mirror).
    /// Ignored when `symbol` is given.
    #[serde(default)]
    pub bank: u8,
    /// 16-bit offset within that bank. Ignored when `symbol` is given.
    #[serde(default)]
    pub offset: u16,
    /// Write at a loaded WLA-DX symbol instead of `bank:offset`.
    #[serde(default)]
    pub symbol: Option<String>,
    /// Bytes to write (JSON array, e.g. `[222, 173]`).
    pub data: Vec<u8>,
}

/// `search_memory` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SearchMemoryParams {
    /// Byte pattern to find in `$7E-$7F` WRAM.
    pub pattern: Vec<u8>,
}

/// `run_until_pc` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RunUntilPcParams {
    /// 24-bit target PC (`pb << 16 | pc`). Ignored when `symbol` is given.
    #[serde(default)]
    pub pc: u32,
    /// Run to a loaded WLA-DX symbol instead of `pc`.
    #[serde(default)]
    pub symbol: Option<String>,
    /// Maximum instructions to step before giving up.
    pub max_steps: u64,
}

/// `inject_interrupt_at` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct InjectInterruptAtParams {
    /// `nmi` or `irq`.
    pub kind: luna_api::InterruptKind,
    /// 24-bit address (`pb << 16 | pc`) of the instruction the interrupt
    /// lands before. Ignored when `symbol` is given.
    #[serde(default)]
    pub address: u32,
    /// A loaded WLA-DX symbol instead of `address`.
    #[serde(default)]
    pub symbol: Option<String>,
    /// The arrival to inject at (default 1, the first).
    #[serde(default = "default_hit")]
    pub hit: u64,
    /// Give up after this many frames (default 60).
    #[serde(default = "default_inject_frames")]
    pub max_frames: u64,
}

const fn default_hit() -> u64 {
    1
}

const fn default_inject_frames() -> u64 {
    60
}

/// `race_sweep` parameters: those of `luna race-sweep`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RaceSweepParams {
    /// First instruction swept (a loaded symbol, `symbol+N`, or `BANK:OFFSET` in hex).
    pub from: String,
    /// Last instruction swept, inclusive (same forms).
    pub to: String,
    /// Interrupts forced at each address (default `["nmi"]`).
    #[serde(default)]
    pub kinds: Vec<luna_api::InterruptKind>,
    /// Inject at this arrival of each address (default 1).
    #[serde(default = "default_hit")]
    pub hit: u64,
    /// Start the sweep at the arrival on this routine (default: where the
    /// session stands).
    #[serde(default)]
    pub warm_until_pc: Option<String>,
    /// The arrival of `warm_until_pc` (default 1).
    #[serde(default = "default_hit")]
    pub warm_hit: u64,
    /// Start the sweep at this absolute frame number.
    #[serde(default)]
    pub warm_frames: Option<u64>,
    /// End of every run: the arrival on this routine ...
    #[serde(default)]
    pub until_pc: Option<String>,
    /// ... its arrival (default 1), or
    #[serde(default = "default_hit")]
    pub until_hit: u64,
    /// ... an absolute frame number.
    #[serde(default)]
    pub until_frame: Option<u64>,
    /// Bytes that must be equal at the end: `SPEC` or `SPEC:COUNT`.
    #[serde(default)]
    pub compare: Vec<String>,
    /// Instruction budget of the baseline (default 20 000 000).
    #[serde(default = "default_race_steps")]
    pub max_steps: u64,
    /// Run although the baseline window takes a real interrupt (default
    /// false: refused, since every trial would add a second one). The
    /// addresses inside its handler are then `nested`.
    #[serde(default)]
    pub allow_baseline_interrupt: bool,
}

const fn default_race_steps() -> u64 {
    20_000_000
}

/// `run_until_gsu_stop` / `run_until_gsu_go` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RunUntilGsuParams {
    /// Maximum main-CPU instructions to step before giving up.
    pub max_steps: u64,
}

/// `set_cpu_register` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SetRegisterParams {
    /// Register name: `a/x/y/sp/dp/pc/pb/db/p/e` (case-insensitive); for
    /// the SPC700 `a/x/y/sp/pc/psw`.
    pub reg: String,
    /// Value (low byte/word used per the register's width).
    pub val: u32,
    /// `snes` (default) or `spc`.
    #[serde(default)]
    pub cpu: Option<String>,
}

/// `run_until_mem_write` / `run_until_mem_read` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct MemBreakpointParams {
    /// 24-bit bus address to watch (`bank << 16 | offset`). Ignored when
    /// `symbol` is given.
    #[serde(default)]
    pub addr: u32,
    /// Watch a loaded WLA-DX symbol instead of `addr`.
    #[serde(default)]
    pub symbol: Option<String>,
    /// Maximum instructions to step before giving up.
    pub max_steps: u64,
}

/// `disasm_cpu` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema, Default)]
pub struct DisasmCpuParams {
    /// 24-bit start address (`pb << 16 | pc`). Defaults to the live PC.
    #[serde(default)]
    pub addr: Option<u32>,
    /// Disassemble starting at a loaded WLA-DX symbol instead of `addr`.
    #[serde(default)]
    pub symbol: Option<String>,
    /// Number of instructions to decode. Defaults to 16.
    #[serde(default)]
    pub lines: Option<u16>,
    /// Force 8-bit accumulator immediates. Defaults to the live M flag
    /// (true in emulation mode).
    #[serde(default)]
    pub m8: Option<bool>,
    /// Force 8-bit index immediates. Defaults to the live X flag
    /// (true in emulation mode).
    #[serde(default)]
    pub x8: Option<bool>,
}

/// `disasm_spc` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema, Default)]
pub struct DisasmSpcParams {
    /// 16-bit ARAM start address. Defaults to the live SPC700 PC.
    #[serde(default)]
    pub addr: Option<u16>,
    /// Disassemble starting at a loaded ARAM-space symbol instead of
    /// `addr` (load one with `load_symbols {space: "aram"}`).
    #[serde(default)]
    pub symbol: Option<String>,
    /// Number of instructions to decode. Defaults to 16.
    #[serde(default)]
    pub lines: Option<u16>,
}

/// `load_state` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct LoadStateParams {
    /// A base64-encoded save-state blob previously returned by
    /// `save_state`. Rejected if the version or ROM hash mismatch.
    pub state_base64: String,
}

/// `render_tilemap` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RenderTilemapParams {
    /// Background layer, 1..=4 (matches the GUI/CLI convention).
    pub bg: u8,
}

/// `render_vram_tiles` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema, Default)]
pub struct RenderVramTilesParams {
    /// Tile bit depth: 2, 4 or 8. Defaults to 4.
    #[serde(default)]
    pub bpp: Option<u8>,
    /// CGRAM palette row used to colour the tiles. Defaults to 0.
    #[serde(default)]
    pub palette_row: Option<u8>,
}

/// `render_palette` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema, Default)]
pub struct RenderPaletteParams {
    /// Pixel size of each of the 16×16 swatches. Defaults to 16.
    #[serde(default)]
    pub cell: Option<u32>,
}

/// `enable_cpu_trace` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EnableCpuTraceParams {
    /// Hard cap on recorded events (memory guard for long runs).
    pub max_events: usize,
}

/// `enable_mem_trace` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EnableMemTraceParams {
    /// Hard cap on recorded events.
    pub max_events: usize,
    /// Only record accesses whose bank matches (e.g. `0x7E`).
    #[serde(default)]
    pub bank: Option<u8>,
    /// With `hi`, only record offsets in `lo..=hi` (e.g. `0x2100`).
    #[serde(default)]
    pub lo: Option<u16>,
    /// Upper bound of the offset filter (inclusive).
    #[serde(default)]
    pub hi: Option<u16>,
    /// Filter to exactly one loaded WLA-DX symbol's address ("trace my
    /// variable"): sets `bank` and a one-address `lo..=hi` range from the
    /// symbol. Mutually exclusive with `bank`/`lo`/`hi`.
    #[serde(default)]
    pub symbol: Option<String>,
    /// Only record accesses whose low 16 bits are in this list (e.g.
    /// `[0x2121, 0x2122, 0x420C]`) — the "who wrote this register" hunt
    /// (issue #226). Composes with the other filters.
    #[serde(default)]
    pub offsets: Option<Vec<u16>>,
    /// Record writes only.
    #[serde(default)]
    pub writes_only: Option<bool>,
}

/// `bp_add` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct BpAddParams {
    /// `"exec"` for a PC breakpoint, `"mem"` for a memory watchpoint,
    /// `"forbid"` for a range where `cpu` does not halt; `"spc_exec"` is
    /// `"exec"` on `cpu: "spc"`.
    pub kind: String,
    /// Exec and forbid: the CPU — `"snes"` (the 65C816, default), `"spc"` (`addr`
    /// 16-bit, `symbol` an ARAM label), `"sa1"`, `"gsu"`, `"dsp"` (`addr` a
    /// program ROM byte, the word × 3). A watchpoint's CPU follows
    /// its `memory`.
    #[serde(default)]
    pub cpu: Option<String>,
    /// Exec: the 24-bit `PB:PC`. Mem: the 24-bit range start. Ignored
    /// when `symbol` is given.
    #[serde(default)]
    pub addr: u32,
    /// Break at a loaded WLA-DX symbol instead of `addr`.
    #[serde(default)]
    pub symbol: Option<String>,
    /// Mem only: inclusive range end (defaults to `addr` — a single
    /// address watch).
    #[serde(default)]
    pub hi: Option<u32>,
    /// Mem only: range end at a loaded WLA-DX symbol instead of `hi`
    /// (watch `symbol..=hi_symbol`, e.g. a buffer's start/end labels).
    #[serde(default)]
    pub hi_symbol: Option<String>,
    /// Mem only: fire on reads (default false).
    #[serde(default)]
    pub on_read: bool,
    /// Mem only: fire on writes (default true).
    #[serde(default = "default_true")]
    pub on_write: bool,
    /// Mem only: also fire on WRAM/MMIO bank-mirror accesses (default
    /// true — pass false for a bank-exact watch).
    #[serde(default)]
    pub mirror: Option<bool>,
    /// Display name for `bp_list`. Defaults to the `symbol` when one is
    /// used at creation.
    #[serde(default)]
    pub name: Option<String>,
    /// A condition in Mesen2's expression language (see `eval`): the
    /// breakpoint fires only when it is non-zero, e.g. `x == 5` or
    /// `value & $80` on a watchpoint (`value` is the byte accessed).
    #[serde(default)]
    pub condition: Option<String>,
    /// A mark: when it fires it puts a breakpoint event on the Event
    /// Viewer and the run goes on (default false).
    #[serde(default)]
    pub mark: bool,
    /// Mem only: the memory the range is in, by Mesen2's name —
    /// `SnesMemory` (the CPU bus, default); `SnesVideoRam`, `SnesCgRam`,
    /// `SnesSpriteRam` (CPU or DMA accesses through the PPU's ports, at
    /// the address the PPU uses); `SpcMemory` (the SPC700's bus), `SpcRam`,
    /// `SpcRom` (the SPC700's data accesses; `symbol` is then an ARAM
    /// label).
    #[serde(default)]
    pub memory: Option<String>,
}

const fn default_true() -> bool {
    true
}

/// `bp_remove` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct BpRemoveParams {
    /// The id returned by `bp_add`.
    pub id: u32,
}

/// `run_until_break` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RunUntilBreakParams {
    /// Maximum instructions to execute before giving up.
    pub max_steps: u64,
}

/// `run` parameters (issue #92).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RunParams {
    /// Optional safety cap on instructions; omit for an effectively unbounded
    /// run that only a breakpoint, a `STOP`, or a `pause` stops.
    pub max_steps: Option<u64>,
}

/// `load_symbols` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct LoadSymbolsParams {
    /// Path to a WLA-DX `.sym` file on the host filesystem.
    pub path: String,
    /// Which symbol space to load into: `cpu` (default — the 24-bit bus)
    /// or `aram` (a wla-spc700 driver's symbols, 16-bit ARAM). Loading
    /// one space keeps the other's symbols.
    #[serde(default)]
    pub space: Option<String>,
}

/// `resolve_symbol` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ResolveSymbolParams {
    /// Label name exactly as it appears in the `.sym` file.
    pub name: String,
    /// `cpu` (default) or `aram` — which symbol space to resolve in.
    #[serde(default)]
    pub space: Option<String>,
}

/// `set_mouse` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SetMouseParams {
    /// Accumulated X displacement since the last auto-read.
    pub dx: i32,
    /// Accumulated Y displacement since the last auto-read.
    pub dy: i32,
    /// Button bitmask: bit 0 = left, bit 1 = right.
    pub buttons: u8,
}

/// `set_superscope` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SetSuperscopeParams {
    /// Aim X in screen space (0..=255; off-screen values allowed).
    pub x: i32,
    /// Aim Y in screen space (0..=224).
    pub y: i32,
    /// Button bitmask: bit 0 fire, bit 1 cursor, bit 2 pause,
    /// bit 3 turbo.
    pub buttons: u8,
}

// ---------------- Tool result types ----------------

/// `load_rom` / `state` result wrappers.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LoadRomResult {
    /// Cartridge metadata extracted from the internal SNES header.
    pub rom: RomInfo,
    /// The seed a `power_on: "random"` load used — pass it back as
    /// `random=<seed>` to replay the exact machine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_on_seed: Option<u64>,
}

/// Resolve a `power_on` parameter (absent = `zero`, deterministic).
fn parse_power_on_param(spec: Option<&str>) -> Result<luna_api::PowerOnState, ErrorData> {
    luna_api::parse_power_on(spec).map_err(|e| ErrorData::invalid_params(e, None))
}

/// The seed of a random power-on, for the load result.
const fn power_on_seed(state: luna_api::PowerOnState) -> Option<u64> {
    match state {
        luna_api::PowerOnState::Random { seed } => Some(seed),
        _ => None,
    }
}

/// `step` result wrapper.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StepResult {
    /// Number of instructions actually executed (may be less than
    /// requested if the CPU halted or panicked).
    pub executed: u64,
}

/// `state` result wrapper.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StateResult {
    /// Full emulator state snapshot — every observable register and
    /// counter, suitable for debugger UIs and regression tests.
    pub state: EmulatorState,
}

/// `screenshot` result wrapper.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ScreenshotResult {
    /// PNG-encoded framebuffer bytes, base64-encoded for safe JSON
    /// transport.
    pub png_base64: String,
    /// Convenience width — saves callers from decoding the PNG header.
    pub width: u32,
    /// Convenience height — saves callers from decoding the PNG header.
    pub height: u32,
}

/// `drain_audio` result wrapper.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DrainAudioResult {
    /// Interleaved stereo PCM samples: `[l0, r0, l1, r1, …]` as
    /// signed 16-bit values produced at 32 040 Hz (`luna_api::SAMPLE_RATE_HZ`).
    pub samples: Vec<i16>,
    /// Stereo sample count (= `samples.len() / 2`).
    pub frames: usize,
}

/// `peek_memory` / `peek_aram` / `peek_vram` result wrapper.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MemoryResult {
    /// Bytes read.
    pub bytes: Vec<u8>,
}

/// `poke_memory` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PokeResult {
    /// Bytes actually written: bytes at non-WRAM addresses are ignored and
    /// not counted, so `written < data.len()` means some did not land.
    pub written: usize,
}

/// `search_memory` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SearchResult {
    /// 24-bit `$7E-$7F` addresses of every match.
    pub addresses: Vec<u32>,
}

/// `inject_interrupt_at` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct InjectInterruptResult {
    /// The asked arrival was reached within `max_frames`.
    pub reached: bool,
    /// The interrupt is latched and the next instruction takes it.
    pub delivered: bool,
    /// Why nothing was injected: a refusal (`NMITIMEN.7` clear, `I` set,
    /// `STP`) or the arrival never reached.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Arrivals seen before the run ended.
    pub hits_seen: u64,
    /// PPU frame where the run ended.
    pub frame: u64,
    /// Scanline where the run ended.
    pub line: u16,
}

/// `run_until_pc` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct RunUntilResult {
    /// `true` if the target PC was reached within `max_steps`.
    pub hit: bool,
}

/// `run_until_mem_write` / `run_until_mem_read` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MemBreakResult {
    /// `true` if the watched access happened within `max_steps`.
    pub hit: bool,
    /// 24-bit PC of the instruction that did the access (0 if not hit).
    pub pc: u32,
    /// Byte transferred (0 if not hit).
    pub value: u8,
}

/// `disasm_cpu` / `disasm_spc` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DisasmResult {
    /// Decoded instruction lines, in address order. `is_pc` marks the
    /// live program counter's line.
    pub lines: Vec<luna_api::DisasmLine>,
}

/// `save_state` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SaveStateResult {
    /// The serialized machine state, base64-encoded. Feed back to
    /// `load_state` to restore.
    pub state_base64: String,
    /// Decoded blob size in bytes.
    pub bytes: usize,
}

/// `peek_cgram` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CgramResult {
    /// All 256 CGRAM entries as raw BGR555 words (index 0 = backdrop).
    pub colors: Vec<u16>,
}

/// `peek_oam` result (issue #89).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct OamResult {
    /// All 544 OAM bytes: the 512-byte low table + the 32-byte high table.
    pub bytes: Vec<u8>,
}

/// `audio_check` parameters. Every threshold is optional; the defaults are
/// those of `luna audio-check`.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct AudioCheckParams {
    /// Absolute path to a WAV (16-bit PCM, mono or stereo), e.g. the file
    /// of `state --audio-out`.
    pub path: String,
    /// Directory with `voice0.wav` .. `voice7.wav` (`--voice-wav-dir`): enables the
    /// voice-cut check.
    #[serde(default)]
    pub voices_dir: Option<String>,
    /// `ntsc` (default) or `pal`: sets the nominal frame length.
    #[serde(default)]
    pub region: Option<String>,
    /// Kinds that fail the verdict: any of `gap`, `click`, `saturation`,
    /// `voice-cut` (default: all).
    #[serde(default)]
    pub fail_on: Option<Vec<String>>,
    /// RMS below which a stretch is silent (default 16).
    #[serde(default)]
    pub gap_floor: Option<f64>,
    /// RMS the sound before a gap must average (default 256).
    #[serde(default)]
    pub gap_level: Option<f64>,
    /// Frames of sound required before a gap (default 3).
    #[serde(default)]
    pub gap_before: Option<usize>,
    /// Shortest gap, in frames (default 0.75).
    #[serde(default)]
    pub gap_min_frames: Option<f64>,
    /// Longest gap, in frames (default 60).
    #[serde(default)]
    pub gap_max_frames: Option<f64>,
    /// Gap start: the RMS of the 32 samples before the hole must be this
    /// fraction of the sound's level; a musical rest fades out and fails
    /// it (default 0.35).
    #[serde(default)]
    pub gap_edge_ratio: Option<f64>,
    /// Click: second difference over the local mean (default 40).
    #[serde(default)]
    pub click_ratio: Option<f64>,
    /// Click: smallest absolute second difference (default 4000).
    #[serde(default)]
    pub click_floor: Option<f64>,
    /// Saturation: consecutive samples at the rails (default 4).
    #[serde(default)]
    pub sat_run: Option<usize>,
    /// Voice cut: the voice peaked above this (default 2000).
    #[serde(default)]
    pub voice_level: Option<i32>,
    /// Voice cut: falls to silence in fewer samples than this (default 32).
    #[serde(default)]
    pub voice_cut_samples: Option<usize>,
    /// Voice cut: fraction of the earlier peak a release decay leaves below
    /// (default 0.25).
    #[serde(default)]
    pub voice_decay_ratio: Option<f64>,
}

/// `cart_check` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CartCheckParams {
    /// Absolute path to a `.sfc` / `.smc` ROM file on the local filesystem.
    pub path: String,
    /// Refuse any declared save RAM (`SRAM_DECLARED`, an error). Default false.
    #[serde(default)]
    pub no_sram: bool,
}

/// One `cart_check` finding.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CartCheckFinding {
    /// `error`, `warn` or `info`.
    pub severity: String,
    /// Stable rule code, e.g. `SMC_COPIER_HEADER`.
    pub code: String,
    /// What is wrong and what to do about it.
    pub message: String,
}

/// `cart_check` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CartCheckResult {
    /// `true` when there is no `error` and no `warn` (`info` allowed).
    pub ok: bool,
    /// The findings, in rule order.
    pub findings: Vec<CartCheckFinding>,
}

/// One `take_hw_faults` fault: a rule broken by one instruction at one
/// address.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct HwFaultEntry {
    /// Rule code, `R1`..`R13`.
    pub rule: String,
    /// One-line statement of the rule.
    pub what: String,
    /// Address of the instruction behind the access (`$bb:aaaa`).
    pub pc: String,
    /// The address touched (`$2118`, an A-bus address, `$4016`).
    pub addr: String,
    /// `cpu`, `dma<n>` or `hdma<n>`.
    pub origin: String,
    /// Frame of the first occurrence.
    pub frame: u64,
    /// Scanline of the first occurrence.
    pub line: u16,
    /// Master-clock position in the line of the first occurrence.
    pub hclock: u16,
    /// How many times this (rule, pc, address) happened.
    pub count: u64,
}

/// `take_hw_faults` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct HwFaultsResult {
    /// `true` when there is no fault and nothing was dropped.
    pub ok: bool,
    /// Total occurrences, folded ones included.
    pub occurrences: u64,
    /// New distinct faults dropped because the journal was full.
    pub overflow: u64,
    /// The distinct faults, in order of first occurrence.
    pub faults: Vec<HwFaultEntry>,
}

/// `enable_vram_provenance` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EnableVramProvenanceParams {
    /// `true` starts the journal (switch it on before the ROM runs);
    /// `false` stops and drops it.
    pub enabled: bool,
}

/// `take_vram_provenance` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct VramProvenanceResult {
    /// `true` when there is no finding and nothing was dropped.
    pub ok: bool,
    /// New distinct findings dropped because the journal was full.
    pub overflow: u64,
    /// The distinct (rule, tile) findings, in order of first occurrence.
    pub entries: Vec<luna_api::VramProvEntry>,
}

/// `capabilities` result (issue #90).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CapabilitiesResult {
    /// luna release version, e.g. `"1.8.0"`.
    pub version: String,
    /// Every registered tool name — the live catalogue, a stable contract for
    /// client feature-detection (no need to guess from a stale `--help`).
    pub tools: Vec<String>,
}

/// Result for the debug-render tools (`render_tilemap`,
/// `render_vram_tiles`, `render_palette`, `render_sprite_sheet`).
/// Dimensions vary per render — decode the PNG header if needed.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct PngResult {
    /// PNG bytes, base64-encoded.
    pub png_base64: String,
}

/// One CPU-trace event (`take_cpu_trace`) — a flattened, transport-
/// friendly copy of `luna_api::CpuTraceEvent`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CpuTraceLine {
    /// Master cycles since reset at instruction start.
    pub mclk: u64,
    /// 24-bit PC of the about-to-execute instruction.
    pub pc: u32,
    /// Accumulator (16-bit).
    pub a: u16,
    /// X index register.
    pub x: u16,
    /// Y index register.
    pub y: u16,
    /// Stack pointer.
    pub sp: u16,
    /// Processor status flags.
    pub p: u8,
    /// Data bank.
    pub db: u8,
    /// Direct page register.
    pub dp: u16,
    /// Emulation-mode flag.
    pub e: bool,
    /// Nearest symbol for `pc` when a `.sym` table is loaded.
    pub symbol: Option<String>,
}

/// `take_cpu_trace` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CpuTraceResult {
    /// Recorded instructions, oldest first. Draining resets the ring.
    pub events: Vec<CpuTraceLine>,
}

/// One memory-trace event (`take_mem_trace`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MemTraceLine {
    /// Master cycles since reset at the access.
    pub mclk: u64,
    /// 24-bit PC of the instruction performing the access.
    pub pc: u32,
    /// 24-bit bus address accessed.
    pub addr: u32,
    /// `"read"` or `"write"`.
    pub kind: String,
    /// Byte transferred.
    pub value: u8,
    /// PPU scanline at the access.
    pub line: u16,
    /// Exact horizontal master-clock (0..1363) at the access.
    pub hclock: u16,
    /// `true` if the access happened inside vertical blank.
    pub blank: bool,
    /// `true` if INIDISP forced-blank was set at the access.
    pub force_blank: bool,
    /// Who performed the access: `"cpu"`, `"dma<n>"` or `"hdma<n>"`
    /// (channel 0-7). DMA / HDMA writes carry the burst / line start
    /// clock and the PC of the instruction whose access ran them.
    pub origin: String,
    /// Nearest symbol for `addr` when a `.sym` table is loaded.
    pub symbol: Option<String>,
}

/// `take_mem_trace` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MemTraceResult {
    /// Recorded accesses, oldest first. Draining resets the ring.
    pub events: Vec<MemTraceLine>,
}

/// `take_nocash_log` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct NocashLogResult {
    /// The drained byte stream decoded as lossy UTF-8 (the usual case —
    /// `SNES_NOCASH` emits text).
    pub text: String,
    /// The exact drained bytes, base64-encoded (lossless).
    pub base64: String,
}

/// One WDM assert/breakpoint event (`take_wdm_log`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WdmEvent {
    /// 24-bit PC of the `WDM` opcode.
    pub pc: u32,
    /// The WDM operand byte (`SNES_ASSERT` fires `WDM $00`).
    pub operand: u8,
    /// Nearest symbol for `pc` when a `.sym` table is loaded.
    pub symbol: Option<String>,
}

/// `take_profile` result (issue #227).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ProfileResult {
    /// Master cycles across every sample (the `pct` denominator).
    pub total_mclk: u64,
    /// Instructions across every sample.
    pub instructions: u64,
    /// PPU frames completed inside the window (the `per_frame.mean`
    /// denominator).
    pub frames: u64,
    /// Rows, heaviest `mclk` first: `{symbol, addr, instructions, mclk,
    /// idle_mclk, pct, wram, pcs, per_frame: {max, max_frame, mean, frames} | null}`
    /// — `per_frame` is the row's master cycles per completed PPU frame,
    /// the number a VBlank-budget gate compares against.
    pub entries: Vec<luna_api::ProfileEntry>,
}

/// `take_wdm_log` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WdmLogResult {
    /// Recorded WDM hits, oldest first. Draining resets the buffer.
    pub events: Vec<WdmEvent>,
}

/// `frame_hash` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FrameHashResult {
    /// The 64-bit frame hash as 16 lowercase hex chars — the exact value
    /// the CLI prints as `fbhash=` (hex string because a JSON number
    /// cannot carry a full u64).
    pub hash: String,
}

/// `wram_page_hashes` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WramPageHashesResult {
    /// The effective page size in bytes.
    pub page_size: usize,
    /// One stable FNV-1a-64 hash per page (16 hex chars each), page 0
    /// first ($7E:0000). Diff two calls to localise a WRAM change.
    pub hashes: Vec<String>,
}

/// `wram_snapshot` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WramSnapshotResult {
    /// Stable FNV-1a-64 over all 128 KiB (16 hex chars) — equal hashes ⇒
    /// identical WRAM.
    pub hash: String,
    /// Snapshot size in bytes (always 0x20000).
    pub bytes: usize,
    /// The raw WRAM image, base64-encoded — only when `include_data` was
    /// requested.
    pub wram_base64: Option<String>,
}

/// `loop_probe` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LoopProbeResult {
    /// Distinct 24-bit PCs seen. A healthy game touches hundreds+; a
    /// handful means the CPU is spinning in a tight (likely hung) loop.
    pub distinct_pcs: usize,
    /// Instructions actually executed (may stop early on STP).
    pub executed: u64,
}

/// One DMA→VRAM transfer byte (`take_dma_trace`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DmaTraceLine {
    /// 24-bit A-bus source address of this byte.
    pub src: u32,
    /// PPU VRAM word address (`$2116/7`) the byte targets.
    pub vram_word: u16,
    /// B-bus register offset (byte targets `$2100 + b_offset`).
    pub b_offset: u8,
    /// The transferred byte.
    pub value: u8,
    /// DMA channel (0-7).
    pub channel: u8,
    /// Completed-frame counter at the start of the owning burst.
    pub frame: u64,
    /// PPU scanline of this byte's own transfer slot.
    pub line: u16,
    /// Horizontal master-clock (0..1363) of this byte's slot.
    pub hclock: u16,
    /// This byte's slot is inside vertical blank.
    pub blank: bool,
    /// INIDISP forced-blank was set at the write. A VRAM write is safe
    /// iff `blank || force_blank`.
    pub force_blank: bool,
    /// Scanline where the owning burst ends (the CPU gets the bus back).
    pub end_line: u16,
    /// Horizontal master-clock (0..1363) where the owning burst ends.
    pub end_hclock: u16,
}

/// `take_dma_trace` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DmaTraceResult {
    /// Recorded transfers, oldest first. Draining resets the ring.
    pub events: Vec<DmaTraceLine>,
}

/// One S-DSP register write (`take_dsp_trace`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DspTraceLine {
    /// PPU frame number at the write.
    pub frame: u64,
    /// SPC700 cycles since `enable_dsp_trace`, the cycle of the write
    /// included. 32 of them make one output sample.
    pub spc_cycles: u64,
    /// DSP register index (`$00-$7F`).
    pub reg: u8,
    /// Byte written.
    pub value: u8,
}

/// `take_dsp_trace` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DspTraceResult {
    /// Recorded writes, oldest first. Draining resets the ring.
    pub events: Vec<DspTraceLine>,
}

/// One CPU↔APU mailbox access (`take_mailbox_log`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MailboxLine {
    /// Master cycles since reset at the access.
    pub mclk: u64,
    /// 24-bit CPU PC of the accessing instruction.
    pub pc: u32,
    /// `"read"` (CPU ← APU) or `"write"` (CPU → APU).
    pub kind: String,
    /// Mailbox port `0..=3` (`$2140 + port`).
    pub port: u8,
    /// Byte transferred.
    pub value: u8,
    /// Nearest symbol for `pc` when a `.sym` table is loaded.
    pub symbol: Option<String>,
}

/// `take_mailbox_log` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MailboxLogResult {
    /// Recorded accesses, oldest first. Draining resets the log.
    pub events: Vec<MailboxLine>,
}

/// One main-CPU access to an SA-1 MMIO register (`take_sa1_log`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Sa1LogLine {
    /// Master cycles since reset at the access.
    pub mclk: u64,
    /// 24-bit CPU PC of the accessing instruction.
    pub pc: u32,
    /// `"read"` or `"write"`.
    pub kind: String,
    /// Register address in `$2200..=$23FF`.
    pub reg: u16,
    /// Byte transferred.
    pub value: u8,
    /// Nearest symbol for `pc` when a `.sym` table is loaded.
    pub symbol: Option<String>,
}

/// `take_sa1_log` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Sa1LogResult {
    /// Recorded accesses, oldest first. Draining resets the log.
    pub events: Vec<Sa1LogLine>,
}

/// One SA-1-side MMIO access (`take_sa1_side_log`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Sa1SideLine {
    /// 24-bit SA-1 PC at the start of the accessing instruction.
    pub sa1_pc: u32,
    /// `true` = write, `false` = read.
    pub write: bool,
    /// Register address in `$2200..=$23FF`.
    pub reg: u16,
    /// Byte transferred.
    pub value: u8,
}

/// `take_sa1_side_log` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Sa1SideLogResult {
    /// Recorded accesses, oldest first. Draining resets the log.
    pub events: Vec<Sa1SideLine>,
}

/// One SA-1 pre-instruction register snapshot (`take_sa1_trace`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Sa1TraceLine {
    /// 24-bit SA-1 PC before the opcode runs.
    pub pc: u32,
    /// Accumulator.
    pub a: u16,
    /// X index.
    pub x: u16,
    /// Y index.
    pub y: u16,
    /// Stack pointer.
    pub sp: u16,
    /// Processor status.
    pub p: u8,
    /// Data bank.
    pub db: u8,
    /// Direct page.
    pub dp: u16,
    /// Emulation-mode flag.
    pub e: bool,
}

/// `take_sa1_trace` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Sa1TraceResult {
    /// Recorded instructions, oldest first. Draining resets the ring.
    pub events: Vec<Sa1TraceLine>,
}

/// One Super FX (GSU) opcode event (`take_superfx_trace`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SuperFxTraceLine {
    /// GSU PC (`pbr << 16 | r15`) at the fetch.
    pub pc: u32,
    /// Opcode byte executed.
    pub opcode: u8,
    /// Raw 16-bit status flag register.
    pub sfr: u16,
    /// General-purpose registers R0–R15 (R15 = PC).
    pub r: Vec<u16>,
    /// GSU clock position on the shared master-clock axis.
    pub mclk: u64,
    /// First instruction of a GO task.
    pub go_start: bool,
    /// This instruction cleared SFR.G (STOP).
    pub stop: bool,
}

/// `take_superfx_trace` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SuperFxTraceResult {
    /// Recorded opcodes, oldest first. Draining resets the ring.
    pub events: Vec<SuperFxTraceLine>,
}

/// One DSP-1 trace event (`take_dsp1_trace`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Dsp1TraceLine {
    /// `"exec"` (microcode instruction), `"dr_write"` / `"dr_read"` (CPU
    /// port traffic), or `"sr_read"` (status poll).
    pub kind: String,
    /// Microcode PC (on port events: where the microcode was sitting).
    pub pc: u16,
    /// 24-bit microcode word (`exec` only).
    pub opcode: u32,
    /// Byte crossing the CPU port (port events only).
    pub value: u8,
    /// Accumulator A after the event.
    pub a: i16,
    /// Accumulator B after the event.
    pub b: i16,
    /// Data register after the event.
    pub dr: u16,
    /// Status register after the event.
    pub sr: u16,
    /// RQM handshake bit after the event.
    pub rqm: bool,
}

/// `take_dsp1_trace` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Dsp1TraceResult {
    /// Recorded events, oldest first. Draining resets the ring.
    pub events: Vec<Dsp1TraceLine>,
    /// Decoded command transactions — only when `decode_commands` was set.
    pub commands: Option<Vec<luna_api::dsp1_commands::Transaction>>,
    /// The drain hit the ring cap, so the final transaction may be cut
    /// off mid-stream (decoding accounts for this).
    pub truncated: bool,
}

/// One SPC700 pre-instruction register snapshot (`take_spc_trace`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SpcTraceLine {
    /// 16-bit SPC700 PC before the opcode runs.
    pub pc: u16,
    /// Accumulator.
    pub a: u8,
    /// X index.
    pub x: u8,
    /// Y index.
    pub y: u8,
    /// Stack pointer.
    pub sp: u8,
    /// Processor status word (PSW).
    pub psw: u8,
    /// Running SPC-cycle counter at this opcode (wraps at 2^32).
    pub spc_cycle: u32,
    /// Timer 2 internal counter.
    pub t2_int: u16,
    /// Timer 2 output (the value `$FF` reads clear).
    pub t2_out: u8,
}

/// `take_spc_trace` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SpcTraceResult {
    /// Recorded instructions, oldest first. Draining resets the ring.
    pub events: Vec<SpcTraceLine>,
}

/// `bp_add` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct BpAddResult {
    /// Registry id of the new breakpoint (stable until removed).
    pub id: u32,
}

/// `bp_remove` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct BpRemoveResult {
    /// `true` if the id existed and was removed.
    pub removed: bool,
}

/// One registered breakpoint (`bp_list`).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct BpEntry {
    /// Registry id.
    pub id: u32,
    /// `"exec"`, `"mem"` or `"forbid"`.
    pub kind: String,
    /// Exec: the PC. Mem, forbid: range start.
    pub lo: u32,
    /// Exec: same as `lo`. Mem, forbid: inclusive range end.
    pub hi: u32,
    /// Mem: fires on reads.
    pub on_read: bool,
    /// Mem: fires on writes.
    pub on_write: bool,
    /// A disabled breakpoint stays registered but never fires.
    pub enabled: bool,
    /// Times fired since creation (marks included; a match whose
    /// condition is false does not count; at most once per instruction).
    pub hit_count: u64,
    /// Mem: mirror folding active (WRAM/MMIO bank mirrors also fire).
    pub mirror: bool,
    /// Display name (the symbol it was created from, or an explicit name).
    pub name: Option<String>,
    /// The condition it fires on, if any.
    pub condition: Option<String>,
    /// A mark: it is counted instead of halting.
    pub mark: bool,
    /// The CPU it watches: `snes`, `spc`, `sa1`, `gsu` or `dsp`.
    pub cpu: String,
    /// Mem, forbid: the memory the range is in — `bus` (the CPU's),
    /// `vram`, `cgram`, `oam`, `aram`, `ipl`, `dsp_data_ram`, `prg_rom`,
    /// `work_ram`, `save_ram`.
    pub space: String,
}

/// `bp_set_enabled` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct BpSetEnabledParams {
    /// The id `bp_add` returned.
    pub id: u32,
    /// `false` disables without removing (id, name and hit count kept).
    pub enabled: bool,
}

/// `bp_set_enabled` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct BpSetEnabledResult {
    /// `true` if the id exists.
    pub found: bool,
}

/// `search_begin` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SearchBeginParams {
    /// Candidate width: `u8` or `u16` (little-endian, any offset).
    pub width: String,
}

/// `search_refine` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SearchRefineParams {
    /// `eq` / `ne` / `lt` / `gt` (against `value`) or `changed` /
    /// `unchanged` (against the previous snapshot).
    pub op: String,
    /// Comparison value — required for `eq`/`ne`/`lt`/`gt`.
    #[serde(default)]
    pub value: Option<u16>,
}

/// `search_begin` / `search_refine` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SearchCountResult {
    /// Surviving candidate count.
    pub remaining: usize,
}

/// `search_results` parameters.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct SearchResultsParams {
    /// Maximum rows to return (default 64).
    #[serde(default)]
    pub limit: Option<usize>,
}

/// `search_results` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SearchResultsResult {
    /// Surviving candidates with their current values.
    pub hits: Vec<luna_api::SearchHit>,
}

/// Shared parameters for the offset+data poke tools
/// (`poke_vram` / `poke_cgram` / `poke_oam` / `poke_aram`).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct PokeOffsetParams {
    /// Byte offset within the target memory (wraps at its size).
    pub offset: u16,
    /// Bytes to write (JSON array).
    pub data: Vec<u8>,
}

/// `read_memory` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ReadMemoryParams {
    /// The memory, by Mesen2's name: `SnesMemory` (the CPU bus),
    /// `SpcMemory`, `SnesPrgRom`, `SnesWorkRam`, `SnesSaveRam`,
    /// `SnesVideoRam`, `SnesSpriteRam`, `SnesCgRam`, `SpcRam`, `SpcRom`,
    /// `SpcDspRegisters`, `DspProgramRom`, `DspDataRom`, `DspDataRam`,
    /// `Sa1InternalRam`, `GsuWorkRam` (case ignored).
    pub kind: String,
    /// Byte offset in it (a 24-bit address on `SnesMemory`).
    #[serde(default)]
    pub offset: u32,
    /// A `.sym` label in place of `offset` (`SnesMemory` only).
    #[serde(default)]
    pub symbol: Option<String>,
    /// Bytes to read.
    pub count: u32,
}

/// `freeze_writes` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct FreezeWritesParams {
    /// `SnesMemory` (the CPU bus) or `SpcMemory`.
    pub kind: String,
    /// The first address.
    #[serde(default)]
    pub offset: u32,
    /// A label in place of `offset` (`SnesMemory` only).
    #[serde(default)]
    pub symbol: Option<String>,
    /// Addresses from it (default 1).
    #[serde(default = "one")]
    pub count: u32,
    /// `true` freezes, `false` thaws.
    pub frozen: bool,
}

const fn one() -> u32 {
    1
}

/// `frozen_writes` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct FrozenWritesParams {
    /// `SnesMemory` (the CPU bus) or `SpcMemory`.
    pub kind: String,
}

/// `frozen_writes` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FrozenWritesResult {
    /// The frozen addresses, as `[first, last]` runs in order.
    pub ranges: Vec<(u32, u32)>,
}

/// `mem_search_start` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct MemSearchStartParams {
    /// A memory, not a bus: `SnesWorkRam`, `SnesSaveRam`, `SpcRam`,
    /// `SnesVideoRam`… (see `memory_kinds`).
    pub kind: String,
}

/// `mem_search_filter` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct MemSearchFilterParams {
    /// How values are read: `{size: 1 | 2 | 4, signed}`.
    #[serde(default)]
    pub format: luna_api::SearchFormat,
    /// The filter: `{target: {kind: "previous_search"} | {kind:
    /// "previous_refresh"} | {kind: "value", value: N} | {kind: "address",
    /// value: OFFSET}, operator: "equal" | "not_equal" | "less_than" |
    /// "greater_than" | "less_than_or_equal" | "greater_than_or_equal"}`.
    pub filter: luna_api::SearchFilter,
}

/// `mem_search_rows` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct MemSearchRowsParams {
    /// The first candidate (0 = the lowest address left).
    #[serde(default)]
    pub first: u32,
    /// Candidates to list (at most 4096).
    pub count: u32,
    /// How values are read.
    #[serde(default)]
    pub format: luna_api::SearchFormat,
    /// A filter to preview: each row says whether it would pass it.
    #[serde(default)]
    pub preview: Option<luna_api::SearchFilter>,
}

/// A Memory Search call's outcome.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MemSearchResult {
    /// Candidates left.
    pub candidates: usize,
    /// Filters that `mem_search_undo` can take back.
    pub undo: usize,
}

/// `mem_search_rows` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MemSearchRowsResult {
    /// The rows, in address order.
    pub rows: Vec<luna_api::SearchRow>,
    /// Candidates left in all.
    pub candidates: usize,
}

/// `enable_access_counters` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EnableAccessCountersParams {
    /// `true` counts from zero; `false` stops and drops the counters.
    pub enabled: bool,
}

/// `access_counters` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct AccessCountersParams {
    /// The memory, as in `read_memory` (`SnesMemory` / `SpcMemory` give
    /// the counters of the byte behind each address).
    pub kind: String,
    /// Byte offset in it (a 24-bit address on `SnesMemory`).
    #[serde(default)]
    pub offset: u32,
    /// A label in place of `offset` (`SnesMemory` only).
    #[serde(default)]
    pub symbol: Option<String>,
    /// Bytes to look at (at most 65536).
    pub count: u32,
    /// List every byte, untouched ones included (default: only the bytes
    /// read, written or executed at least once).
    #[serde(default)]
    pub all: bool,
}

/// One byte's counters in `access_counters`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AccessCounterRow {
    /// Its offset in the memory (its address on a bus).
    pub offset: u32,
    /// The counters.
    #[serde(flatten)]
    pub counters: luna_api::AccessCounter,
}

/// `access_counters` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AccessCountersResult {
    /// The bytes, in address order.
    pub bytes: Vec<AccessCounterRow>,
    /// Sums over the whole range: reads, writes, code reads.
    pub total_read: u64,
    /// See `total_read`.
    pub total_write: u64,
    /// See `total_read`.
    pub total_exec: u64,
    /// The master clock now, to age the `last_*` stamps against.
    pub master_clock: u64,
}

/// `write_memory` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct WriteMemoryParams {
    /// The memory, as in `read_memory`.
    pub kind: String,
    /// Byte offset in it (a 24-bit address on `SnesMemory`).
    #[serde(default)]
    pub offset: u32,
    /// A `.sym` label in place of `offset` (`SnesMemory` only).
    #[serde(default)]
    pub symbol: Option<String>,
    /// Bytes to write (JSON array).
    pub data: Vec<u8>,
}

/// `absolute_address` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct AbsoluteAddressParams {
    /// 24-bit CPU-bus address.
    #[serde(default)]
    pub address: u32,
    /// A `.sym` label in place of `address`.
    #[serde(default)]
    pub symbol: Option<String>,
}

/// `set_break_sources` parameters: what else than the breakpoints stops
/// `run_until_break` / `run`. Every field defaults to off.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
pub struct BreakSourcesParams {
    /// Stop before a `BRK` runs.
    #[serde(default)]
    pub brk: bool,
    /// Stop before a `COP` runs.
    #[serde(default)]
    pub cop: bool,
    /// Stop before a `WDM` runs.
    #[serde(default)]
    pub wdm: bool,
    /// Stop before a `STP` runs.
    #[serde(default)]
    pub stp: bool,
    /// Stop on the first instruction of the NMI handler ("run to NMI").
    #[serde(default)]
    pub nmi: bool,
    /// Stop on the first instruction of the IRQ handler ("run to IRQ").
    #[serde(default)]
    pub irq: bool,
    /// Stop when the PPU reaches this scanline.
    #[serde(default)]
    pub scanline: Option<u16>,
}

/// `step_kind` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct StepKindParams {
    /// `into`, `over`, `out`, `scanline`, `frame`, `instructions`,
    /// `scanlines` or `frames`.
    pub kind: String,
    /// N for `instructions` / `scanlines` / `frames` (default 1).
    #[serde(default)]
    pub count: Option<u64>,
    /// Instruction budget (default 50 000 000).
    #[serde(default)]
    pub max_steps: Option<u64>,
    /// `snes` (default) or `spc`: the SPC700 takes `into`, `over` (a
    /// `CALL` / `PCALL` / `TCALL` / `BRK` whole) and `out`.
    #[serde(default)]
    pub cpu: Option<String>,
}

/// `eval` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EvalParams {
    /// The expression, in Mesen2's language (`[$7E0010] == 3 && scanline > 200`).
    pub expression: String,
    /// The CPU it is for: `snes` (default), `spc`, `sa1`, `gsu` or `dsp`.
    #[serde(default)]
    pub cpu: Option<String>,
}

/// `eval` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct EvalResult {
    /// The value (0 unless `kind` is `numeric` or `boolean`).
    pub value: i64,
    /// `numeric`, `boolean`, `invalid`, `divide_by_zero` or `out_of_scope`.
    pub kind: String,
}

/// One memory of `memory_kinds`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MemoryKindRow {
    /// Mesen2's name.
    pub kind: String,
    /// Size in bytes.
    pub size: usize,
}

/// `memory_kinds` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct MemoryKindsResult {
    /// The memories this cartridge has.
    pub kinds: Vec<MemoryKindRow>,
}

/// `absolute_address` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct AbsoluteAddressResult {
    /// The memory behind the address, `null` for a register or open bus.
    pub kind: Option<String>,
    /// The byte's offset in it.
    pub offset: Option<u32>,
}

/// A memory kind by name, or an invalid-params error naming the choices.
fn memory_kind(name: &str) -> Result<luna_api::MemoryKind, ErrorData> {
    luna_api::MemoryKind::from_name(name).ok_or_else(|| {
        let names: Vec<&str> = luna_api::MemoryKind::ALL.iter().map(|k| k.name()).collect();
        ErrorData::invalid_params(
            format!("unknown memory `{name}`; one of {}", names.join(", ")),
            None,
        )
    })
}

/// `freeze_add` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct FreezeAddParams {
    /// 24-bit WRAM address (`$7E`/`$7F`, or a low-RAM mirror which
    /// folds to `$7E`). Ignored when `symbol` is given.
    #[serde(default)]
    pub addr: u32,
    /// Freeze at a loaded WLA-DX symbol instead of `addr`.
    #[serde(default)]
    pub symbol: Option<String>,
    /// The byte pinned there at every frame boundary.
    pub value: u8,
}

/// `freeze_remove` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct FreezeRemoveParams {
    /// The frozen address. Ignored when `symbol` is given.
    #[serde(default)]
    pub addr: u32,
    /// Resolve a loaded WLA-DX symbol instead of `addr`.
    #[serde(default)]
    pub symbol: Option<String>,
}

/// `freeze_remove` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FreezeRemoveResult {
    /// `true` if a freeze existed at that address.
    pub removed: bool,
}

/// `freeze_list` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FreezeListResult {
    /// The active freezes (canonical `$7E`/`$7F` addresses).
    pub freezes: Vec<luna_api::FreezeEntry>,
}

/// `enable_call_stack` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EnableCallStackParams {
    /// `true` starts tracking (empty stack — earlier calls are
    /// unknowable); `false` stops and drops it.
    pub enabled: bool,
    /// `snes` (default) or `spc`: the SPC700's (`CALL`, `PCALL`, `TCALL`,
    /// `BRK` push, `RET` / `RETI` pop), read with `spc_call_stack`.
    #[serde(default)]
    pub cpu: Option<String>,
}

/// `spc_call_stack` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SpcCallStackResult {
    /// Tracked frames, oldest first (last = innermost).
    pub frames: Vec<luna_api::SpcCallFrame>,
}

/// `call_stack` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CallStackResult {
    /// Tracked frames, oldest first (last = innermost). Empty when
    /// tracking is off.
    pub frames: Vec<luna_api::CallFrame>,
}

/// `bp_list` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct BpListResult {
    /// Every registered breakpoint, ordered by id.
    pub breakpoints: Vec<BpEntry>,
}

/// `take_input_capture` result (issue #83).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct InputCaptureResult {
    /// Every recorded joypad change (`frame`, `port`, `mask`), sorted by frame.
    pub entries: Vec<InputCaptureEntry>,
    /// Player-1 changes as a `--input` script (`frame:0xMASK,…`), ready to
    /// replay via `set_joypad` + `step_until_frame` or `luna state --input`.
    pub script_p1: String,
    /// Player-2 changes rendered the same way (empty if P2 was untouched).
    pub script_p2: String,
}

/// `run_until_break` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct RunUntilBreakResult {
    /// Instructions actually executed this call.
    pub steps: u64,
    /// `true` if a breakpoint fired (fields below are then meaningful).
    pub hit: bool,
    /// Id of the breakpoint that fired.
    pub bp_id: Option<u32>,
    /// `"exec"`, `"read"`, `"write"`, a break source (`"brk"`, `"nmi"`,
    /// …) or `"step"`.
    pub kind: Option<String>,
    /// The CPU it fired on: `"snes"` (the 65C816), `"spc"`, `"sa1"`,
    /// `"gsu"`, `"dsp"`.
    pub cpu: Option<String>,
    /// Exec: the about-to-execute PC. Mem: the accessing instruction's PC.
    pub pc: Option<u32>,
    /// Mem hits: the accessed address (24-bit bus address, or the byte
    /// address in the memory `space` names).
    pub addr: Option<u32>,
    /// Mem hits: the byte transferred.
    pub value: Option<u8>,
    /// Mem hits: the memory `addr` is in — `bus` (the CPU's), `vram`,
    /// `cgram`, `oam`, `aram` or `ipl`.
    pub space: Option<String>,
    /// Mem hits: the access was a DMA cycle.
    pub dma: Option<bool>,
    /// `true` if a `pause` ended the run before a breakpoint or the step
    /// budget (issue #92): `hit == false && interrupted == true`.
    pub interrupted: bool,
}

/// `load_symbols` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LoadSymbolsResult {
    /// Number of labels parsed from the file.
    pub count: usize,
}

/// `resolve_symbol` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ResolveSymbolResult {
    /// 24-bit `bank << 16 | offset` address, or null if unknown.
    pub addr: Option<u32>,
}

/// `load_symbols_str` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct LoadSymbolsStrParams {
    /// WLA-DX `.sym` text (`[labels]` / `[symbols]` / `[exports]` +
    /// `[definitions]` sections). Replaces the loaded table's entries of
    /// the chosen space, keeping the other space.
    pub text: String,
    /// `cpu` (default) or `aram` — see `load_symbols`.
    #[serde(default)]
    pub space: Option<String>,
}

/// `label_set` parameters: one debugger label.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct LabelSetParams {
    /// The memory, by its Mesen2 name: `SnesPrgRom`, `SnesWorkRam`,
    /// `SnesSaveRam`, `SnesRegister`, `SpcRam`, `Sa1InternalRam`,
    /// `GsuWorkRam`, … or a bus (`SnesMemory`, `SpcMemory`, `Sa1Memory`,
    /// `GsuMemory`) for an address with no memory behind it.
    pub memory: String,
    /// Offset of the first byte in that memory.
    pub address: u32,
    /// Bytes covered (default 1).
    #[serde(default)]
    pub length: Option<u32>,
    /// The name: letters, digits, `_`, `@`, not starting with a digit.
    /// Empty for a comment alone.
    #[serde(default)]
    pub name: String,
    /// A comment, lines separated by `\n`.
    #[serde(default)]
    pub comment: String,
}

/// `label_remove` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct LabelRemoveParams {
    /// The memory, by its Mesen2 name (see `label_set`).
    pub memory: String,
    /// Any byte of the label.
    pub address: u32,
}

/// `label_list` parameters.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct LabelListParams {
    /// Only the labels of this memory (Mesen2 name).
    #[serde(default)]
    pub memory: Option<String>,
    /// Leave out the default register labels.
    #[serde(default)]
    pub user_only: bool,
}

/// `label_list` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LabelListResult {
    /// The labels, by memory then address.
    pub labels: Vec<luna_api::Label>,
}

/// `label_remove` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LabelRemoveResult {
    /// The label removed, `null` if there was none at that byte.
    pub removed: Option<luna_api::Label>,
}

/// `labels_import` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct LabelsImportParams {
    /// A label file on the host, read by its extension: `.mlb` (Mesen2),
    /// `.dbg` (ca65 / cc65), `.sym` (WLA-DX into the symbol table, else
    /// bass into the labels).
    #[serde(default)]
    pub path: Option<String>,
    /// `.mlb` text in place of `path`.
    #[serde(default)]
    pub text: Option<String>,
    /// Keep the labels already there and merge the file's in (the file
    /// wins where they meet). Default: back to the default labels first,
    /// as Mesen2 does.
    #[serde(default)]
    pub merge: bool,
}

/// `labels_export` parameters.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct LabelsExportParams {
    /// Write the `.mlb` to this host path as well.
    #[serde(default)]
    pub path: Option<String>,
}

/// `labels_export` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LabelsExportResult {
    /// The `.mlb` text.
    pub text: String,
    /// Labels written.
    pub count: usize,
}

/// `listing` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ListingParams {
    /// `snes` (the 65C816, default) or `spc`.
    #[serde(default)]
    pub cpu: Option<String>,
    /// The address to show: the listing starts at the row it is on
    /// (default: the CPU's program counter).
    #[serde(default)]
    pub address: Option<u32>,
    /// A label or `.sym` name in place of `address`.
    #[serde(default)]
    pub symbol: Option<String>,
    /// Rows before that row (default 0).
    #[serde(default)]
    pub before: usize,
    /// Rows in all (default 40, at most 1000).
    #[serde(default)]
    pub rows: Option<usize>,
    /// Display options; Mesen2's defaults when absent.
    #[serde(default)]
    pub options: Option<luna_api::ListingOptions>,
}

/// `listing` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ListingResult {
    /// The rows, in address order.
    pub rows: Vec<luna_api::ListingRow>,
    /// Whether the code log is on (without it, only the code already
    /// logged, or none, is known).
    pub code_log: bool,
}

/// `enable_code_log` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct EnableCodeLogParams {
    /// Log from now on (`false` stops, keeping what was logged).
    pub on: bool,
}

/// `trace_logger_start` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TraceLoggerStartParams {
    /// `snes` (the 65C816, the default and for now the only one).
    #[serde(default)]
    pub cpu: Option<String>,
    /// The row format, in Mesen2's tags (`[Disassembly]`, `[A,4h]`,
    /// `[Scanline,3]`, `[Align,38]`…). Default: Mesen2's, built from
    /// `format_options`.
    #[serde(default)]
    pub format: Option<String>,
    /// What Mesen2's default format shows (its options, their defaults),
    /// when `format` is not given.
    #[serde(default)]
    pub format_options: Option<luna_api::TraceFormatOptions>,
    /// Only the instructions for which this expression (the debugger's
    /// language) holds, at the opcode fetch or at one of their accesses.
    #[serde(default)]
    pub condition: Option<String>,
    /// Names from the labels and the symbols (default true).
    #[serde(default)]
    pub use_labels: Option<bool>,
    /// Indent the disassembly by the stack depth (default false).
    #[serde(default)]
    pub indent_code: Option<bool>,
    /// Also write every row to this file, prefixed by the PC, as Mesen2's
    /// trace file (created or truncated; closed by `trace_logger_stop`).
    #[serde(default)]
    pub file: Option<String>,
}

/// `trace_logger_rows` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TraceLoggerRowsParams {
    /// How many of the last rows (default 100, at most 30 000).
    #[serde(default)]
    pub count: Option<usize>,
}

/// `trace_logger_rows` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct TraceLoggerRowsResult {
    /// The rows, oldest first.
    pub rows: Vec<luna_api::TraceRow>,
}

/// `trace_logger_stop` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TraceLoggerStopParams {
    /// `snes` (default).
    #[serde(default)]
    pub cpu: Option<String>,
}

/// `record_ticks` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RecordTicksParams {
    /// What to record, with the keys of `luna ticks --spec` (`format`,
    /// `tick`, `start`, `ticks`, `until_frame`, `input`, `poke`, `zone`,
    /// `shots`) as JSON. `input` may carry the script inline (`script`).
    pub spec: luna_api::TickSpec,
    /// Write the record to this file; without it, the record comes back in
    /// `record`.
    #[serde(default)]
    pub out: Option<String>,
    /// Folder of the `shots` pictures (required with `shots`).
    #[serde(default)]
    pub shots_dir: Option<String>,
    /// A WAV of the sound of the `shots.every_frame` interval (same frames
    /// as its images, from the same anchor tick). Needs `every_frame`.
    #[serde(default)]
    pub audio_out: Option<String>,
    /// Write the machine state (the blob of `save_state`) to
    /// `save_state_file` at this tick, just before the tick routine's first
    /// instruction, without changing the record; the arrival counts a resume
    /// needs go beside it, in `<save_state_file>.arrivals`. Needs
    /// `save_state_file`.
    #[serde(default)]
    pub save_state_at: Option<u64>,
    /// Where `save_state_at` writes its state.
    #[serde(default)]
    pub save_state_file: Option<String>,
    /// The machine stands on the arrival of this tick, from a state loaded
    /// with `load_state` (saved by `save_state_at`): the record resumes
    /// there, its first line numbered so. Without it the record starts from
    /// the machine as it is, counting from tick 1.
    #[serde(default)]
    pub resume_first_tick: Option<u64>,
    /// With `resume_first_tick`: the arrivals file written beside the state
    /// by `save_state_at` (`<save_state_file>.arrivals`). With it, `on`
    /// pokes, `until.hit` above 1, an input clocked by `at`, `tick.if` and
    /// `start` resume; without it they are refused.
    #[serde(default)]
    pub resume_arrivals_file: Option<String>,
}

/// `record_ticks` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct RecordTicksResult {
    /// How the record ended: `ticks`, `reason`, `failures`.
    pub outcome: luna_api::TickOutcome,
    /// Every tick asked for, every poke written, nothing failed.
    pub complete: bool,
    /// The record (JSONL), when no `out` was given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
}

/// `compare_ticks` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CompareTicksParams {
    /// The first `tick-record` file (JSONL).
    pub a: String,
    /// The second `tick-record` file.
    pub b: String,
    /// Compare only these zones (each in both records). Without it, both
    /// records must name the same zones.
    #[serde(default)]
    pub zones: Vec<String>,
    /// Also write every differing zone of every tick as CSV
    /// (`t,zone,first_offset,a,b,differing_bytes`) to this file.
    #[serde(default)]
    pub csv_out: Option<String>,
}

/// `tick_intervals` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct TickIntervalsParams {
    /// The `tick-record` file (JSONL), written by luna or by any program
    /// that writes the format.
    pub record: String,
    /// Cycles of one frame in the record's `clock.cycles` unit. Required
    /// unless the record is luna's (`snes_master` at the NTSC or PAL rate).
    #[serde(default)]
    pub frame_cycles: Option<u64>,
    /// Cycles per second of that unit, for the milliseconds (default: the
    /// header's rate for a luna record; otherwise no milliseconds).
    #[serde(default)]
    pub cycle_hz: Option<u64>,
    /// List the ticks lasting more than this many frames (fractional).
    #[serde(default)]
    pub over: Option<f64>,
    /// Also write every measured tick as CSV
    /// (`t,frame_delta,cycles,frames,ms,over`) to this file.
    #[serde(default)]
    pub csv_out: Option<String>,
}

/// The trace logger's CPU named `name`.
fn trace_cpu(name: Option<&str>) -> Result<luna_api::TraceCpu, ErrorData> {
    match name.unwrap_or("snes") {
        "snes" => Ok(luna_api::TraceCpu::Snes),
        other => Err(ErrorData::invalid_params(
            format!("cpu {other}: the trace logger follows `snes`"),
            None,
        )),
    }
}

/// The workspace file a workspace tool reads or writes.
fn workspace_target(em: &Emulator, path: Option<String>) -> Result<PathBuf, ErrorData> {
    path.map(PathBuf::from)
        .or_else(|| em.workspace_file())
        .ok_or_else(|| {
            ErrorData::invalid_params("no ROM loaded, or no settings folder: give `path`", None)
        })
}

/// The CPU a debugger tool asks for: `snes` (default) or `spc`.
fn listing_cpu(name: Option<&str>) -> Result<luna_api::ListingCpu, ErrorData> {
    match name {
        None | Some("snes" | "cpu") => Ok(luna_api::ListingCpu::Snes),
        Some("spc") => Ok(luna_api::ListingCpu::Spc),
        Some(other) => Err(ErrorData::invalid_params(
            format!("cpu `{other}`: `snes` or `spc`"),
            None,
        )),
    }
}

/// `watch` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct WatchParams {
    /// Watch entries, as Mesen2's Watch pane takes them: an expression,
    /// optionally `, H` / `, S` / `, U` / `, B` and a byte count 1-4;
    /// `[addr, count]` for count bytes.
    pub entries: Vec<String>,
    /// `snes` (default) or `spc`.
    #[serde(default)]
    pub cpu: Option<String>,
    /// The style when an entry names no format: `hex` (default),
    /// `decimal`, `binary`.
    #[serde(default)]
    pub style: Option<luna_api::WatchStyle>,
}

/// `watch` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WatchResult {
    /// One value per entry, in order.
    pub values: Vec<String>,
}

/// `goto` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct GotoParams {
    /// A label, bare hex digits (`8000` is `$8000`), or an expression.
    pub text: String,
    /// `snes` (default) or `spc`.
    #[serde(default)]
    pub cpu: Option<String>,
}

/// `goto` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct GotoResultOut {
    /// The address, `null` when the text names none in the CPU's space.
    pub address: Option<u32>,
}

/// `goto_all` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct GotoAllParams {
    /// The query: every term must match, case ignored; terms split at
    /// spaces and capitals (`PlayerX` is `player` and `x`).
    pub query: String,
    /// `snes` (default) or `spc`.
    #[serde(default)]
    pub cpu: Option<String>,
}

/// `goto_all` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct GotoAllResult {
    /// Those in view first, then names starting with the query, then by name.
    pub results: Vec<luna_api::GotoResult>,
}

/// `find` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct FindParams {
    /// The text to look for in the listing (instruction, effective
    /// address, value, comment; case ignored).
    pub text: String,
    /// Where to start: the row of this address (default: the PC's).
    #[serde(default)]
    pub from: Option<u32>,
    /// Look backward instead.
    #[serde(default)]
    pub backward: bool,
    /// `snes` (default) or `spc`.
    #[serde(default)]
    pub cpu: Option<String>,
    /// Listing options; Mesen2's defaults when absent.
    #[serde(default)]
    pub options: Option<luna_api::ListingOptions>,
}

/// `find` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FindResultOut {
    /// The row found, `null` when there is none.
    pub pos: Option<luna_api::ListingPos>,
}

/// `find_all` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct FindAllParams {
    /// The text to look for in the instruction rows of the whole space.
    pub text: String,
    /// Match its case.
    #[serde(default)]
    pub match_case: bool,
    /// Match it as a whole word.
    #[serde(default)]
    pub whole_word: bool,
    /// `snes` (default) or `spc`.
    #[serde(default)]
    pub cpu: Option<String>,
    /// Listing options; Mesen2's defaults when absent.
    #[serde(default)]
    pub options: Option<luna_api::ListingOptions>,
}

/// `find_all` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FindAllResult {
    /// Up to 500 rows, in address order.
    pub results: Vec<luna_api::FindResult>,
}

/// `workspace_save` / `workspace_load` parameters.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct WorkspaceParams {
    /// The workspace file; default the loaded ROM's, the one the GUI's
    /// Debugger window uses.
    #[serde(default)]
    pub path: Option<String>,
}

/// `workspace_save` / `workspace_load` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct WorkspaceResult {
    /// The file.
    pub path: String,
    /// Labels written or read.
    pub labels: usize,
    /// Breakpoints written or read.
    pub breakpoints: usize,
    /// Breakpoints read that could not be set (a CPU or a memory this
    /// cartridge lacks).
    pub missed: usize,
}

/// `functions` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FunctionsResult {
    /// Every subroutine entry the code log saw in the program ROM.
    pub functions: Vec<luna_api::FunctionRow>,
}

/// A memory named in a label tool.
fn label_memory(name: &str) -> Result<luna_api::MemoryKind, ErrorData> {
    luna_api::MemoryKind::from_name(name).ok_or_else(|| {
        let names: Vec<&str> = luna_api::MemoryKind::ALL.iter().map(|k| k.name()).collect();
        ErrorData::invalid_params(
            format!("unknown memory `{name}` (one of {})", names.join(", ")),
            None,
        )
    })
}

/// `symbol_for_addr` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SymbolForAddrParams {
    /// 24-bit `bank << 16 | offset` address (or a 16-bit ARAM offset
    /// with `space: "aram"`) to symbolise.
    pub addr: u32,
    /// `cpu` (default) or `aram` — which symbol space to look in.
    #[serde(default)]
    pub space: Option<String>,
}

/// `symbol_for_addr` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SymbolForAddrResult {
    /// Nearest preceding label in the same bank (`name` or
    /// `name+0xOFF`), or null when no table is loaded / no label
    /// precedes the address in its bank.
    pub symbol: Option<String>,
}

/// `sram_set` parameters.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SramSetParams {
    /// The battery-RAM image, base64-encoded (a `.srm` file's bytes).
    pub sram_base64: String,
}

/// `sram_get` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SramGetResult {
    /// The battery-backed SRAM image, base64-encoded. Empty when the
    /// cart has no SRAM.
    pub sram_base64: String,
    /// SRAM size in bytes.
    pub bytes: usize,
}

/// `export_spc` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ExportSpcResult {
    /// A standard `.spc` (v0.30) music snapshot, base64-encoded —
    /// playable in any SPC player.
    pub spc_base64: String,
    /// Blob size in bytes (always 0x10200).
    pub bytes: usize,
}

/// `decode_sprites` result.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct DecodeSpritesResult {
    /// All 128 OAM entries decoded (position, size, tile, palette,
    /// priority, flips, visibility).
    pub sprites: Vec<luna_api::SpriteInfo>,
}

/// Resolve an optional symbol name against the emulator's loaded table,
/// falling back to the numeric address. Unknown symbol → invalid-params.
fn resolve_addr(em: &Emulator, symbol: Option<&str>, numeric: u32) -> Result<u32, ErrorData> {
    match symbol {
        None => Ok(numeric),
        Some(name) => em.lookup_symbol(name).map_err(|e| match e {
            luna_api::SymbolError::Unknown(_) => {
                ErrorData::invalid_params(format!("{e} (is the right .sym loaded?)"), None)
            }
            luna_api::SymbolError::Ambiguous { .. } => {
                ErrorData::invalid_params(e.to_string(), None)
            }
        }),
    }
}

// ---------------- Server impl ----------------

#[rmcp::tool_router]
impl LunaServer {
    /// Build a new server backed by a freshly-constructed `Emulator`.
    #[must_use]
    pub fn new() -> Self {
        Self::with_emulator(Emulator::new())
    }

    /// Build a server around an existing (typically preloaded) `Emulator` —
    /// the `luna mcp --rom <path>` path, so a session starts with the ROM
    /// and symbols already in place instead of hunting for a host path.
    #[must_use]
    pub fn with_emulator(emulator: Emulator) -> Self {
        Self {
            emulator: Arc::new(Mutex::new(emulator)),
            interrupt: Arc::new(AtomicBool::new(false)),
            dsp1_trace_max: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            tool_router: Self::tool_router(),
        }
    }

    #[rmcp::tool(
        description = "Load a SNES ROM (.sfc / .smc) from a path on the host filesystem. \
                                Returns parsed cartridge metadata. Optional `force_mapper` \
                                (lorom/hirom/exhirom/sa1/superfx/dsp1/sdd1; spc7110 is \
                                recognised but not emulated, the load refuses it) bypasses \
                                header auto-detection for headerless or checksum-invalid \
                                homebrew; optional `force_region` (ntsc/pal) overrides the \
                                header's country byte — omit either to auto-detect."
    )]
    async fn load_rom(
        &self,
        Parameters(params): Parameters<LoadRomParams>,
    ) -> Result<rmcp::Json<LoadRomResult>, ErrorData> {
        let mapper = parse_force_mapper(params.force_mapper.as_deref())?;
        let region = parse_force_region(params.force_region.as_deref())?;
        let power_on = parse_power_on_param(params.power_on.as_deref())?;
        let info = {
            let mut em = self.emulator.lock().await;
            em.set_forced_region(region);
            em.set_power_on(power_on);
            let path = PathBuf::from(params.path);
            match mapper {
                Some(kind) => em.load_rom_forced(&path, kind),
                None => em.load_rom(&path),
            }
            .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(LoadRomResult {
            rom: info,
            power_on_seed: power_on_seed(power_on),
        }))
    }

    #[rmcp::tool(
        description = "Load a SNES ROM from base64-encoded bytes (no host file needed — \
                                e.g. a freshly assembled homebrew image). Same optional \
                                `force_mapper` / `force_region` as `load_rom`. Caveat: unlike \
                                the path-based `load_rom`, this does NOT search the firmware \
                                folder, so a cart needing coprocessor firmware (e.g. DSP-1) \
                                loads with the coprocessor inert — check `missing_firmware` \
                                in the result and prefer `load_rom` for those."
    )]
    async fn load_rom_bytes(
        &self,
        Parameters(params): Parameters<LoadRomBytesParams>,
    ) -> Result<rmcp::Json<LoadRomResult>, ErrorData> {
        let mapper = parse_force_mapper(params.force_mapper.as_deref())?;
        let region = parse_force_region(params.force_region.as_deref())?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(params.rom_base64.as_bytes())
            .map_err(|e| ErrorData::invalid_params(format!("bad base64: {e}"), None))?;
        let power_on = parse_power_on_param(params.power_on.as_deref())?;
        let info = {
            let mut em = self.emulator.lock().await;
            em.set_forced_region(region);
            em.set_power_on(power_on);
            match mapper {
                Some(kind) => em.load_rom_bytes_forced(bytes, kind),
                None => em.load_rom_bytes(bytes),
            }
            .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(LoadRomResult {
            rom: info,
            power_on_seed: power_on_seed(power_on),
        }))
    }

    #[rmcp::tool(
        description = "Read the cartridge coprocessor's work RAM (Super FX Game Pak \
                                RAM, SA-1 BW-RAM, …): `count` bytes from `offset`, ungated by \
                                the CPU-side bus mapping — the CLI `--dump-coproc-ram`. \
                                `bytes` is empty when the cart has no coprocessor RAM."
    )]
    async fn peek_coproc_ram(
        &self,
        Parameters(params): Parameters<PeekCoprocRamParams>,
    ) -> Result<rmcp::Json<MemoryResult>, ErrorData> {
        let ram = {
            let em = self.emulator.lock().await;
            em.coproc_ram().map_err(|e| api_err_to_mcp(&e))?
        }
        .unwrap_or_default();
        let start = (params.offset as usize).min(ram.len());
        let end = start.saturating_add(params.count as usize).min(ram.len());
        Ok(rmcp::Json(MemoryResult {
            bytes: ram[start..end].to_vec(),
        }))
    }

    #[rmcp::tool(
        description = "The 128 S-DSP registers (`$00-$7F`: per-voice VOL/PITCH/SRCN/ADSR/\
                                GAIN/ENVX/OUTX, master volumes, KON/KOFF/FLG/ENDX, echo, FIR) — \
                                what a `luna test` manifest `[asserts.dsp]` reads."
    )]
    async fn dsp_registers(&self) -> Result<rmcp::Json<MemoryResult>, ErrorData> {
        let regs = {
            let em = self.emulator.lock().await;
            em.dsp_registers().map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(MemoryResult {
            bytes: regs.to_vec(),
        }))
    }

    #[rmcp::tool(
        description = "Plug a device into a controller port (0 = P1, 1 = P2): `pad` \
                                (or `joypad`), `mouse`, `superscope`, `multitap`, or `none` \
                                for an unplugged port. Feed it afterwards with \
                                `set_joypad` (ports 2-4 = a multitap's pads B-D, players 3-5 \
                                when it is on port 2), `set_mouse`, or `set_superscope`."
    )]
    async fn set_port_device(
        &self,
        Parameters(params): Parameters<SetPortDeviceParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        let device = match luna_api::parse_port_device(&params.device) {
            Ok(d) => d,
            Err(e) => {
                return Err(ErrorData::invalid_params(e, None));
            }
        };
        {
            let mut em = self.emulator.lock().await;
            em.set_port_device(params.port, device)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(description = "Reset the loaded emulator to its power-on state. \
                                Errors if no ROM is currently loaded.")]
    async fn reset(&self) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.reset().map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Set the joypad button bitmask for controller `port` (0 = P1, \
                                1 = P2). Bit layout matches the SNES JOY1L/JOY1H pair: \
                                B(15) Y(14) Select(13) Start(12) Up(11) Down(10) Left(9) \
                                Right(8) A(7) X(6) L(5) R(4) + 4-bit signature. The press \
                                is latched on the next VBlank auto-read (one frame later) \
                                — hold the mask for at least 2 frames before reading back \
                                game state, then write 0 to release."
    )]
    async fn set_joypad(
        &self,
        Parameters(params): Parameters<SetJoypadParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.set_joypad(params.port, params.mask)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Step the CPU `count` instructions (or stop early if the CPU halts \
                                or panics). Returns how many were actually executed."
    )]
    async fn step(
        &self,
        Parameters(params): Parameters<StepParams>,
    ) -> Result<rmcp::Json<StepResult>, ErrorData> {
        // Interruptible like `run`: a long `step` used to hold the emulator
        // lock to the end, so `pause` could neither stop it nor be served.
        self.interrupt.store(false, Ordering::Relaxed);
        let executed = {
            let mut em = self.emulator.lock().await;
            em.step_interruptible(params.count, &self.interrupt)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(StepResult { executed }))
    }

    #[rmcp::tool(
        description = "Run instructions until the PPU completes one frame, bounded by \
                                `max_steps`. Useful for advancing the emulator one game frame at \
                                a time."
    )]
    async fn step_until_frame(
        &self,
        Parameters(params): Parameters<StepUntilFrameParams>,
    ) -> Result<rmcp::Json<StepResult>, ErrorData> {
        // Every run tool is interruptible: `max_steps` is caller-supplied
        // and unbounded, and without the flag a long call held the emulator
        // lock to the end with `pause` unable to reach it. Cleared BEFORE
        // queueing for the lock (see `run`).
        self.interrupt.store(false, Ordering::Relaxed);
        let executed = {
            let mut em = self.emulator.lock().await;
            em.step_until_frame_interruptible(params.max_steps, &self.interrupt)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(StepResult { executed }))
    }

    #[rmcp::tool(
        description = "Return a JSON snapshot of the emulator's full observable state — \
                                CPU registers, PPU registers + memory occupancy, APU / SPC700 / \
                                DSP, scheduler cursor, cumulative stats."
    )]
    async fn state(&self) -> rmcp::Json<StateResult> {
        let mut em = self.emulator.lock().await;
        rmcp::Json(StateResult { state: em.state() })
    }

    #[rmcp::tool(
        description = "Render the current PPU framebuffer as a base64 PNG. Default: the \
                                256×224 composited frame. `native: true`: the 512×448 capture \
                                (enable `set_native_capture` first). `bg: 1..=4`: one \
                                background layer in isolation."
    )]
    async fn screenshot(
        &self,
        Parameters(params): Parameters<ScreenshotParams>,
    ) -> Result<rmcp::Json<ScreenshotResult>, ErrorData> {
        if params.native && params.bg.is_some() {
            return Err(ErrorData::invalid_params(
                "`native` and `bg` are mutually exclusive",
                None,
            ));
        }
        let png = {
            let em = self.emulator.lock().await;
            match params.bg {
                Some(bg @ 1..=4) => {
                    em.render_frame_bg_png(usize::from(bg - 1), params.force_display)
                }
                Some(bg) => {
                    return Err(ErrorData::invalid_params(
                        format!("bg must be 1..=4, got {bg}"),
                        None,
                    ));
                }
                None if params.native => em.render_frame_png_native(),
                None => em.render_frame_png(params.force_display),
            }
            .map_err(|e| api_err_to_mcp(&e))?
        };
        // Report whatever the API actually rendered (hardcoding 256×224
        // would lie about the native / per-BG renders).
        let (width, height) = png_dimensions(&png);
        let png_base64 = b64(&png);
        Ok(rmcp::Json(ScreenshotResult {
            png_base64,
            width,
            height,
        }))
    }

    #[rmcp::tool(
        description = "Drain up to `max` stereo audio samples from the APU output \
                                queue. Returns interleaved [l, r, l, r, …] signed-16-bit samples \
                                at 32 040 Hz."
    )]
    async fn drain_audio(
        &self,
        Parameters(params): Parameters<DrainAudioParams>,
    ) -> Result<rmcp::Json<DrainAudioResult>, ErrorData> {
        let samples = {
            let mut em = self.emulator.lock().await;
            em.drain_audio(params.max).map_err(|e| api_err_to_mcp(&e))?
        };
        let frames = samples.len();
        let mut flat = Vec::with_capacity(frames * 2);
        for (l, r) in samples {
            flat.push(l);
            flat.push(r);
        }
        Ok(rmcp::Json(DrainAudioResult {
            samples: flat,
            frames,
        }))
    }

    #[rmcp::tool(
        description = "Read `count` bytes from the CPU bus starting at `bank:offset`. \
                                Reads go through MMIO when the address lands in a register range, \
                                so use non-MMIO regions for plain memory dumps."
    )]
    async fn peek_memory(
        &self,
        Parameters(params): Parameters<PeekMemoryParams>,
    ) -> Result<rmcp::Json<MemoryResult>, ErrorData> {
        let bytes = {
            let mut em = self.emulator.lock().await;
            let addr = resolve_addr(
                &em,
                params.symbol.as_deref(),
                (u32::from(params.bank) << 16) | u32::from(params.offset),
            )?;
            em.peek_memory((addr >> 16) as u8, addr as u16, params.count)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(MemoryResult { bytes }))
    }

    #[rmcp::tool(
        description = "Read `count` bytes from the SPC700's 64 KB ARAM at the given \
                                offset. Read-only; no bus side effects."
    )]
    async fn peek_aram(
        &self,
        Parameters(params): Parameters<PeekAramParams>,
    ) -> Result<rmcp::Json<MemoryResult>, ErrorData> {
        let bytes = {
            let em = self.emulator.lock().await;
            let offset = match &params.symbol {
                Some(name) => em.resolve_symbol_spc(name).ok_or_else(|| {
                    ErrorData::invalid_params(
                        format!("unknown ARAM symbol `{name}` (load with load_symbols {{space: \"aram\"}})"),
                        None,
                    )
                })?,
                None => params.offset,
            };
            em.peek_aram(offset, params.count)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(MemoryResult { bytes }))
    }

    #[rmcp::tool(
        description = "Read `count` bytes from the 64 KB VRAM at the given offset. \
                                Read-only."
    )]
    async fn peek_vram(
        &self,
        Parameters(params): Parameters<PeekVramParams>,
    ) -> Result<rmcp::Json<MemoryResult>, ErrorData> {
        let bytes = {
            let em = self.emulator.lock().await;
            em.peek_vram(params.offset, params.count)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(MemoryResult { bytes }))
    }

    #[rmcp::tool(
        description = "Write bytes directly into WRAM ($7E-$7F or the $00-3F/$80-BF \
                                low-RAM mirror) — inject a test state without a save-state. \
                                A byte at a non-WRAM address is ignored, not written; \
                                the result's `written` counts only the bytes that landed."
    )]
    async fn poke_memory(
        &self,
        Parameters(params): Parameters<PokeMemoryParams>,
    ) -> Result<rmcp::Json<PokeResult>, ErrorData> {
        let written = {
            let mut em = self.emulator.lock().await;
            let addr = resolve_addr(
                &em,
                params.symbol.as_deref(),
                (u32::from(params.bank) << 16) | u32::from(params.offset),
            )?;
            em.poke_memory((addr >> 16) as u8, addr as u16, &params.data)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(PokeResult { written }))
    }

    #[rmcp::tool(
        description = "Find every $7E-$7F WRAM address whose bytes match `pattern`. \
                                Returns the 24-bit addresses."
    )]
    async fn search_memory(
        &self,
        Parameters(params): Parameters<SearchMemoryParams>,
    ) -> Result<rmcp::Json<SearchResult>, ErrorData> {
        let addresses = {
            let em = self.emulator.lock().await;
            em.search_memory(&params.pattern)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(SearchResult { addresses }))
    }

    #[rmcp::tool(
        description = "Step the CPU until PB:PC reaches `pc` (24-bit) or `max_steps` \
                                instructions elapse. Returns whether the target was hit."
    )]
    async fn run_until_pc(
        &self,
        Parameters(params): Parameters<RunUntilPcParams>,
    ) -> Result<rmcp::Json<RunUntilResult>, ErrorData> {
        self.interrupt.store(false, Ordering::Relaxed);
        let hit = {
            let mut em = self.emulator.lock().await;
            let pc = resolve_addr(&em, params.symbol.as_deref(), params.pc)?;
            em.run_until_pc_interruptible(pc, params.max_steps, &self.interrupt)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(RunUntilResult { hit }))
    }

    #[rmcp::tool(
        description = "Run to the `hit`-th arrival (default 1) on `address` / `symbol` \
                                and force an NMI or an IRQ (`kind`) BEFORE that instruction, \
                                so a race the game wins by luck can be swept deterministically. \
                                A synthetic extra edge, not hardware: a frame can see two NMIs. \
                                Returns `{reached, delivered, reason, hits_seen, frame, line}`; \
                                `delivered` is false with a `reason` when `NMITIMEN.7` is clear \
                                (NMI), the I flag is set (IRQ) or the CPU is stopped, and when \
                                the arrival is not reached within `max_frames` (default 60)."
    )]
    async fn inject_interrupt_at(
        &self,
        Parameters(params): Parameters<InjectInterruptAtParams>,
    ) -> Result<rmcp::Json<InjectInterruptResult>, ErrorData> {
        if params.hit == 0 {
            return Err(ErrorData::invalid_params("hit counts from 1", None));
        }
        self.interrupt.store(false, Ordering::Relaxed);
        let found = {
            let mut em = self.emulator.lock().await;
            let pc = resolve_addr(&em, params.symbol.as_deref(), params.address)?;
            em.inject_interrupt_at(
                params.kind,
                pc,
                params.hit,
                params.max_frames,
                &self.interrupt,
            )
            .map_err(|e| api_err_to_mcp(&e))?
        };
        let (delivered, reason) = match found.outcome {
            Some(o) => (o.delivered, o.reason),
            None => (
                false,
                Some(format!(
                    "arrival {} not reached within {} frame(s) (reached {} time(s))",
                    params.hit, params.max_frames, found.hits_seen
                )),
            ),
        };
        Ok(rmcp::Json(InjectInterruptResult {
            reached: found.reached,
            delivered,
            reason,
            hits_seen: found.hits_seen,
            frame: found.frame,
            line: found.line,
        }))
    }

    #[rmcp::tool(
        description = "Search the interrupt races of a routine, as `luna race-sweep`: from the \
                                warmed-up state (`warm_until_pc` / `warm_frames`, else where the \
                                session stands) snapshot, run the baseline to the end \
                                (`until_pc` + `until_hit`, or `until_frame`), read the `compare` \
                                bytes (`SPEC` or `SPEC:COUNT`), then for each instruction \
                                address of `from`..`to` that the baseline executed, and each \
                                of `kinds` (nmi, irq), restore, force the interrupt before it, \
                                run to the same end and compare. Each trial is `identical`, \
                                `differs` (the bytes listed), `not_taken` (NMITIMEN.7 clear / \
                                I flag set: never a pass), `not_reached` or `end_not_reached` \
                                (a hang or lost wake-up). The window must hold no real \
                                interrupt of its own: the baseline counts them \
                                (`baseline_interrupts`) and the call is refused unless \
                                `allow_baseline_interrupt`, which makes the addresses inside \
                                the real handler `nested` (not run, never racy). Returns the schema-1 report with \
                                `summary.racy_addresses`. The synthetic edge is not hardware. \
                                The session is left at the warmed-up state."
    )]
    async fn race_sweep(
        &self,
        Parameters(p): Parameters<RaceSweepParams>,
    ) -> Result<rmcp::Json<luna_api::RaceSweepReport>, ErrorData> {
        let report = {
            let mut em = self.emulator.lock().await;
            let warm = match (&p.warm_until_pc, p.warm_frames) {
                (Some(_), Some(_)) => {
                    return Err(ErrorData::invalid_params(
                        "warm_until_pc and warm_frames are exclusive",
                        None,
                    ));
                }
                (Some(spec), None) => luna_api::RaceWarm::Pc {
                    spec: spec.clone(),
                    hit: p.warm_hit,
                },
                (None, Some(n)) => luna_api::RaceWarm::Frame(n),
                (None, None) => luna_api::RaceWarm::None,
            };
            let spec = em
                .race_sweep_spec(&luna_api::RaceSweepRequest {
                    from: p.from,
                    to: p.to,
                    kinds: p.kinds,
                    hit: p.hit,
                    until_pc: p.until_pc,
                    until_hit: p.until_hit,
                    until_frame: p.until_frame,
                    compare: p.compare,
                    max_steps: p.max_steps,
                    allow_baseline_interrupt: p.allow_baseline_interrupt,
                })
                .map_err(|e| api_err_to_mcp(&e))?;
            em.race_sweep_warm(&warm).map_err(|e| api_err_to_mcp(&e))?;
            em.race_sweep(&spec).map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(report))
    }

    #[rmcp::tool(
        description = "Step until the Super FX finishes a job (its `go` flag clears on \
                                STOP) or `max_steps` instructions elapse. Pairs with the \
                                `gsu` block of `state` to inspect a job's result without \
                                diffing a 200 000-line trace. Errors on a cart with no GSU."
    )]
    async fn run_until_gsu_stop(
        &self,
        Parameters(params): Parameters<RunUntilGsuParams>,
    ) -> Result<rmcp::Json<RunUntilResult>, ErrorData> {
        self.interrupt.store(false, Ordering::Relaxed);
        let hit = {
            let mut em = self.emulator.lock().await;
            em.run_until_gsu_interruptible(false, params.max_steps, &self.interrupt)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(RunUntilResult { hit }))
    }

    #[rmcp::tool(
        description = "Step until the Super FX starts a job (its `go` flag sets) or \
                                `max_steps` instructions elapse. The transition is what is \
                                watched, not the level: calling this while a job already \
                                runs waits for the NEXT one."
    )]
    async fn run_until_gsu_go(
        &self,
        Parameters(params): Parameters<RunUntilGsuParams>,
    ) -> Result<rmcp::Json<RunUntilResult>, ErrorData> {
        self.interrupt.store(false, Ordering::Relaxed);
        let hit = {
            let mut em = self.emulator.lock().await;
            em.run_until_gsu_interruptible(true, params.max_steps, &self.interrupt)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(RunUntilResult { hit }))
    }

    #[rmcp::tool(
        description = "Set a CPU register by name (a/x/y/sp/dp/pc/pb/db/p/e), or the \
                                SPC700's with `cpu: \"spc\"` (a/x/y/sp/pc/psw). For setting up a \
                                test state, or moving the PC, while stopped."
    )]
    async fn set_cpu_register(
        &self,
        Parameters(params): Parameters<SetRegisterParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            match listing_cpu(params.cpu.as_deref())? {
                luna_api::ListingCpu::Snes => em.set_cpu_register(&params.reg, params.val),
                luna_api::ListingCpu::Spc => em.set_spc_register(&params.reg, params.val),
            }
            .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Step until an instruction WRITES the 24-bit bus address `addr`, \
                                or `max_steps` elapse. Returns the writing PC + value (a memory \
                                write-breakpoint — e.g. catch what zeroes a pointer)."
    )]
    async fn run_until_mem_write(
        &self,
        Parameters(params): Parameters<MemBreakpointParams>,
    ) -> Result<rmcp::Json<MemBreakResult>, ErrorData> {
        self.interrupt.store(false, Ordering::Relaxed);
        let hit = {
            let mut em = self.emulator.lock().await;
            let addr = resolve_addr(&em, params.symbol.as_deref(), params.addr)?;
            em.run_until_mem_write_interruptible(addr, params.max_steps, &self.interrupt)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(match hit {
            Some((pc, value)) => MemBreakResult {
                hit: true,
                pc,
                value,
            },
            None => MemBreakResult {
                hit: false,
                pc: 0,
                value: 0,
            },
        }))
    }

    #[rmcp::tool(
        description = "Step until an instruction READS the 24-bit bus address `addr`, \
                                or `max_steps` elapse. Returns the reading PC + value."
    )]
    async fn run_until_mem_read(
        &self,
        Parameters(params): Parameters<MemBreakpointParams>,
    ) -> Result<rmcp::Json<MemBreakResult>, ErrorData> {
        self.interrupt.store(false, Ordering::Relaxed);
        let hit = {
            let mut em = self.emulator.lock().await;
            let addr = resolve_addr(&em, params.symbol.as_deref(), params.addr)?;
            em.run_until_mem_read_interruptible(addr, params.max_steps, &self.interrupt)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(match hit {
            Some((pc, value)) => MemBreakResult {
                hit: true,
                pc,
                value,
            },
            None => MemBreakResult {
                hit: false,
                pc: 0,
                value: 0,
            },
        }))
    }

    // ------------- Interactive-debugger surface (issue #65) -------------

    #[rmcp::tool(
        description = "Disassemble 65C816 instructions. Defaults: start at the live \
                                PB:PC with immediate-operand widths from the live M/X flags; \
                                override `addr` (24-bit), `lines` (default 16), `m8`/`x8` to \
                                inspect elsewhere. `is_pc` marks the live-PC line."
    )]
    async fn disasm_cpu(
        &self,
        Parameters(params): Parameters<DisasmCpuParams>,
    ) -> Result<rmcp::Json<DisasmResult>, ErrorData> {
        let lines = {
            let mut em = self.emulator.lock().await;
            let cpu = em.cpu_state().map_err(|e| api_err_to_mcp(&e))?;
            let addr = match &params.symbol {
                Some(_) => resolve_addr(&em, params.symbol.as_deref(), 0)?,
                None => params
                    .addr
                    .unwrap_or_else(|| (u32::from(cpu.pb) << 16) | u32::from(cpu.pc)),
            };
            let m8 = params.m8.unwrap_or(cpu.e || cpu.p & 0x20 != 0);
            let x8 = params.x8.unwrap_or(cpu.e || cpu.p & 0x10 != 0);
            em.disassemble_cpu(addr, params.lines.unwrap_or(16), m8, x8)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(DisasmResult { lines }))
    }

    #[rmcp::tool(
        description = "Disassemble SPC700 instructions from ARAM. Defaults: start at \
                                the live SPC PC; override `addr` (16-bit) and `lines` \
                                (default 16). `is_pc` marks the live-PC line."
    )]
    async fn disasm_spc(
        &self,
        Parameters(params): Parameters<DisasmSpcParams>,
    ) -> Result<rmcp::Json<DisasmResult>, ErrorData> {
        let lines = {
            let em = self.emulator.lock().await;
            let addr = match (&params.symbol, params.addr) {
                (Some(name), _) => em.resolve_symbol_spc(name).ok_or_else(|| {
                    ErrorData::invalid_params(
                        format!("unknown ARAM symbol `{name}` (load with load_symbols {{space: \"aram\"}})"),
                        None,
                    )
                })?,
                (None, Some(a)) => a,
                (None, None) => em.spc700_state().map_err(|e| api_err_to_mcp(&e))?.pc,
            };
            em.disassemble_spc(addr, params.lines.unwrap_or(16))
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(DisasmResult { lines }))
    }

    #[rmcp::tool(
        description = "Serialize the full machine state (CPU/PPU/APU/DMA/coproc/WRAM + \
                                mapper) to a versioned, ROM-hash-guarded blob, returned \
                                base64-encoded. Restore later with `load_state`."
    )]
    async fn save_state(&self) -> Result<rmcp::Json<SaveStateResult>, ErrorData> {
        let blob = {
            let em = self.emulator.lock().await;
            em.save_state().map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(SaveStateResult {
            bytes: blob.len(),
            state_base64: b64(&blob),
        }))
    }

    #[rmcp::tool(
        description = "Restore a save-state blob produced by `save_state` (base64). \
                                Rejected if the format version or the loaded ROM's hash \
                                mismatch — a state only loads against its own ROM."
    )]
    async fn load_state(
        &self,
        Parameters(params): Parameters<LoadStateParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        let blob = base64::engine::general_purpose::STANDARD
            .decode(&params.state_base64)
            .map_err(|e| ErrorData::invalid_params(format!("bad base64: {e}"), None))?;
        {
            let mut em = self.emulator.lock().await;
            em.load_state(&blob).map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Read all 256 CGRAM palette entries as raw BGR555 words \
                                (index 0 = backdrop). Read-only."
    )]
    async fn peek_cgram(&self) -> Result<rmcp::Json<CgramResult>, ErrorData> {
        let colors = {
            let em = self.emulator.lock().await;
            em.peek_cgram().map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(CgramResult { colors }))
    }

    #[rmcp::tool(
        description = "Read all 544 OAM bytes (512-byte low table + 32-byte high table) \
                                as raw bytes — sprite attributes for an OAM/sprite viewer. \
                                Read-only."
    )]
    async fn peek_oam(&self) -> Result<rmcp::Json<OamResult>, ErrorData> {
        let bytes = {
            let em = self.emulator.lock().await;
            em.peek_oam().map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(OamResult { bytes }))
    }

    #[rmcp::tool(
        description = "Audio fault analyzer, as `luna audio-check`: reads a WAV (state \
                                --audio-out) and reports gaps (a hole in a sound that was \
                                playing), clicks (a jump out of the signal's slope), saturation \
                                (clipped runs) and, with `voices_dir`, voice cuts (a voice that \
                                falls to silence with no release decay), each with its frame, \
                                time, measured numbers and threshold name. Frames are nominal \
                                (`region`). Returns the schema-1 report; `verdict` is `ok` or \
                                `faults`. Reads files only; the loaded ROM is untouched."
    )]
    async fn audio_check(
        &self,
        Parameters(p): Parameters<AudioCheckParams>,
    ) -> Result<rmcp::Json<luna_api::AudioReport>, ErrorData> {
        let bad = |e: String| ErrorData::invalid_params(e, None);
        let mut th = luna_api::AudioThresholds::default();
        macro_rules! set {
            ($($f:ident),*) => { $(if let Some(v) = p.$f { th.$f = v; })* };
        }
        set!(
            gap_floor,
            gap_level,
            gap_before,
            gap_min_frames,
            gap_max_frames,
            gap_edge_ratio,
            click_ratio,
            click_floor,
            sat_run,
            voice_level,
            voice_cut_samples,
            voice_decay_ratio
        );
        let opts = luna_api::AudioCheckOptions {
            region: luna_api::AudioRegion::parse(p.region.as_deref().unwrap_or("ntsc"))
                .map_err(bad)?,
            thresholds: th,
            fail_on: match &p.fail_on {
                Some(l) => luna_api::FaultKind::parse_list(&l.join(",")).map_err(bad)?,
                None => luna_api::FaultKind::DEFAULT_FAIL_ON.to_vec(),
            },
        };
        let report = luna_api::audio_check_files(
            std::path::Path::new(&p.path),
            p.voices_dir.as_deref().map(std::path::Path::new),
            &opts,
        )
        .map_err(bad)?;
        Ok(rmcp::Json(report))
    }

    #[rmcp::tool(
        description = "Audit a ROM file's header for a physical cartridge (repro board / \
                                flash): copier header, checksum, sizes, map byte, vectors, SRAM \
                                and chipset, country, title. Reads the file only; the loaded \
                                ROM is untouched. `ok` is false when any finding is `error` or \
                                `warn`."
    )]
    async fn cart_check(
        &self,
        Parameters(params): Parameters<CartCheckParams>,
    ) -> Result<rmcp::Json<CartCheckResult>, ErrorData> {
        let bytes = std::fs::read(&params.path).map_err(|e| {
            ErrorData::invalid_params(format!("cannot read {}: {e}", params.path), None)
        })?;
        let findings = luna_api::audit_cartridge_with(
            &bytes,
            luna_api::AuditOptions {
                no_sram: params.no_sram,
            },
        );
        let ok = findings
            .iter()
            .all(|f| f.severity == luna_api::Severity::Info);
        Ok(rmcp::Json(CartCheckResult {
            ok,
            findings: findings
                .into_iter()
                .map(|f| CartCheckFinding {
                    severity: f.severity.label().to_lowercase(),
                    code: f.code.to_string(),
                    message: f.message,
                })
                .collect(),
        }))
    }

    #[rmcp::tool(
        description = "Report this luna MCP server's version and the live tool catalogue, \
                                so a client can feature-detect instead of guessing from a stale \
                                --help. `version` is the luna release; `tools` is every \
                                registered tool name."
    )]
    async fn capabilities(&self) -> rmcp::Json<CapabilitiesResult> {
        let tools = self
            .tool_router
            .list_all()
            .iter()
            .map(|t| t.name.to_string())
            .collect();
        rmcp::Json(CapabilitiesResult {
            version: env!("CARGO_PKG_VERSION").to_string(),
            tools,
        })
    }

    #[rmcp::tool(
        description = "Render background layer `bg` (1..=4)'s full tilemap as a PNG \
                                (base64) — the whole scrollable field, not just the viewport. \
                                Mode 7 renders the 128×128 field on BG1."
    )]
    async fn render_tilemap(
        &self,
        Parameters(params): Parameters<RenderTilemapParams>,
    ) -> Result<rmcp::Json<PngResult>, ErrorData> {
        let png = {
            let em = self.emulator.lock().await;
            let idx = usize::from(params.bg.saturating_sub(1).min(3));
            em.render_tilemap_png(idx).map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(PngResult {
            png_base64: b64(&png),
        }))
    }

    #[rmcp::tool(
        description = "Render the VRAM tile set as a PNG (base64) decoded at `bpp` \
                                (2/4/8, default 4) using CGRAM `palette_row` (default 0)."
    )]
    async fn render_vram_tiles(
        &self,
        Parameters(params): Parameters<RenderVramTilesParams>,
    ) -> Result<rmcp::Json<PngResult>, ErrorData> {
        let png = {
            let em = self.emulator.lock().await;
            em.render_vram_tiles_png(params.bpp.unwrap_or(4), params.palette_row.unwrap_or(0))
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(PngResult {
            png_base64: b64(&png),
        }))
    }

    #[rmcp::tool(
        description = "Render the 256-colour CGRAM palette as a 16×16 swatch-grid PNG \
                                (base64); `cell` = pixels per swatch (default 16)."
    )]
    async fn render_palette(
        &self,
        Parameters(params): Parameters<RenderPaletteParams>,
    ) -> Result<rmcp::Json<PngResult>, ErrorData> {
        let png = {
            let em = self.emulator.lock().await;
            em.render_palette_png(params.cell.unwrap_or(16))
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(PngResult {
            png_base64: b64(&png),
        }))
    }

    #[rmcp::tool(
        description = "Render all 128 OAM sprites at native size with their OBJ \
                                palettes as a transparent-background PNG sprite sheet (base64)."
    )]
    async fn render_sprite_sheet(&self) -> Result<rmcp::Json<PngResult>, ErrorData> {
        let png = {
            let em = self.emulator.lock().await;
            em.render_sprite_sheet_png()
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(PngResult {
            png_base64: b64(&png),
        }))
    }

    #[rmcp::tool(
        description = "Start recording a per-instruction CPU trace (PC + registers), \
                                capped at `max_events`. Drain with `take_cpu_trace`."
    )]
    async fn enable_cpu_trace(
        &self,
        Parameters(params): Parameters<EnableCpuTraceParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_cpu_trace(params.max_events)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the recorded CPU trace (oldest first) and reset the ring. \
                                Enable first with `enable_cpu_trace`, then `step`."
    )]
    async fn take_cpu_trace(&self) -> Result<rmcp::Json<CpuTraceResult>, ErrorData> {
        let (events, syms) = {
            let mut em = self.emulator.lock().await;
            let events = em.take_cpu_trace_log().map_err(|e| api_err_to_mcp(&e))?;
            (events, em.symbols_cloned())
        };
        let lines = events
            .into_iter()
            .map(|ev| CpuTraceLine {
                mclk: ev.mclk_total,
                pc: ev.pc_full,
                a: ev.a,
                x: ev.x,
                y: ev.y,
                sp: ev.sp,
                p: ev.p,
                db: ev.db,
                dp: ev.dp,
                e: ev.e,
                symbol: syms.as_ref().and_then(|t| t.nearest(ev.pc_full)),
            })
            .collect();
        Ok(rmcp::Json(CpuTraceResult { events: lines }))
    }

    #[rmcp::tool(
        description = "Start recording every CPU bus access (PC, address, r/w, value, \
                                scanline/H-clock), capped at `max_events`. Optional filters: \
                                `bank` (e.g. 0x7E) and/or an inclusive offset range `lo`..=`hi` \
                                (e.g. 0x2100..0x21FF). Drain with `take_mem_trace`."
    )]
    async fn enable_mem_trace(
        &self,
        Parameters(params): Parameters<EnableMemTraceParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        if params.symbol.is_some()
            && (params.bank.is_some() || params.lo.is_some() || params.hi.is_some())
        {
            return Err(ErrorData::invalid_params(
                "`symbol` is mutually exclusive with `bank`/`lo`/`hi`",
                None,
            ));
        }
        let offset_filter = match (params.lo, params.hi) {
            (Some(lo), Some(hi)) if lo <= hi => Some((lo, hi)),
            (None, None) => None,
            _ => {
                return Err(ErrorData::invalid_params(
                    "offset filter needs both `lo` and `hi` with lo <= hi",
                    None,
                ));
            }
        };
        {
            let mut em = self.emulator.lock().await;
            let (bank, offset_filter) = match &params.symbol {
                Some(_) => {
                    let addr = resolve_addr(&em, params.symbol.as_deref(), 0)?;
                    let off = (addr & 0xFFFF) as u16;
                    (Some((addr >> 16) as u8), Some((off, off)))
                }
                None => (params.bank, offset_filter),
            };
            em.enable_mem_trace_filtered(
                params.max_events,
                luna_api::MemTraceFilter {
                    bank,
                    offsets: offset_filter,
                    only_offsets: params.offsets.clone(),
                    writes_only: params.writes_only.unwrap_or(false),
                },
            )
            .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the recorded memory-access trace (oldest first) and reset \
                                the ring. Enable first with `enable_mem_trace`, then `step`."
    )]
    async fn take_mem_trace(&self) -> Result<rmcp::Json<MemTraceResult>, ErrorData> {
        let (events, syms) = {
            let mut em = self.emulator.lock().await;
            let events = em.take_mem_trace_log().map_err(|e| api_err_to_mcp(&e))?;
            (events, em.symbols_cloned())
        };
        let lines = events
            .into_iter()
            .map(|ev| MemTraceLine {
                mclk: ev.mclk_total,
                pc: ev.pc_full,
                addr: ev.addr_full,
                kind: match ev.kind {
                    luna_api::MemEventKind::Read => "read".into(),
                    luna_api::MemEventKind::Write => "write".into(),
                    luna_api::MemEventKind::NmiSignal => "nmi".into(),
                    luna_api::MemEventKind::IrqSignal => "irq".into(),
                },
                value: ev.value,
                line: ev.line,
                hclock: ev.hclock,
                blank: ev.blank,
                force_blank: ev.force_blank,
                origin: ev.origin.label(),
                symbol: syms.as_ref().and_then(|t| t.nearest(ev.addr_full)),
            })
            .collect();
        Ok(rmcp::Json(MemTraceResult { events: lines }))
    }

    // ------------- WLA-DX symbols (issue #67) -------------

    #[rmcp::tool(
        description = "Load a WLA-DX `.sym` symbol file (the wlalink output every \
                                WLA-DX-built ROM ships). Once loaded: `disasm_cpu` lines carry \
                                the nearest label, cpu/mem traces are annotated, and the \
                                address-taking tools (`peek_memory`, `poke_memory`, \
                                `run_until_pc`, `run_until_mem_*`, `bp_add`) accept a `symbol` \
                                name instead of a numeric address."
    )]
    async fn load_symbols(
        &self,
        Parameters(params): Parameters<LoadSymbolsParams>,
    ) -> Result<rmcp::Json<LoadSymbolsResult>, ErrorData> {
        let space = parse_space(params.space.as_deref())?;
        let count = {
            let mut em = self.emulator.lock().await;
            match space {
                luna_api::SymbolSpace::Cpu => em.load_symbols(std::path::Path::new(&params.path)),
                luna_api::SymbolSpace::Aram => {
                    em.load_symbols_spc(std::path::Path::new(&params.path))
                }
            }
            .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(LoadSymbolsResult { count }))
    }

    #[rmcp::tool(
        description = "Resolve a loaded WLA-DX label to its 24-bit `bank:offset` \
                                address (null if unknown). A bare name also stands for the only \
                                label spelled `name.<suffix>` (a C `static`: `player_x` for \
                                `player_x.main`); several such labels are an error naming them."
    )]
    async fn resolve_symbol(
        &self,
        Parameters(params): Parameters<ResolveSymbolParams>,
    ) -> Result<rmcp::Json<ResolveSymbolResult>, ErrorData> {
        let space = parse_space(params.space.as_deref())?;
        let addr = {
            let em = self.emulator.lock().await;
            match space {
                luna_api::SymbolSpace::Cpu => match em.lookup_symbol(&params.name) {
                    Ok(addr) => Some(addr),
                    Err(luna_api::SymbolError::Unknown(_)) => None,
                    Err(e) => return Err(ErrorData::invalid_params(e.to_string(), None)),
                },
                luna_api::SymbolSpace::Aram => em.resolve_symbol_spc(&params.name).map(u32::from),
            }
        };
        Ok(rmcp::Json(ResolveSymbolResult { addr }))
    }

    #[rmcp::tool(
        description = "Load WLA-DX `.sym` text directly (no host file needed — e.g. the \
                                symbol output of an in-memory build). Replaces any loaded \
                                table; returns the parsed label count."
    )]
    async fn load_symbols_str(
        &self,
        Parameters(params): Parameters<LoadSymbolsStrParams>,
    ) -> Result<rmcp::Json<LoadSymbolsResult>, ErrorData> {
        let space = parse_space(params.space.as_deref())?;
        let count = {
            let mut em = self.emulator.lock().await;
            match space {
                luna_api::SymbolSpace::Cpu => em.load_symbols_str(&params.text),
                luna_api::SymbolSpace::Aram => em.load_symbols_spc_str(&params.text),
            }
        };
        Ok(rmcp::Json(LoadSymbolsResult { count }))
    }

    #[rmcp::tool(
        description = "Drop the loaded symbol table — disassembly and traces stop being \
                                annotated and symbol arguments stop resolving."
    )]
    async fn clear_symbols(&self) -> rmcp::Json<EmptyOk> {
        {
            let mut em = self.emulator.lock().await;
            em.clear_symbols();
        }
        rmcp::Json(EmptyOk { ok: true })
    }

    #[rmcp::tool(
        description = "Add or replace a debugger label: a name and/or a comment on bytes \
                                of a memory (Mesen2's model — a ROM label shows at every \
                                mirror). A label with the same name, or on one of the same \
                                bytes, is replaced. Disassembly, expressions and every tool that \
                                takes a `symbol` see it."
    )]
    async fn label_set(
        &self,
        Parameters(params): Parameters<LabelSetParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        let memory = label_memory(&params.memory)?;
        self.emulator
            .lock()
            .await
            .set_label(luna_api::Label {
                memory,
                address: params.address,
                length: params.length.unwrap_or(1),
                name: params.name,
                comment: params.comment,
            })
            .map_err(|e| api_err_to_mcp(&e))?;
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(description = "Remove the debugger label on a byte of a memory.")]
    async fn label_remove(
        &self,
        Parameters(params): Parameters<LabelRemoveParams>,
    ) -> Result<rmcp::Json<LabelRemoveResult>, ErrorData> {
        let memory = label_memory(&params.memory)?;
        let removed = self
            .emulator
            .lock()
            .await
            .remove_label(memory, params.address);
        Ok(rmcp::Json(LabelRemoveResult { removed }))
    }

    #[rmcp::tool(
        description = "List the debugger labels, by memory then address: the register \
                                defaults, the `<rom>.mlb` loaded next to the ROM, and what was \
                                set or imported since."
    )]
    async fn label_list(
        &self,
        Parameters(params): Parameters<LabelListParams>,
    ) -> Result<rmcp::Json<LabelListResult>, ErrorData> {
        let memory = params.memory.as_deref().map(label_memory).transpose()?;
        let defaults: Vec<luna_api::Label> = if params.user_only {
            luna_api::LabelStore::with_defaults()
                .iter()
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let labels = self
            .emulator
            .lock()
            .await
            .labels()
            .into_iter()
            .filter(|l| memory.is_none_or(|m| l.memory == m))
            .filter(|l| !defaults.contains(l))
            .collect();
        Ok(rmcp::Json(LabelListResult { labels }))
    }

    #[rmcp::tool(
        description = "Import a label file: a Mesen2 `.mlb` (`Memory:ADDR[-END]:Name[:Comment]` \
                                lines) from a host `path` or as `text`; by `path`, a ca65 \
                                `.dbg` or a bass `.sym` too, read as Mesen2 reads them. Returns the lines \
                                imported, the lines that did not parse, and the lines skipped \
                                for a memory this cartridge lacks."
    )]
    async fn labels_import(
        &self,
        Parameters(params): Parameters<LabelsImportParams>,
    ) -> Result<rmcp::Json<luna_api::MlbImport>, ErrorData> {
        let mut em = self.emulator.lock().await;
        let r = match (params.path, params.text) {
            (Some(p), None) => em.load_label_file(std::path::Path::new(&p), !params.merge),
            (None, Some(t)) => em.import_labels_mlb(&t, !params.merge),
            _ => {
                return Err(ErrorData::invalid_params(
                    "give `path` or `text`, not both",
                    None,
                ));
            }
        }
        .map_err(|e| api_err_to_mcp(&e))?;
        drop(em);
        Ok(rmcp::Json(r))
    }

    #[rmcp::tool(
        description = "Every debugger label as a Mesen2 `.mlb` file (the defaults \
                                included, as Mesen2 writes them), returned as text and written \
                                to `path` if given."
    )]
    async fn labels_export(
        &self,
        Parameters(params): Parameters<LabelsExportParams>,
    ) -> Result<rmcp::Json<LabelsExportResult>, ErrorData> {
        let (text, count) = {
            let em = self.emulator.lock().await;
            (em.export_labels_mlb(), em.labels().len())
        };
        if let Some(p) = &params.path {
            std::fs::write(p, &text)
                .map_err(|e| ErrorData::invalid_params(format!("{p}: {e}"), None))?;
        }
        Ok(rmcp::Json(LabelsExportResult { text, count }))
    }

    #[rmcp::tool(
        description = "Log which bytes the 65C816 and the SPC700 run as code, with the \
                                widths they ran with, where calls and jumps land, and what \
                                is decoded ahead: what `listing` knows code by. Off by \
                                default; costs a few percent of speed while on."
    )]
    async fn enable_code_log(
        &self,
        Parameters(params): Parameters<EnableCodeLogParams>,
    ) -> rmcp::Json<EmptyOk> {
        self.emulator.lock().await.enable_code_log(params.on);
        rmcp::Json(EmptyOk { ok: true })
    }

    #[rmcp::tool(
        description = "Start Mesen2's trace logger: one text row per instruction the \
                                CPU runs from now on, in Mesen2's format (disassembly, \
                                effective address, value, registers, flags, scanline and \
                                dot by default), optionally only where a condition holds \
                                and also to a file. Read the rows with `trace_logger_rows`."
    )]
    async fn trace_logger_start(
        &self,
        Parameters(params): Parameters<TraceLoggerStartParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        let cpu = trace_cpu(params.cpu.as_deref())?;
        let format = params.format.or_else(|| {
            params
                .format_options
                .map(|o| luna_api::auto_format(cpu, &o))
        });
        let options = luna_api::TraceOptions {
            format,
            condition: params.condition.unwrap_or_default(),
            use_labels: params.use_labels.unwrap_or(true),
            indent_code: params.indent_code.unwrap_or(false),
        };
        let mut em = self.emulator.lock().await;
        em.trace_logger_start(cpu, &options)
            .map_err(|e| api_err_to_mcp(&e))?;
        if let Some(path) = params.file {
            em.trace_file_start(std::path::Path::new(&path))
                .map_err(|e| ErrorData::invalid_params(format!("{path}: {e}"), None))?;
        }
        drop(em);
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "The trace logger's last rows (`trace_logger_start`), oldest first: \
                                each with its PC, its bytes and its text."
    )]
    async fn trace_logger_rows(
        &self,
        Parameters(params): Parameters<TraceLoggerRowsParams>,
    ) -> rmcp::Json<TraceLoggerRowsResult> {
        let count = params.count.unwrap_or(100).min(luna_api::TRACE_ROWS);
        let rows = self.emulator.lock().await.trace_logger_rows(count);
        rmcp::Json(TraceLoggerRowsResult { rows })
    }

    #[rmcp::tool(description = "Stop the trace logger, drop its rows and close its file.")]
    async fn trace_logger_stop(
        &self,
        Parameters(params): Parameters<TraceLoggerStopParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        let cpu = trace_cpu(params.cpu.as_deref())?;
        let mut em = self.emulator.lock().await;
        em.trace_logger_stop(cpu);
        let closed = em.trace_file_stop();
        drop(em);
        closed.map_err(|e| api_err_to_mcp(&e))?;
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Record named memory zones at every tick of a game, as `tick-record` JSONL \
                                (a header, one line per tick, an end line): the spec of `luna ticks`, \
                                as JSON. Records from the current state: arrivals count from the call, \
                                so load or reset the ROM first for a record from power-on. `shots` \
                                may be `every_frame` (a PNG per frame from an anchor tick) and \
                                `audio_out` the WAV of the same frames. A doubtful \
                                spec is refused before anything runs."
    )]
    async fn record_ticks(
        &self,
        Parameters(params): Parameters<RecordTicksParams>,
    ) -> Result<rmcp::Json<RecordTicksResult>, ErrorData> {
        let shots_dir = params.shots_dir.as_deref().map(std::path::Path::new);
        if params.resume_arrivals_file.is_some() && params.resume_first_tick.is_none() {
            return Err(ErrorData::invalid_params(
                "resume_arrivals_file goes with resume_first_tick".to_string(),
                None,
            ));
        }
        let arrivals = params
            .resume_arrivals_file
            .as_deref()
            .map(|f| luna_api::TickArrivals::read(std::path::Path::new(f)))
            .transpose()
            .map_err(|e| ErrorData::invalid_params(e, None))?;
        let options = luna_api::TickRecordOptions {
            base_dir: std::path::Path::new("."),
            shots_dir,
            audio_out: params.audio_out.as_deref().map(std::path::Path::new),
            save_state_at: match (params.save_state_at, params.save_state_file.as_deref()) {
                (Some(n), Some(file)) => Some((n, std::path::Path::new(file))),
                (None, None) => None,
                _ => {
                    return Err(ErrorData::invalid_params(
                        "save_state_at and save_state_file go together".to_string(),
                        None,
                    ));
                }
            },
            resume: params
                .resume_first_tick
                .map(|first_tick| luna_api::TickResume {
                    first_tick,
                    arrivals: arrivals.as_ref(),
                }),
        };
        let mut em = self.emulator.lock().await;
        let (outcome, record) = if let Some(path) = &params.out {
            let mut file = std::io::BufWriter::new(
                std::fs::File::create(path)
                    .map_err(|e| ErrorData::invalid_params(format!("{path}: {e}"), None))?,
            );
            let outcome = em
                .record_ticks(&params.spec, &options, &mut file)
                .map_err(|e| ErrorData::invalid_params(e, None))?;
            (outcome, None)
        } else {
            let mut buf = Vec::new();
            let outcome = em
                .record_ticks(&params.spec, &options, &mut buf)
                .map_err(|e| ErrorData::invalid_params(e, None))?;
            (outcome, Some(String::from_utf8_lossy(&buf).into_owned()))
        };
        drop(em);
        Ok(rmcp::Json(RecordTicksResult {
            complete: outcome.complete(),
            outcome,
            record,
        }))
    }

    #[rmcp::tool(
        description = "Compare two `tick-record` files (as `luna ticks --compare`) and report the \
                                first tick where a zone differs: its tick, zone, byte offset and both \
                                bytes, with the number of ticks compared and diverging. Ticks are \
                                paired by `t`; frame, cycles and beam are never compared. A record \
                                that is shorter diverges by `length`; one without its end line is \
                                flagged `truncated`. Records naming different zones are refused \
                                unless `zones` restricts the comparison. Needs no ROM."
    )]
    async fn compare_ticks(
        &self,
        Parameters(params): Parameters<CompareTicksParams>,
    ) -> Result<rmcp::Json<luna_api::TickComparison>, ErrorData> {
        let open = |path: &str| {
            std::fs::File::open(path)
                .map(std::io::BufReader::new)
                .map_err(|e| ErrorData::invalid_params(format!("{path}: {e}"), None))
        };
        let comparison = luna_api::compare_tick_records(
            open(&params.a)?,
            open(&params.b)?,
            &luna_api::CompareOptions {
                zones: params.zones,
            },
        )
        .map_err(|e| ErrorData::invalid_params(e, None))?;
        if let Some(path) = &params.csv_out {
            let mut file = std::io::BufWriter::new(
                std::fs::File::create(path)
                    .map_err(|e| ErrorData::invalid_params(format!("{path}: {e}"), None))?,
            );
            comparison
                .write_csv(&mut file)
                .and_then(|()| std::io::Write::flush(&mut file))
                .map_err(|e| ErrorData::invalid_params(format!("{path}: {e}"), None))?;
        }
        Ok(rmcp::Json(comparison))
    }

    #[rmcp::tool(
        description = "How long each tick of a `tick-record` file lasted (as `luna ticks \
                                --intervals`): from one arrival on the tick routine to the next, in \
                                frames and milliseconds, with the mean, the longest tick and, with \
                                `over`, the ticks lasting more than that many frames. This is NOT \
                                `luna profile`'s lag (a full frame, whose NMI found the CPU running). \
                                A luna record converts by its header; another `clock.cycles` unit \
                                needs `frame_cycles`. Needs no ROM."
    )]
    async fn tick_intervals(
        &self,
        Parameters(params): Parameters<TickIntervalsParams>,
    ) -> Result<rmcp::Json<luna_api::TickIntervals>, ErrorData> {
        let file = std::fs::File::open(&params.record)
            .map(std::io::BufReader::new)
            .map_err(|e| ErrorData::invalid_params(format!("{}: {e}", params.record), None))?;
        let intervals = luna_api::tick_intervals(
            file,
            &luna_api::IntervalOptions {
                frame_cycles: params.frame_cycles,
                cycle_hz: params.cycle_hz,
                over: params.over,
            },
        )
        .map_err(|e| ErrorData::invalid_params(e, None))?;
        if let Some(path) = &params.csv_out {
            let mut out = std::io::BufWriter::new(
                std::fs::File::create(path)
                    .map_err(|e| ErrorData::invalid_params(format!("{path}: {e}"), None))?,
            );
            intervals
                .write_csv(&mut out)
                .and_then(|()| std::io::Write::flush(&mut out))
                .map_err(|e| ErrorData::invalid_params(format!("{path}: {e}"), None))?;
        }
        Ok(rmcp::Json(intervals))
    }

    #[rmcp::tool(
        description = "The debugger's code listing, as Mesen2's Disassembly pane draws \
                                it: the whole address space, code the code log knows \
                                disassembled with labels, comments, the effective address \
                                each instruction would reach now and the value there; what is \
                                not code collapsed into `unidentified` / `data` / `unmapped` \
                                blocks. Turn `enable_code_log` on and run first."
    )]
    async fn listing(
        &self,
        Parameters(params): Parameters<ListingParams>,
    ) -> Result<rmcp::Json<ListingResult>, ErrorData> {
        let cpu = listing_cpu(params.cpu.as_deref())?;
        let opts = params.options.unwrap_or_default();
        let count = params.rows.unwrap_or(40).min(1000);
        let em = self.emulator.lock().await;
        let address = match (params.symbol.as_deref(), params.address) {
            (Some(name), _) => match cpu {
                luna_api::ListingCpu::Snes => resolve_addr(&em, Some(name), 0)?,
                luna_api::ListingCpu::Spc => em
                    .label_address(name, luna_api::MemoryKind::SpcMemory)
                    .map_err(|e| api_err_to_mcp(&e))?
                    .or_else(|| em.resolve_symbol_spc(name).map(u32::from))
                    .ok_or_else(|| {
                        ErrorData::invalid_params(format!("unknown SPC700 name `{name}`"), None)
                    })?,
            },
            (None, Some(a)) => a,
            (None, None) => match cpu {
                luna_api::ListingCpu::Snes => {
                    let c = em.cpu_state().map_err(|e| api_err_to_mcp(&e))?;
                    (u32::from(c.pb) << 16) | u32::from(c.pc)
                }
                luna_api::ListingCpu::Spc => {
                    u32::from(em.spc700_state().map_err(|e| api_err_to_mcp(&e))?.pc)
                }
            },
        };
        let pos = em
            .listing_pos_of(cpu, address, opts)
            .and_then(|p| em.listing_back(cpu, p, params.before, opts))
            .map_err(|e| api_err_to_mcp(&e))?;
        let rows = em
            .listing(cpu, pos, count, opts)
            .map_err(|e| api_err_to_mcp(&e))?;
        let code_log = em.code_logging();
        drop(em);
        Ok(rmcp::Json(ListingResult { rows, code_log }))
    }

    #[rmcp::tool(
        description = "Watch values as Mesen2's Watch pane shows them: each entry an \
                                expression with an optional `, H2` / `, S` / `, U` / `, B` \
                                format, or `[addr, count]` for bytes; `style` (`hex`, \
                                `decimal`, `binary`) when an entry names none. Errors read \
                                `<invalid expression>`, `<division by zero>`, `<label out of \
                                scope>`."
    )]
    async fn watch(
        &self,
        Parameters(params): Parameters<WatchParams>,
    ) -> Result<rmcp::Json<WatchResult>, ErrorData> {
        let cpu = match params.cpu.as_deref() {
            None | Some("snes" | "cpu") => luna_api::ExprCpu::Snes,
            Some("spc") => luna_api::ExprCpu::Spc,
            Some(other) => {
                return Err(ErrorData::invalid_params(
                    format!("cpu `{other}`: `snes` or `spc`"),
                    None,
                ));
            }
        };
        let style = params.style.unwrap_or_default();
        let em = self.emulator.lock().await;
        let values = params
            .entries
            .iter()
            .map(|e| em.watch_value(e, cpu, style))
            .collect();
        drop(em);
        Ok(rmcp::Json(WatchResult { values }))
    }

    #[rmcp::tool(
        description = "Mesen2's Go To: the address a label, bare hex digits (`8000` is \
                                `$8000`) or an expression (`{$FFEA}`, `pc+4`) names, in the \
                                CPU's space; `null` when none."
    )]
    async fn goto(
        &self,
        Parameters(params): Parameters<GotoParams>,
    ) -> Result<rmcp::Json<GotoResultOut>, ErrorData> {
        let cpu = listing_cpu(params.cpu.as_deref())?;
        let address = self.emulator.lock().await.goto_address(cpu, &params.text);
        Ok(rmcp::Json(GotoResultOut { address }))
    }

    #[rmcp::tool(
        description = "Mesen2's Go To All: the labels and `.sym` names of a CPU matching a \
                                query (every term, case ignored, terms split at spaces and \
                                capitals), with the memory they name and where the CPU sees \
                                them now (`null` when out of view)."
    )]
    async fn goto_all(
        &self,
        Parameters(params): Parameters<GotoAllParams>,
    ) -> Result<rmcp::Json<GotoAllResult>, ErrorData> {
        let cpu = listing_cpu(params.cpu.as_deref())?;
        let results = self.emulator.lock().await.goto_all(cpu, &params.query);
        Ok(rmcp::Json(GotoAllResult { results }))
    }

    #[rmcp::tool(
        description = "Find in the code listing: the next row (or the previous, \
                                `backward`) after `from` whose instruction, effective \
                                address, value or comment contains `text`, case ignored, \
                                wrapping round the space; `null` when there is none."
    )]
    async fn find(
        &self,
        Parameters(params): Parameters<FindParams>,
    ) -> Result<rmcp::Json<FindResultOut>, ErrorData> {
        let cpu = listing_cpu(params.cpu.as_deref())?;
        let opts = params.options.unwrap_or_default();
        let em = self.emulator.lock().await;
        let from = match params.from {
            Some(a) => a,
            None => match cpu {
                luna_api::ListingCpu::Snes => {
                    let c = em.cpu_state().map_err(|e| api_err_to_mcp(&e))?;
                    (u32::from(c.pb) << 16) | u32::from(c.pc)
                }
                luna_api::ListingCpu::Spc => {
                    u32::from(em.spc700_state().map_err(|e| api_err_to_mcp(&e))?.pc)
                }
            },
        };
        let pos = em
            .listing_pos_of(cpu, from, opts)
            .and_then(|p| em.listing_find(cpu, p, &params.text, !params.backward, opts))
            .map_err(|e| api_err_to_mcp(&e))?;
        drop(em);
        Ok(rmcp::Json(FindResultOut { pos }))
    }

    #[rmcp::tool(
        description = "Mesen2's Find All Occurrences: up to 500 instruction rows of the \
                                whole listing containing `text` (optionally matching its \
                                case, as a whole word), with their text and effective address."
    )]
    async fn find_all(
        &self,
        Parameters(params): Parameters<FindAllParams>,
    ) -> Result<rmcp::Json<FindAllResult>, ErrorData> {
        let cpu = listing_cpu(params.cpu.as_deref())?;
        let opts = params.options.unwrap_or_default();
        let results = self
            .emulator
            .lock()
            .await
            .listing_find_all(
                cpu,
                &params.text,
                params.match_case,
                params.whole_word,
                opts,
            )
            .map_err(|e| api_err_to_mcp(&e))?;
        Ok(rmcp::Json(FindAllResult { results }))
    }

    #[rmcp::tool(
        description = "The function list (65C816): every subroutine entry the code log \
                                saw in the program ROM (calls, BRK / COP, NMI / IRQ \
                                handlers), with its label and where the CPU sees it now. \
                                Turn `enable_code_log` on and run first."
    )]
    async fn functions(&self) -> rmcp::Json<FunctionsResult> {
        let functions = self.emulator.lock().await.functions();
        rmcp::Json(FunctionsResult { functions })
    }

    #[rmcp::tool(
        description = "Save the session's debugger workspace (the labels set, every \
                                breakpoint with its condition, mark and state) to the ROM's \
                                workspace file, the one the GUI's Debugger window loads, or to \
                                `path`. Watches and window settings already in the file stay."
    )]
    async fn workspace_save(
        &self,
        Parameters(params): Parameters<WorkspaceParams>,
    ) -> Result<rmcp::Json<WorkspaceResult>, ErrorData> {
        let em = self.emulator.lock().await;
        let path = workspace_target(&em, params.path)?;
        let mut ws = em.workspace().map_err(|e| api_err_to_mcp(&e))?;
        drop(em);
        if let Ok(old) = luna_api::Workspace::load(&path) {
            ws.watches = old.watches;
            ws.front_end = old.front_end;
        }
        ws.save(&path).map_err(|e| api_err_to_mcp(&e))?;
        Ok(rmcp::Json(WorkspaceResult {
            path: path.display().to_string(),
            labels: ws.labels.len(),
            breakpoints: ws.breakpoints.len(),
            missed: 0,
        }))
    }

    #[rmcp::tool(
        description = "Load a debugger workspace (the ROM's file by default, as the GUI \
                                does at each ROM load): its labels over those set, its \
                                breakpoints added."
    )]
    async fn workspace_load(
        &self,
        Parameters(params): Parameters<WorkspaceParams>,
    ) -> Result<rmcp::Json<WorkspaceResult>, ErrorData> {
        let mut em = self.emulator.lock().await;
        let path = workspace_target(&em, params.path)?;
        let ws = luna_api::Workspace::load(&path).map_err(|e| api_err_to_mcp(&e))?;
        let missed = em.apply_workspace(&ws).map_err(|e| api_err_to_mcp(&e))?;
        drop(em);
        Ok(rmcp::Json(WorkspaceResult {
            path: path.display().to_string(),
            labels: ws.labels.len(),
            breakpoints: ws.breakpoints.len(),
            missed,
        }))
    }

    #[rmcp::tool(
        description = "What the Debugger window's Status pane shows (65C816): registers \
                                and flags, master clocks, pending NMI / H/V IRQ / coprocessor \
                                IRQ, the PPU's H clock, dot and scanline, its VRAM / OAM / \
                                CGRAM addresses, the stack from SP+1 to the end of its page."
    )]
    async fn debugger_status(&self) -> Result<rmcp::Json<luna_api::DebuggerStatus>, ErrorData> {
        let status = self
            .emulator
            .lock()
            .await
            .debugger_status()
            .map_err(|e| api_err_to_mcp(&e))?;
        Ok(rmcp::Json(status))
    }

    #[rmcp::tool(
        description = "Reverse symbol lookup: 24-bit address → nearest preceding label \
                                in the same bank (`name` or `name+0xOFF`), null if none. The \
                                inverse of `resolve_symbol`."
    )]
    async fn symbol_for_addr(
        &self,
        Parameters(params): Parameters<SymbolForAddrParams>,
    ) -> Result<rmcp::Json<SymbolForAddrResult>, ErrorData> {
        let space = parse_space(params.space.as_deref())?;
        let symbol = {
            let em = self.emulator.lock().await;
            match space {
                luna_api::SymbolSpace::Cpu => em.symbol_for_addr(params.addr),
                luna_api::SymbolSpace::Aram => {
                    let addr = u16::try_from(params.addr).map_err(|_| {
                        ErrorData::invalid_params("aram addr must fit in 16 bits", None)
                    })?;
                    em.symbol_for_aram_addr(addr)
                }
            }
        };
        Ok(rmcp::Json(SymbolForAddrResult { symbol }))
    }

    // ------------- Persistence + media parity (issue #173) -------------

    #[rmcp::tool(
        description = "Read the battery-backed SRAM image, base64-encoded (what the CLI \
                                writes with --srm-out). Empty when the cart has no SRAM."
    )]
    async fn sram_get(&self) -> rmcp::Json<SramGetResult> {
        let sram = {
            let em = self.emulator.lock().await;
            em.sram()
        };
        rmcp::Json(SramGetResult {
            bytes: sram.len(),
            sram_base64: b64(&sram),
        })
    }

    #[rmcp::tool(
        description = "Load a battery-RAM image (base64 of a .srm file) into the cart — \
                                the CLI's --srm-in. Load it before the game reads its save."
    )]
    async fn sram_set(
        &self,
        Parameters(params): Parameters<SramSetParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        let data = base64::engine::general_purpose::STANDARD
            .decode(params.sram_base64.as_bytes())
            .map_err(|e| ErrorData::invalid_params(format!("bad base64: {e}"), None))?;
        {
            let mut em = self.emulator.lock().await;
            em.load_sram(&data).map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Export the current APU state as a standard .spc music snapshot \
                                (v0.30, base64) — playable in any SPC player. Capture while \
                                the tune of interest is playing."
    )]
    async fn export_spc(&self) -> Result<rmcp::Json<ExportSpcResult>, ErrorData> {
        let blob = {
            let em = self.emulator.lock().await;
            em.export_spc().map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(ExportSpcResult {
            bytes: blob.len(),
            spc_base64: b64(&blob),
        }))
    }

    #[rmcp::tool(
        description = "Decode all 128 OAM sprite entries into a structured list \
                                (position, size, tile, palette, priority, flips, visibility) — \
                                the queryable version of `render_sprite_sheet`."
    )]
    async fn decode_sprites(&self) -> Result<rmcp::Json<DecodeSpritesResult>, ErrorData> {
        let sprites = {
            let em = self.emulator.lock().await;
            em.decode_sprites().map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(DecodeSpritesResult { sprites }))
    }

    // ------------- Breakpoint registry (issue #66) -------------

    #[rmcp::tool(
        description = "Register a breakpoint. kind='exec': halt BEFORE the instruction \
                                at 24-bit PB:PC `addr` executes. kind='mem': watchpoint over the \
                                inclusive bus range `addr`..=`hi` (default single address), firing \
                                on reads (`on_read`) and/or writes (`on_write`, default true); \
                                halts AFTER the accessing instruction with its PC/addr/value. \
                                `condition`: an expression in Mesen2's language (see `eval`) that \
                                must be non-zero for it to fire (`value`/`address` are the access). \
                                `mark`: count the hit instead of halting. \
                                `memory`: watch VRAM, CGRAM, OAM (through the PPU's ports) or the \
                                SPC700's SpcMemory / SpcRam / SpcRom instead of the CPU bus; an \
                                SPC700 watch stops it just after the access. `cpu` ('spc', \
                                'sa1', 'gsu', 'dsp') puts an exec breakpoint on another CPU: it halts standing \
                                at the start of the instruction, its condition evaluated for that \
                                CPU (ARAM `addr` / `symbol` for the SPC700; kind='spc_exec' is \
                                the short form). Memory 'Sa1Memory' / 'GsuMemory' / 'DspDataRam' watches that chip's memory. \
                                kind='forbid': a range `addr`..=`hi` of the `cpu`'s code (its bus, \
                                or `memory` SnesPrgRom / SnesWorkRam / SnesSaveRam on the 65C816) \
                                where that CPU's breakpoints and BRK/COP/WDM/STP sources do not \
                                halt; marks still mark, steps still stop; `condition` limits it. \
                                Returns the registry id. Run with `run_until_break`."
    )]
    async fn bp_add(
        &self,
        Parameters(params): Parameters<BpAddParams>,
    ) -> Result<rmcp::Json<BpAddResult>, ErrorData> {
        let id = {
            let mut em = self.emulator.lock().await;
            let memory = params
                .memory
                .as_deref()
                .map(memory_kind)
                .transpose()?
                .filter(|m| *m != luna_api::MemoryKind::SnesMemory);
            let cpu = match (params.kind.as_str(), params.cpu.as_deref()) {
                ("spc_exec", _) => luna_api::BreakCpu::Spc,
                (_, None | Some("snes" | "cpu")) => luna_api::BreakCpu::Snes,
                (_, Some("spc" | "spc700" | "apu")) => luna_api::BreakCpu::Spc,
                (_, Some("sa1" | "sa-1")) => luna_api::BreakCpu::Sa1,
                (_, Some("gsu" | "superfx")) => luna_api::BreakCpu::Gsu,
                (_, Some("dsp" | "dsp1")) => luna_api::BreakCpu::Dsp,
                (_, Some(other)) => {
                    return Err(ErrorData::invalid_params(
                        format!("cpu must be 'snes', 'spc', 'sa1', 'gsu' or 'dsp', got `{other}`"),
                        None,
                    ));
                }
            };
            // SPC700 addresses come from the ARAM symbol table.
            let spc = cpu == luna_api::BreakCpu::Spc
                || matches!(
                    memory,
                    Some(luna_api::MemoryKind::SpcMemory | luna_api::MemoryKind::SpcRam)
                );
            let resolve = |sym: Option<&str>, numeric: u32| {
                match sym {
                Some(sym) if spc => em.resolve_symbol_spc(sym).map(u32::from).ok_or_else(|| {
                    ErrorData::invalid_params(
                        format!(
                            "unknown ARAM symbol `{sym}` (load with load_symbols {{space: \"aram\"}})"
                        ),
                        None,
                    )
                }),
                _ => resolve_addr(&em, sym, numeric),
            }
            };
            let addr = resolve(params.symbol.as_deref(), params.addr)?;
            let hi = match &params.hi_symbol {
                Some(_) => resolve(params.hi_symbol.as_deref(), 0)?,
                None => params.hi.unwrap_or(addr),
            };
            // The display name defaults to the symbol the bp was created from.
            let name = params.name.as_deref().or(params.symbol.as_deref());
            let id = match params.kind.as_str() {
                "exec" | "spc_exec" => {
                    if cpu == luna_api::BreakCpu::Spc && addr > 0xFFFF {
                        return Err(ErrorData::invalid_params(
                            format!("${addr:X} is not a 16-bit ARAM address"),
                            None,
                        ));
                    }
                    em.bp_add_exec_on(cpu, addr, name)
                        .map_err(|e| api_err_to_mcp(&e))?
                }
                "mem" => match memory {
                    Some(memory) => em
                        .bp_add_watch(memory, addr, hi, params.on_read, params.on_write, name)
                        .map_err(|e| api_err_to_mcp(&e))?,
                    None => em
                        .bp_add_mem(
                            addr,
                            hi,
                            params.on_read,
                            params.on_write,
                            params.mirror.unwrap_or(true),
                            name,
                        )
                        .map_err(|e| api_err_to_mcp(&e))?,
                },
                "forbid" => {
                    let memory = match (memory, cpu) {
                        (Some(m), _) => m,
                        (None, luna_api::BreakCpu::Snes) => luna_api::MemoryKind::SnesMemory,
                        (None, luna_api::BreakCpu::Spc) => luna_api::MemoryKind::SpcMemory,
                        (None, luna_api::BreakCpu::Sa1) => luna_api::MemoryKind::Sa1Memory,
                        (None, luna_api::BreakCpu::Gsu) => luna_api::MemoryKind::GsuMemory,
                        (None, luna_api::BreakCpu::Dsp) => luna_api::MemoryKind::DspProgramRom,
                    };
                    em.bp_add_forbid(cpu, memory, addr, hi, name)
                        .map_err(|e| api_err_to_mcp(&e))?
                }
                other => {
                    return Err(ErrorData::invalid_params(
                        format!(
                            "kind must be 'exec', 'mem', 'forbid' or 'spc_exec', got `{other}`"
                        ),
                        None,
                    ));
                }
            };
            if params.condition.is_some()
                && let Err(e) = em.bp_set_condition(id, params.condition.as_deref())
            {
                // Refused condition: no half-made breakpoint is left behind.
                let _ = em.bp_remove(id);
                return Err(api_err_to_mcp(&e));
            }
            if params.mark {
                em.bp_set_mark(id, true).map_err(|e| api_err_to_mcp(&e))?;
            }
            id
        };
        Ok(rmcp::Json(BpAddResult { id }))
    }

    #[rmcp::tool(
        description = "Enable or disable a breakpoint without removing it — keeps its \
                                id, name and hit count. `found` is false for unknown ids."
    )]
    async fn bp_set_enabled(
        &self,
        Parameters(params): Parameters<BpSetEnabledParams>,
    ) -> Result<rmcp::Json<BpSetEnabledResult>, ErrorData> {
        let found = {
            let mut em = self.emulator.lock().await;
            em.bp_set_enabled(params.id, params.enabled)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(BpSetEnabledResult { found }))
    }

    // ------------- Every memory by name (Mesen2's memory types) -------------

    #[rmcp::tool(
        description = "The memories this cartridge has, by Mesen2's name (`SnesMemory` \
                                the CPU bus, `SnesPrgRom`, `SnesWorkRam`, `SnesSaveRam`, \
                                `SnesVideoRam`, `SnesSpriteRam`, `SnesCgRam`, `SpcRam`, \
                                `Sa1InternalRam`, `GsuWorkRam`, `DspProgramRom`, …), with \
                                their size in bytes."
    )]
    async fn memory_kinds(&self) -> Result<rmcp::Json<MemoryKindsResult>, ErrorData> {
        let kinds = {
            let em = self.emulator.lock().await;
            em.memory_kinds().map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(MemoryKindsResult {
            kinds: kinds
                .into_iter()
                .map(|(k, size)| MemoryKindRow {
                    kind: k.name().to_string(),
                    size,
                })
                .collect(),
        }))
    }

    #[rmcp::tool(
        description = "Read `count` bytes of any memory by name (see `memory_kinds`), \
                                without side effects: a CPU-bus read goes to the memory \
                                behind the address, never through the bus (a register \
                                reads 0, open bus $FF)."
    )]
    async fn read_memory(
        &self,
        Parameters(params): Parameters<ReadMemoryParams>,
    ) -> Result<rmcp::Json<MemoryResult>, ErrorData> {
        let kind = memory_kind(&params.kind)?;
        let bytes = {
            let em = self.emulator.lock().await;
            let offset = resolve_addr(&em, params.symbol.as_deref(), params.offset)?;
            em.read_memory(kind, offset, params.count as usize)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(MemoryResult { bytes }))
    }

    #[rmcp::tool(
        description = "Count every access to each byte (Mesen2's access counters): reads, \
                                writes and code reads, and the master clock of the last of \
                                each. From zero when turned on; a reset or a state load \
                                zeroes them. Read them with `access_counters`."
    )]
    async fn enable_access_counters(
        &self,
        Parameters(params): Parameters<EnableAccessCountersParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        self.emulator
            .lock()
            .await
            .enable_access_counters(params.enabled)
            .map_err(|e| api_err_to_mcp(&e))?;
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Freeze (or thaw) bus addresses, Mesen2's memory viewer way: a write \
                                through a frozen address is dropped, so the byte keeps its \
                                value. `SnesMemory`: CPU and DMA A-bus writes (a register's \
                                side effects too), by address, mirrors not included. \
                                `SpcMemory`: ARAM is left unchanged. `write_memory` still \
                                changes a frozen byte. Not `freeze_add`, which writes a value \
                                back every frame."
    )]
    async fn freeze_writes(
        &self,
        Parameters(params): Parameters<FreezeWritesParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        let kind = memory_kind(&params.kind)?;
        let mut em = self.emulator.lock().await;
        let offset = resolve_addr(&em, params.symbol.as_deref(), params.offset)?;
        em.set_write_freeze(kind, offset, params.count as usize, params.frozen)
            .map_err(|e| api_err_to_mcp(&e))?;
        drop(em);
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "The addresses `freeze_writes` froze on a bus, as `[first, last]` runs."
    )]
    async fn frozen_writes(
        &self,
        Parameters(params): Parameters<FrozenWritesParams>,
    ) -> Result<rmcp::Json<FrozenWritesResult>, ErrorData> {
        let kind = memory_kind(&params.kind)?;
        let ranges = self
            .emulator
            .lock()
            .await
            .write_freezes(kind)
            .map_err(|e| api_err_to_mcp(&e))?;
        Ok(rmcp::Json(FrozenWritesResult { ranges }))
    }

    /// The search's counts, as a tool result.
    async fn mem_search_counts(&self) -> Result<rmcp::Json<MemSearchResult>, ErrorData> {
        let (candidates, undo) = self
            .emulator
            .lock()
            .await
            .mem_search_count()
            .map_err(|e| api_err_to_mcp(&e))?;
        Ok(rmcp::Json(MemSearchResult { candidates, undo }))
    }

    #[rmcp::tool(
        description = "Start Mesen2's Memory Search over a memory (not a bus): every address \
                                a candidate, previous values = current ones. Then \
                                `mem_search_filter` narrows, `mem_search_undo` takes a \
                                filter back, `mem_search_rows` lists what is left."
    )]
    async fn mem_search_start(
        &self,
        Parameters(params): Parameters<MemSearchStartParams>,
    ) -> Result<rmcp::Json<MemSearchResult>, ErrorData> {
        let kind = memory_kind(&params.kind)?;
        self.emulator
            .lock()
            .await
            .mem_search_start(kind)
            .map_err(|e| api_err_to_mcp(&e))?;
        self.mem_search_counts().await
    }

    #[rmcp::tool(
        description = "Keep the Memory Search candidates whose value (read as `format`: 1, 2 \
                                or 4 bytes little-endian, signed or not) passes `filter` \
                                against the previous search, the previous refresh, a value \
                                or the value at an address. The previous-search values \
                                then become the current ones."
    )]
    async fn mem_search_filter(
        &self,
        Parameters(params): Parameters<MemSearchFilterParams>,
    ) -> Result<rmcp::Json<MemSearchResult>, ErrorData> {
        self.emulator
            .lock()
            .await
            .mem_search_filter(params.format, params.filter)
            .map_err(|e| api_err_to_mcp(&e))?;
        self.mem_search_counts().await
    }

    #[rmcp::tool(description = "Take back the last Memory Search filter.")]
    async fn mem_search_undo(&self) -> Result<rmcp::Json<MemSearchResult>, ErrorData> {
        self.emulator
            .lock()
            .await
            .mem_search_undo()
            .map_err(|e| api_err_to_mcp(&e))?;
        self.mem_search_counts().await
    }

    #[rmcp::tool(
        description = "Take the current values as Memory Search's previous-refresh values \
                                (the `previous_refresh` target)."
    )]
    async fn mem_search_refresh(&self) -> Result<rmcp::Json<MemSearchResult>, ErrorData> {
        self.emulator
            .lock()
            .await
            .mem_search_refresh()
            .map_err(|e| api_err_to_mcp(&e))?;
        self.mem_search_counts().await
    }

    #[rmcp::tool(
        description = "The Memory Search candidates from `first`: `[{offset, value, \
                                last_value, matches, counters}]` — `last_value` at the \
                                previous refresh, `matches` against `preview` when given, \
                                `counters` when the access counters are on."
    )]
    async fn mem_search_rows(
        &self,
        Parameters(params): Parameters<MemSearchRowsParams>,
    ) -> Result<rmcp::Json<MemSearchRowsResult>, ErrorData> {
        let em = self.emulator.lock().await;
        let rows = em
            .mem_search_rows(
                params.first as usize,
                params.count.min(4096) as usize,
                params.format,
                params.preview,
            )
            .map_err(|e| api_err_to_mcp(&e))?;
        let (candidates, _) = em.mem_search_count().map_err(|e| api_err_to_mcp(&e))?;
        drop(em);
        Ok(rmcp::Json(MemSearchRowsResult { rows, candidates }))
    }

    #[rmcp::tool(description = "Every access counter back to zero (Mesen2's Reset access stats).")]
    async fn reset_access_counters(&self) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        self.emulator
            .lock()
            .await
            .reset_access_counters()
            .map_err(|e| api_err_to_mcp(&e))?;
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "The access counters of `count` bytes of a memory (see `memory_kinds`): \
                                `[{offset, read, write, exec, last_read, last_write, \
                                last_exec}]` for the bytes touched (`all` lists every one), \
                                with totals. On `SnesMemory` / `SpcMemory`, each address \
                                shows the byte behind it, so mirrors agree. Needs \
                                `enable_access_counters`."
    )]
    async fn access_counters(
        &self,
        Parameters(params): Parameters<AccessCountersParams>,
    ) -> Result<rmcp::Json<AccessCountersResult>, ErrorData> {
        let kind = memory_kind(&params.kind)?;
        if params.count > 0x1_0000 {
            return Err(ErrorData::invalid_params(
                "count: at most 65536 bytes per call",
                None,
            ));
        }
        let em = self.emulator.lock().await;
        let offset = resolve_addr(&em, params.symbol.as_deref(), params.offset)?;
        let counters = em
            .access_counters(kind, offset, params.count as usize)
            .map_err(|e| api_err_to_mcp(&e))?;
        let master_clock = em.master_clock().unwrap_or(0);
        drop(em);
        let total = |f: fn(&luna_api::AccessCounter) -> u32| {
            counters.iter().map(|c| u64::from(f(c))).sum::<u64>()
        };
        let (total_read, total_write, total_exec) =
            (total(|c| c.read), total(|c| c.write), total(|c| c.exec));
        let bytes = counters
            .into_iter()
            .enumerate()
            .filter(|(_, c)| params.all || c.read > 0 || c.write > 0 || c.exec > 0)
            .map(|(i, counters)| AccessCounterRow {
                offset: offset.wrapping_add(i as u32),
                counters,
            })
            .collect();
        Ok(rmcp::Json(AccessCountersResult {
            bytes,
            total_read,
            total_write,
            total_exec,
            master_clock,
        }))
    }

    #[rmcp::tool(
        description = "Write bytes into any memory by name (see `memory_kinds`), ROM \
                                included, without side effects. On `SnesMemory` each byte \
                                lands in the memory behind its address; registers are \
                                skipped. Returns bytes written."
    )]
    async fn write_memory(
        &self,
        Parameters(params): Parameters<WriteMemoryParams>,
    ) -> Result<rmcp::Json<PokeResult>, ErrorData> {
        let kind = memory_kind(&params.kind)?;
        let written = {
            let mut em = self.emulator.lock().await;
            let offset = resolve_addr(&em, params.symbol.as_deref(), params.offset)?;
            em.write_memory(kind, offset, &params.data)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(PokeResult { written }))
    }

    #[rmcp::tool(
        description = "The memory and offset behind a CPU-bus address (or label): work \
                                RAM, an I/O register (`SnesRegister`), or the ROM / save RAM / \
                                coprocessor RAM the mapper's banking selects now. `null` for \
                                open bus or a coprocessor's register window."
    )]
    async fn absolute_address(
        &self,
        Parameters(params): Parameters<AbsoluteAddressParams>,
    ) -> Result<rmcp::Json<AbsoluteAddressResult>, ErrorData> {
        let loc = {
            let em = self.emulator.lock().await;
            let addr = resolve_addr(&em, params.symbol.as_deref(), params.address)?;
            em.absolute_address(addr).map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(AbsoluteAddressResult {
            kind: loc.map(|l| l.kind.name().to_string()),
            offset: loc.map(|l| l.offset),
        }))
    }

    #[rmcp::tool(
        description = "Choose what else than the breakpoints stops `run_until_break` / \
                                `run` (Mesen2's break-on options): `brk`, `cop`, `wdm`, `stp` stop \
                                before that opcode runs; `nmi` / `irq` stop on the first \
                                instruction of the handler; `scanline` stops when the PPU reaches \
                                that line. Each defaults to off; the call replaces the whole set. \
                                A stop by one of them reports `kind` = its name and no `bp_id`."
    )]
    async fn set_break_sources(
        &self,
        Parameters(params): Parameters<BreakSourcesParams>,
    ) -> Result<rmcp::Json<BreakSourcesParams>, ErrorData> {
        self.emulator
            .lock()
            .await
            .set_break_sources(luna_api::BreakSources {
                brk: params.brk,
                cop: params.cop,
                wdm: params.wdm,
                stp: params.stp,
                nmi: params.nmi,
                irq: params.irq,
                scanline: params.scanline,
            });
        Ok(rmcp::Json(params))
    }

    #[rmcp::tool(
        description = "Evaluate a debugger expression in Mesen2's language, as a watch \
                                does: registers (`a`, `x`, `pc`, `ps`, `pscarry`…), \
                                `scanline`, `hclock`, `frame`, `nmi`, `irq`, `.sym` labels \
                                (their address), `[addr]` / `{addr}` / `#addr` byte / word / \
                                long reads, `:addr` the offset behind an address, C \
                                operators and precedence. `cpu`: `snes` (default) or `spc`."
    )]
    async fn eval(
        &self,
        Parameters(params): Parameters<EvalParams>,
    ) -> Result<rmcp::Json<EvalResult>, ErrorData> {
        let cpu = match params
            .cpu
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            None | Some("snes" | "cpu") => luna_api::ExprCpu::Snes,
            Some("spc" | "spc700" | "apu") => luna_api::ExprCpu::Spc,
            Some("sa1" | "sa-1") => luna_api::ExprCpu::Sa1,
            Some("gsu" | "superfx") => luna_api::ExprCpu::Gsu,
            Some("dsp" | "dsp1") => luna_api::ExprCpu::Dsp,
            Some(other) => {
                return Err(ErrorData::invalid_params(
                    format!("unknown cpu `{other}`; `snes` or `spc`"),
                    None,
                ));
            }
        };
        let r = {
            let em = self.emulator.lock().await;
            em.evaluate(&params.expression, cpu)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        let kind = match r.kind {
            luna_api::ExprKind::Numeric => "numeric",
            luna_api::ExprKind::Boolean => "boolean",
            luna_api::ExprKind::Invalid => "invalid",
            luna_api::ExprKind::DivideBy0 => "divide_by_zero",
            luna_api::ExprKind::OutOfScope => "out_of_scope",
        };
        Ok(rmcp::Json(EvalResult {
            value: r.value,
            kind: kind.to_string(),
        }))
    }

    // ------------- Pokes beyond WRAM + freezes (issue #178) -------------

    #[rmcp::tool(
        description = "Write bytes directly into PPU VRAM at a byte offset (wraps at \
                                64 KB). State injection — bypasses the bus, no MMIO side \
                                effects."
    )]
    async fn poke_vram(
        &self,
        Parameters(params): Parameters<PokeOffsetParams>,
    ) -> Result<rmcp::Json<PokeResult>, ErrorData> {
        let written = {
            let mut em = self.emulator.lock().await;
            em.poke_vram(params.offset, &params.data)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(PokeResult { written }))
    }

    #[rmcp::tool(
        description = "Write bytes directly into CGRAM at a byte offset (wraps at 512 \
                                bytes; palette entries are little-endian BGR555 words)."
    )]
    async fn poke_cgram(
        &self,
        Parameters(params): Parameters<PokeOffsetParams>,
    ) -> Result<rmcp::Json<PokeResult>, ErrorData> {
        let written = {
            let mut em = self.emulator.lock().await;
            em.poke_cgram(params.offset, &params.data)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(PokeResult { written }))
    }

    #[rmcp::tool(
        description = "Write bytes directly into OAM at a byte offset (wraps at the \
                                544-byte table)."
    )]
    async fn poke_oam(
        &self,
        Parameters(params): Parameters<PokeOffsetParams>,
    ) -> Result<rmcp::Json<PokeResult>, ErrorData> {
        let written = {
            let mut em = self.emulator.lock().await;
            em.poke_oam(params.offset, &params.data)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(PokeResult { written }))
    }

    #[rmcp::tool(
        description = "Write bytes directly into the SPC700's ARAM at an offset (wraps \
                                at 64 KB)."
    )]
    async fn poke_aram(
        &self,
        Parameters(params): Parameters<PokeOffsetParams>,
    ) -> Result<rmcp::Json<PokeResult>, ErrorData> {
        let written = {
            let mut em = self.emulator.lock().await;
            em.poke_aram(params.offset, &params.data)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(PokeResult { written }))
    }

    #[rmcp::tool(
        description = "Pin a byte at a WRAM address, re-applied at every frame boundary \
                                in every run path (cheat-style pinning for testing) — and \
                                applied once immediately. Re-adding an address replaces its \
                                value."
    )]
    async fn freeze_add(
        &self,
        Parameters(params): Parameters<FreezeAddParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            let addr = resolve_addr(&em, params.symbol.as_deref(), params.addr)?;
            em.freeze_add(addr, params.value)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(description = "Remove a per-frame freeze by address (or symbol).")]
    async fn freeze_remove(
        &self,
        Parameters(params): Parameters<FreezeRemoveParams>,
    ) -> Result<rmcp::Json<FreezeRemoveResult>, ErrorData> {
        let removed = {
            let mut em = self.emulator.lock().await;
            let addr = resolve_addr(&em, params.symbol.as_deref(), params.addr)?;
            em.freeze_remove(addr).map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(FreezeRemoveResult { removed }))
    }

    #[rmcp::tool(description = "List the active per-frame freezes.")]
    async fn freeze_list(&self) -> rmcp::Json<FreezeListResult> {
        let freezes = {
            let em = self.emulator.lock().await;
            em.freeze_list()
        };
        rmcp::Json(FreezeListResult { freezes })
    }

    // ------------- Call-stack tracking (issue #180) -------------

    #[rmcp::tool(
        description = "Enable / disable JSR/JSL/RTS/RTL + interrupt tracking of the \
                                65C816 call stack. Off by default (tracking costs one opcode \
                                peek per instruction); enable, run, then read `call_stack`."
    )]
    async fn enable_call_stack(
        &self,
        Parameters(params): Parameters<EnableCallStackParams>,
    ) -> rmcp::Json<EmptyOk> {
        {
            let mut em = self.emulator.lock().await;
            if params.cpu.as_deref() == Some("spc") {
                em.enable_spc_call_stack(params.enabled);
            } else {
                em.enable_call_stack(params.enabled);
            }
        }
        rmcp::Json(EmptyOk { ok: true })
    }

    #[rmcp::tool(
        description = "The tracked SPC700 call stack: `[{pc, from, kind, label}]`, oldest \
                                first (last = innermost); `kind` is call / pcall / tcall / brk. \
                                Empty unless `enable_call_stack {cpu: \"spc\"}` is on."
    )]
    async fn spc_call_stack(&self) -> rmcp::Json<SpcCallStackResult> {
        let frames = self.emulator.lock().await.spc_call_stack();
        rmcp::Json(SpcCallStackResult { frames })
    }

    #[rmcp::tool(
        description = "The tracked 65C816 call stack: `[{pc, from, kind, symbol}]`, \
                                oldest first (last = innermost). `kind` is jsr/jsl/interrupt. \
                                Empty unless `enable_call_stack` is on."
    )]
    async fn call_stack(&self) -> rmcp::Json<CallStackResult> {
        let frames = {
            let em = self.emulator.lock().await;
            em.call_stack()
        };
        rmcp::Json(CallStackResult { frames })
    }

    // ------------- Narrowing memory search (issue #177) -------------

    #[rmcp::tool(
        description = "Start a narrowing WRAM search (\"find my variable\"): snapshot \
                                all 128 KiB and mark every offset a candidate at `width` \
                                (`u8` or `u16`). Then alternate gameplay with `search_refine` \
                                until few candidates remain. Replaces any previous session."
    )]
    async fn search_begin(
        &self,
        Parameters(params): Parameters<SearchBeginParams>,
    ) -> Result<rmcp::Json<SearchCountResult>, ErrorData> {
        let width = match params.width.to_ascii_lowercase().as_str() {
            "u8" | "8" => luna_api::SearchWidth::U8,
            "u16" | "16" => luna_api::SearchWidth::U16,
            other => {
                return Err(ErrorData::invalid_params(
                    format!("unknown width `{other}` (u8, u16)"),
                    None,
                ));
            }
        };
        let remaining = {
            let mut em = self.emulator.lock().await;
            em.search_begin(width).map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(SearchCountResult { remaining }))
    }

    #[rmcp::tool(
        description = "Narrow the live search: keep candidates whose current value is \
                                `eq`/`ne`/`lt`/`gt` `value`, or `changed`/`unchanged` vs the \
                                previous snapshot (which then advances). Returns the surviving \
                                count."
    )]
    async fn search_refine(
        &self,
        Parameters(params): Parameters<SearchRefineParams>,
    ) -> Result<rmcp::Json<SearchCountResult>, ErrorData> {
        let op = match params.op.to_ascii_lowercase().as_str() {
            "eq" => luna_api::SearchOp::Eq,
            "ne" => luna_api::SearchOp::Ne,
            "lt" => luna_api::SearchOp::Lt,
            "gt" => luna_api::SearchOp::Gt,
            "changed" => luna_api::SearchOp::Changed,
            "unchanged" => luna_api::SearchOp::Unchanged,
            other => {
                return Err(ErrorData::invalid_params(
                    format!("unknown op `{other}` (eq, ne, lt, gt, changed, unchanged)"),
                    None,
                ));
            }
        };
        let remaining = {
            let mut em = self.emulator.lock().await;
            em.search_refine(op, params.value)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(SearchCountResult { remaining }))
    }

    #[rmcp::tool(
        description = "The live search's surviving candidates (up to `limit`, default \
                                64) with their current values, as canonical $7E/$7F addresses."
    )]
    async fn search_results(
        &self,
        Parameters(params): Parameters<SearchResultsParams>,
    ) -> Result<rmcp::Json<SearchResultsResult>, ErrorData> {
        let hits = {
            let em = self.emulator.lock().await;
            em.search_results(params.limit.unwrap_or(64))
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(SearchResultsResult { hits }))
    }

    #[rmcp::tool(description = "Remove a breakpoint by the id `bp_add` returned.")]
    async fn bp_remove(
        &self,
        Parameters(params): Parameters<BpRemoveParams>,
    ) -> Result<rmcp::Json<BpRemoveResult>, ErrorData> {
        let removed = {
            let mut em = self.emulator.lock().await;
            em.bp_remove(params.id).map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(BpRemoveResult { removed }))
    }

    #[rmcp::tool(description = "Remove every registered breakpoint and watchpoint.")]
    async fn bp_clear_all(&self) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.bp_clear().map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Start recording player joypad input (issue #83). Every subsequent \
                                set_joypad change is logged as a frame:mask checkpoint; masks \
                                already held become the baseline. Stop and retrieve with \
                                take_input_capture. Replaces any capture already running."
    )]
    async fn start_input_capture(&self) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.start_input_capture();
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Stop the joypad input capture and return the recorded frame:mask \
                                checkpoints — per-port entries plus ready-to-replay P1/P2 --input \
                                scripts. Empty if no capture was running."
    )]
    async fn take_input_capture(&self) -> Result<rmcp::Json<InputCaptureResult>, ErrorData> {
        let entries = {
            let mut em = self.emulator.lock().await;
            em.take_input_capture()
        };
        let script_p1 = input_capture_to_script(&entries, 0);
        let script_p2 = input_capture_to_script(&entries, 1);
        Ok(rmcp::Json(InputCaptureResult {
            entries,
            script_p1,
            script_p2,
        }))
    }

    #[rmcp::tool(description = "List every registered breakpoint/watchpoint, ordered by id.")]
    async fn bp_list(&self) -> Result<rmcp::Json<BpListResult>, ErrorData> {
        let list = {
            let em = self.emulator.lock().await;
            em.bp_list().map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(BpListResult {
            breakpoints: list
                .into_iter()
                .map(|b| BpEntry {
                    id: b.id,
                    kind: if b.forbid {
                        "forbid".into()
                    } else if b.exec {
                        "exec".into()
                    } else {
                        "mem".into()
                    },
                    lo: b.lo,
                    hi: b.hi,
                    on_read: b.on_read,
                    on_write: b.on_write,
                    enabled: b.enabled,
                    hit_count: b.hit_count,
                    mirror: b.mirror,
                    name: b.name,
                    condition: b.condition,
                    mark: b.mark,
                    cpu: cpu_name(b.cpu).into(),
                    space: space_name(b.space).into(),
                })
                .collect(),
        }))
    }

    #[rmcp::tool(
        description = "Run at full emulation speed until a registered breakpoint fires \
                                or `max_steps` instructions elapse. Exec breakpoints halt before \
                                their instruction (resume-friendly: the first instruction of the \
                                run is exempt); watchpoints halt after the accessing instruction \
                                (an SPC700 one just after the access) and report its PC, the \
                                address and the byte."
    )]
    async fn run_until_break(
        &self,
        Parameters(params): Parameters<RunUntilBreakParams>,
    ) -> Result<rmcp::Json<RunUntilBreakResult>, ErrorData> {
        self.interrupt.store(false, Ordering::Relaxed);
        let out = {
            let mut em = self.emulator.lock().await;
            em.run_until_break_interruptible(params.max_steps, &self.interrupt)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(outcome_to_result(&out)))
    }

    #[rmcp::tool(
        description = "One debugger step, as Mesen2's step commands: `into` (one \
                                instruction), `over` (a JSR/JSL whole, back at the same stack \
                                depth), `out` (until the routine returns), `scanline`, `frame`, \
                                or N `instructions` / `scanlines` / `frames` (`count`). A \
                                breakpoint or break source met on the way stops it first; \
                                otherwise the result's `kind` is `step`. `pause` ends it. With \
                                `cpu: \"spc\"` the SPC700 steps: `into`, `over` (a CALL / PCALL \
                                / TCALL / BRK whole), `out` (until a RET / RETI returns)."
    )]
    async fn step_kind(
        &self,
        Parameters(params): Parameters<StepKindParams>,
    ) -> Result<rmcp::Json<RunUntilBreakResult>, ErrorData> {
        if listing_cpu(params.cpu.as_deref())? == luna_api::ListingCpu::Spc {
            let kind = match params.kind.to_ascii_lowercase().as_str() {
                "into" => luna_api::SpcStepKind::Into,
                "over" => luna_api::SpcStepKind::Over,
                "out" => luna_api::SpcStepKind::Out,
                other => {
                    return Err(ErrorData::invalid_params(
                        format!("unknown SPC700 step `{other}`; into, over or out"),
                        None,
                    ));
                }
            };
            self.interrupt.store(false, Ordering::Relaxed);
            let out = {
                let mut em = self.emulator.lock().await;
                em.step_spc_interruptible(
                    kind,
                    params.max_steps.unwrap_or(50_000_000),
                    &self.interrupt,
                )
                .map_err(|e| api_err_to_mcp(&e))?
            };
            return Ok(rmcp::Json(outcome_to_result(&out)));
        }
        let n = params.count.unwrap_or(1);
        let kind = match params.kind.to_ascii_lowercase().as_str() {
            "into" => luna_api::StepKind::Into,
            "over" => luna_api::StepKind::Over,
            "out" => luna_api::StepKind::Out,
            "scanline" => luna_api::StepKind::Scanline,
            "frame" => luna_api::StepKind::Frame,
            "instructions" => luna_api::StepKind::Instructions(n),
            "scanlines" => luna_api::StepKind::Scanlines(n),
            "frames" => luna_api::StepKind::Frames(n),
            other => {
                return Err(ErrorData::invalid_params(
                    format!(
                        "unknown step `{other}`; into, over, out, scanline, frame, \
                         instructions, scanlines or frames"
                    ),
                    None,
                ));
            }
        };
        self.interrupt.store(false, Ordering::Relaxed);
        let out = {
            let mut em = self.emulator.lock().await;
            em.step_kind_interruptible(
                kind,
                params.max_steps.unwrap_or(50_000_000),
                &self.interrupt,
            )
            .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(outcome_to_result(&out)))
    }

    #[rmcp::tool(
        description = "Run at full emulation speed until a breakpoint fires, the CPU \
                                STOPs, or a `pause` is issued (issue #92) — an interruptible run \
                                with no mandatory step budget. `max_steps` is an optional safety \
                                cap (default effectively unbounded). Returns the same fields as \
                                run_until_break plus `interrupted` (true when a pause ended it). \
                                Because rmcp handles each request on its own task, a `pause` \
                                call lands while this run is in flight."
    )]
    async fn run(
        &self,
        Parameters(params): Parameters<RunParams>,
    ) -> Result<rmcp::Json<RunUntilBreakResult>, ErrorData> {
        let max_steps = params.max_steps.unwrap_or(u64::MAX);
        // Clear the pause flag BEFORE queueing for the lock: a raise that
        // lands from here on belongs to this run. Clearing it after the
        // wait (which is what the API used to do) threw away a `pause`
        // sent while an earlier tool still held the emulator, and the run
        // then went the whole way with `interrupted: false`.
        self.interrupt.store(false, Ordering::Relaxed);
        let out = {
            let mut em = self.emulator.lock().await;
            em.run_until_break_interruptible(max_steps, &self.interrupt)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(outcome_to_result(&out)))
    }

    #[rmcp::tool(
        description = "Ask the in-progress run tool to stop as soon as possible (issue \
                                #92) — `run`, `step`, `step_until_frame`, `run_until_pc`, \
                                `run_until_break`, `run_until_mem_read/write`. Raises a shared \
                                pause flag without taking the emulator lock, so it returns \
                                immediately even while that tool holds the emulator; `run` / \
                                `run_until_break` then report `interrupted: true`, the others \
                                return early as if their budget had run out. A no-op if nothing \
                                is running."
    )]
    async fn pause(&self) -> rmcp::Json<EmptyOk> {
        self.interrupt.store(true, Ordering::Relaxed);
        rmcp::Json(EmptyOk { ok: true })
    }

    #[rmcp::tool(
        description = "Feed SNES Mouse input for the next joypad auto-read: accumulated \
                                `dx`/`dy` displacement plus the button bitmask (bit 0 = left, \
                                bit 1 = right). Plug the mouse in first with \
                                `set_port_device {port: 0, device: \"mouse\"}` (CLI \
                                equivalent: `--port1 mouse`)."
    )]
    async fn set_mouse(
        &self,
        Parameters(params): Parameters<SetMouseParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.set_mouse(params.dx, params.dy, params.buttons)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Feed Super Scope input: screen-space aim (`x`, `y`) and the \
                                button bitmask (bit 0 fire, bit 1 cursor, bit 2 pause, bit 3 \
                                turbo). Plug the scope in first with \
                                `set_port_device {port: 1, device: \"superscope\"}` (CLI \
                                equivalent: `--port2 superscope`)."
    )]
    async fn set_superscope(
        &self,
        Parameters(params): Parameters<SetSuperscopeParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.set_superscope(params.x, params.y, params.buttons)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    // ------------- SDK assert/log channels (issue #168) -------------

    #[rmcp::tool(
        description = "Start the hardware strict journal: record what a real console \
                                would refuse or corrupt — a VRAM/OAM/CGRAM write or a PPU \
                                memory read while the picture is drawn (R1-R4), a DMA through \
                                the blocked A-bus zone (R5) or between WRAM and $2180 (R6), a \
                                manual joypad read during the auto-read (R8), or a read of \
                                $4218-$421F then (R9), an INIDISP write with bit 7 on the data bus \
                                or a SETINI write differing from it, while the picture is drawn \
                                (R10, R11), brightness 0 held a whole frame over a lit picture (R12, advisory), a general DMA begun in the picture with an HDMA channel enabled (R13, advisory). Observation \
                                only: frames are identical. Loading a ROM turns it off again. \
                                Drain with `take_hw_faults`."
    )]
    async fn enable_hw_strict(&self) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_hw_strict().map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Start (enabled=true) or stop the VRAM provenance journal: every \
                                VRAM byte written through $2118/$2119 is tagged with its writer \
                                (CPU or DMA/HDMA channel, pc, source, frame, OBSEL), a write \
                                dropped by the active display tags nothing. Once a frame, at the \
                                first visible line, the sprite tiles the picture draws are \
                                judged: S1 = drawn tile never written (power-on content, blank or not), \
                                S4 = written under another OBSEL character layout. Switch on \
                                before the ROM runs. Observation only: frames are identical. \
                                Loading a ROM turns it off. Drain with `take_vram_provenance`."
    )]
    async fn enable_vram_provenance(
        &self,
        Parameters(params): Parameters<EnableVramProvenanceParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        self.emulator
            .lock()
            .await
            .enable_vram_provenance(params.enabled)
            .map_err(|e| api_err_to_mcp(&e))?;
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the VRAM provenance journal: one entry per distinct (rule, \
                                tile) with the first sprite that drew it and the last write \
                                that touched the tile (origin, pc, source, frame, OBSEL, \
                                bytes written). Enable first with `enable_vram_provenance`, \
                                then run/step. `ok` is true when nothing was recorded."
    )]
    async fn take_vram_provenance(&self) -> Result<rmcp::Json<VramProvenanceResult>, ErrorData> {
        let report = self
            .emulator
            .lock()
            .await
            .take_vram_provenance()
            .map_err(|e| api_err_to_mcp(&e))?;
        Ok(rmcp::Json(VramProvenanceResult {
            ok: report.entries.is_empty() && report.overflow == 0,
            overflow: report.overflow,
            entries: report.entries,
        }))
    }

    #[rmcp::tool(
        description = "Drain the hardware strict journal: one entry per distinct (rule, pc, \
                                address) with how many times it happened and where it first \
                                did. Enable first with `enable_hw_strict`, then run/step. \
                                `ok` is true when nothing was recorded."
    )]
    async fn take_hw_faults(&self) -> Result<rmcp::Json<HwFaultsResult>, ErrorData> {
        let report = {
            let mut em = self.emulator.lock().await;
            em.take_hw_faults().map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(HwFaultsResult {
            ok: report.faults.is_empty() && report.overflow == 0,
            occurrences: report.occurrences(),
            overflow: report.overflow,
            faults: report
                .faults
                .into_iter()
                .map(|f| HwFaultEntry {
                    rule: f.rule.to_string(),
                    what: f.what.to_string(),
                    pc: f.pc,
                    addr: f.addr,
                    origin: f.origin,
                    frame: f.frame,
                    line: f.line,
                    hclock: f.hclock,
                    count: f.count,
                })
                .collect(),
        }))
    }

    #[rmcp::tool(
        description = "Start capturing the $21FC Nocash TTY — the SDK debug text \
                                channel behind SNES_NOCASH / SNES_ASSERT. Drain with \
                                `take_nocash_log`."
    )]
    async fn enable_nocash_log(&self) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_nocash_log().map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the captured $21FC Nocash byte stream: the text as lossy \
                                UTF-8 plus the exact bytes base64-encoded. Enable first with \
                                `enable_nocash_log`, then run/step."
    )]
    async fn take_nocash_log(&self) -> Result<rmcp::Json<NocashLogResult>, ErrorData> {
        let bytes = {
            let mut em = self.emulator.lock().await;
            em.take_nocash_log().map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(NocashLogResult {
            text: String::from_utf8_lossy(&bytes).into_owned(),
            base64: b64(&bytes),
        }))
    }

    #[rmcp::tool(
        description = "Start capturing WDM ($42) executions — the SDK assert/breakpoint \
                                channel (SNES_ASSERT fires WDM $00). Complements the $21FC \
                                Nocash text log with a binary \"assertion fired here\" signal. \
                                Drain with `take_wdm_log`."
    )]
    async fn enable_wdm_log(&self) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_wdm_log().map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Start the per-PC profiler (issue #227): from now on every step credits \
                                its master cycles — bus + internal cycles plus the DMA / HDMA / \
                                refresh stalls charged during it — to the instruction's address. \
                                Restarting empties it. Read with `take_profile`."
    )]
    async fn enable_profile(&self) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_profile().map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Take the profile folded by symbol, heaviest `mclk` first: each PC goes \
                                to the nearest loaded `.sym` label at or below it (FastROM mirror \
                                aware); PCs no label covers fold onto their 256-byte page. `pct` is \
                                the share of the profile's total master cycles, `idle_mclk` the part \
                                spent parked in WAI/STP; `per_frame` the row's cost per completed PPU frame \
                                (max / max_frame / mean). Empties the profiler (it stays on)."
    )]
    async fn take_profile(&self) -> Result<rmcp::Json<ProfileResult>, ErrorData> {
        let report = {
            let mut em = self.emulator.lock().await;
            em.take_profile().map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(ProfileResult {
            total_mclk: report.total_mclk,
            instructions: report.instructions,
            frames: report.frames,
            entries: report.entries,
        }))
    }

    #[rmcp::tool(
        description = "Drain the captured WDM events as `{pc, operand, symbol}` per hit, \
                                oldest first. Enable first with `enable_wdm_log`, then run/step."
    )]
    async fn take_wdm_log(&self) -> Result<rmcp::Json<WdmLogResult>, ErrorData> {
        let (events, syms) = {
            let mut em = self.emulator.lock().await;
            let events = em.take_wdm_log().map_err(|e| api_err_to_mcp(&e))?;
            (events, em.symbols_cloned())
        };
        let events = events
            .into_iter()
            .map(|(pc, operand)| WdmEvent {
                pc,
                operand,
                symbol: syms.as_ref().and_then(|t| t.nearest(pc)),
            })
            .collect();
        Ok(rmcp::Json(WdmLogResult { events }))
    }

    // ------------- Determinism oracles (issue #170) -------------

    #[rmcp::tool(
        description = "64-bit hash of the current frame's pixels (pre-PNG, so it is \
                                stable across builds) — the CLI's `fbhash=` value, as 16 hex \
                                chars. `force_display` renders through forced blank; `native` \
                                hashes the 512×448 capture instead (enable it first with \
                                `set_native_capture`; native and non-native values are not \
                                comparable)."
    )]
    async fn frame_hash(
        &self,
        Parameters(params): Parameters<FrameHashParams>,
    ) -> Result<rmcp::Json<FrameHashResult>, ErrorData> {
        let hash = {
            let em = self.emulator.lock().await;
            if params.native {
                em.frame_hash_native()
            } else {
                em.frame_hash(params.force_display)
            }
            .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(FrameHashResult {
            hash: format!("{hash:016x}"),
        }))
    }

    #[rmcp::tool(
        description = "Enable / disable native 512×448 frame capture (hi-res and \
                                interlace detail). Enable it, run at least one frame, then \
                                `screenshot` / `frame_hash` with `native: true`."
    )]
    async fn set_native_capture(
        &self,
        Parameters(params): Parameters<SetNativeCaptureParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.set_native_capture(params.enabled)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Stable FNV-1a-64 hash per WRAM page (default 4 KiB pages → 32 \
                                hashes, 16 hex chars each). Diff two calls to localise which \
                                page a WRAM change landed in, then `peek_memory` to bisect — \
                                the CLI `luna wram-trace` workflow over MCP."
    )]
    async fn wram_page_hashes(
        &self,
        Parameters(params): Parameters<WramPageHashesParams>,
    ) -> Result<rmcp::Json<WramPageHashesResult>, ErrorData> {
        let hashes = {
            let em = self.emulator.lock().await;
            em.wram_page_hashes(params.page_size)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        let effective = if params.page_size == 0 {
            0x1000
        } else {
            params.page_size
        };
        Ok(rmcp::Json(WramPageHashesResult {
            page_size: effective,
            hashes: hashes.iter().map(|h| format!("{h:016x}")).collect(),
        }))
    }

    #[rmcp::tool(
        description = "Snapshot all 128 KiB of WRAM: a stable FNV-1a-64 hash always, \
                                plus the raw image base64-encoded when `include_data` is set. \
                                Equal hashes ⇒ byte-identical WRAM (the determinism oracle for \
                                CI and A/B bisection)."
    )]
    async fn wram_snapshot(
        &self,
        Parameters(params): Parameters<WramSnapshotParams>,
    ) -> Result<rmcp::Json<WramSnapshotResult>, ErrorData> {
        let (hash, data) = {
            let em = self.emulator.lock().await;
            // One full-width "page" = one stable hash over the whole 128 KiB.
            let hash = em
                .wram_page_hashes(0x20000)
                .map_err(|e| api_err_to_mcp(&e))?[0];
            let data = if params.include_data {
                Some(em.wram_snapshot().map_err(|e| api_err_to_mcp(&e))?)
            } else {
                None
            };
            (hash, data)
        };
        Ok(rmcp::Json(WramSnapshotResult {
            hash: format!("{hash:016x}"),
            bytes: 0x20000,
            wram_base64: data.as_deref().map(b64),
        }))
    }

    #[rmcp::tool(
        description = "Hang diagnostic: execute up to `max_steps` instructions and count \
                                the distinct PCs visited. A healthy game loop touches hundreds+ \
                                of addresses; a handful means the CPU is spinning in a tight \
                                wait/hang loop (STP is reported separately by `state`). Mutates \
                                state — the CPU really advances."
    )]
    async fn loop_probe(
        &self,
        Parameters(params): Parameters<LoopProbeParams>,
    ) -> Result<rmcp::Json<LoopProbeResult>, ErrorData> {
        let probe = {
            let mut em = self.emulator.lock().await;
            em.loop_probe(params.max_steps)
                .map_err(|e| api_err_to_mcp(&e))?
        };
        Ok(rmcp::Json(LoopProbeResult {
            distinct_pcs: probe.distinct_pcs,
            executed: probe.executed,
        }))
    }

    // ------------- Coprocessor / driver trace parity (issue #172) -------------

    #[rmcp::tool(
        description = "Start recording DMA→VRAM transfer bytes (source, VRAM word, \
                                channel, scanline/H-clock, blank flags), capped at \
                                `max_events`. Drain with `take_dma_trace`."
    )]
    async fn enable_dma_trace(
        &self,
        Parameters(params): Parameters<EnableRingTraceParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_dma_trace(params.max_events)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the DMA→VRAM trace (oldest first) and reset the ring. A \
                                write is display-safe iff `blank || force_blank`."
    )]
    async fn take_dma_trace(&self) -> Result<rmcp::Json<DmaTraceResult>, ErrorData> {
        let events = {
            let mut em = self.emulator.lock().await;
            em.take_dma_trace().map_err(|e| api_err_to_mcp(&e))?
        };
        let events = events
            .into_iter()
            .map(|ev| DmaTraceLine {
                src: ev.src_full,
                vram_word: ev.vram_word,
                b_offset: ev.b_offset,
                value: ev.value,
                channel: ev.channel,
                frame: ev.frame,
                line: ev.line,
                hclock: ev.hclock,
                blank: ev.blank,
                force_blank: ev.force_blank,
                end_line: ev.end_line,
                end_hclock: ev.end_hclock,
            })
            .collect();
        Ok(rmcp::Json(DmaTraceResult { events }))
    }

    #[rmcp::tool(
        description = "Start recording S-DSP register writes ($F2/$F3 from the SPC700 \
                                side), capped at `max_events`. Drain with `take_dsp_trace` — \
                                proves whether/what the sound driver programs the DSP."
    )]
    async fn enable_dsp_trace(
        &self,
        Parameters(params): Parameters<EnableRingTraceParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_dsp_trace(params.max_events)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the S-DSP register-write trace (oldest first) and reset \
                                the ring."
    )]
    async fn take_dsp_trace(&self) -> Result<rmcp::Json<DspTraceResult>, ErrorData> {
        let events = {
            let mut em = self.emulator.lock().await;
            em.take_dsp_trace().map_err(|e| api_err_to_mcp(&e))?
        };
        let events = events
            .into_iter()
            .map(|ev| DspTraceLine {
                frame: ev.frame,
                spc_cycles: ev.spc_cycles,
                reg: ev.reg,
                value: ev.value,
            })
            .collect();
        Ok(rmcp::Json(DspTraceResult { events }))
    }

    #[rmcp::tool(
        description = "Start recording CPU↔APU mailbox traffic ($2140-$2143, both \
                                directions, with the accessing PC). Unbounded until drained — \
                                enable, run the window of interest, then `take_mailbox_log`."
    )]
    async fn enable_mailbox_log(&self) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_mailbox_log().map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the CPU↔APU mailbox log (oldest first) and reset it — the \
                                CPU↔SPC handshake stream (e.g. sound-driver upload stalls)."
    )]
    async fn take_mailbox_log(&self) -> Result<rmcp::Json<MailboxLogResult>, ErrorData> {
        let (events, syms) = {
            let mut em = self.emulator.lock().await;
            let events = em.take_mailbox_log().map_err(|e| api_err_to_mcp(&e))?;
            (events, em.symbols_cloned())
        };
        let events = events
            .into_iter()
            .map(|ev| MailboxLine {
                mclk: ev.mclk_total,
                pc: ev.pc_full,
                kind: match ev.kind {
                    luna_api::MailboxEventKind::Read => "read".into(),
                    luna_api::MailboxEventKind::Write => "write".into(),
                },
                port: ev.port,
                value: ev.value,
                symbol: syms.as_ref().and_then(|t| t.nearest(ev.pc_full)),
            })
            .collect();
        Ok(rmcp::Json(MailboxLogResult { events }))
    }

    #[rmcp::tool(
        description = "Start recording main-CPU accesses to the SA-1 MMIO range \
                                ($2200-$23FF) with the accessing PC. Unbounded until drained."
    )]
    async fn enable_sa1_log(&self) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_sa1_log().map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the main-CPU→SA-1 MMIO log (oldest first) and reset it — \
                                one half of a CPU↔SA-1 handshake diagnosis (pair with \
                                `take_sa1_side_log`)."
    )]
    async fn take_sa1_log(&self) -> Result<rmcp::Json<Sa1LogResult>, ErrorData> {
        let (events, syms) = {
            let mut em = self.emulator.lock().await;
            let events = em.take_sa1_log().map_err(|e| api_err_to_mcp(&e))?;
            (events, em.symbols_cloned())
        };
        let events = events
            .into_iter()
            .map(|ev| Sa1LogLine {
                mclk: ev.mclk_total,
                pc: ev.pc_full,
                kind: match ev.kind {
                    luna_api::MailboxEventKind::Read => "read".into(),
                    luna_api::MailboxEventKind::Write => "write".into(),
                },
                reg: ev.reg,
                value: ev.value,
                symbol: syms.as_ref().and_then(|t| t.nearest(ev.pc_full)),
            })
            .collect();
        Ok(rmcp::Json(Sa1LogResult { events }))
    }

    #[rmcp::tool(
        description = "Start recording SA-1-side accesses to its own MMIO registers \
                                (which SA-1 code touches $2200-$23FF). Unbounded until drained."
    )]
    async fn enable_sa1_side_log(&self) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_sa1_side_log().map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the SA-1-side MMIO log (oldest first) and reset it — the \
                                other half of a CPU↔SA-1 handshake diagnosis."
    )]
    async fn take_sa1_side_log(&self) -> Result<rmcp::Json<Sa1SideLogResult>, ErrorData> {
        let events = {
            let mut em = self.emulator.lock().await;
            em.take_sa1_side_log().map_err(|e| api_err_to_mcp(&e))?
        };
        let events = events
            .into_iter()
            .map(|ev| Sa1SideLine {
                sa1_pc: ev.sa1_pc,
                write: ev.write,
                reg: ev.reg,
                value: ev.value,
            })
            .collect();
        Ok(rmcp::Json(Sa1SideLogResult { events }))
    }

    #[rmcp::tool(
        description = "Start recording a per-instruction SA-1 CPU trace (PC + register \
                                file), capped at `max_events`. Drain with `take_sa1_trace`."
    )]
    async fn enable_sa1_trace(
        &self,
        Parameters(params): Parameters<EnableRingTraceParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_sa1_trace(params.max_events)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the SA-1 instruction trace (oldest first) and reset the \
                                ring. Empty when the cart has no SA-1."
    )]
    async fn take_sa1_trace(&self) -> Result<rmcp::Json<Sa1TraceResult>, ErrorData> {
        let events = {
            let mut em = self.emulator.lock().await;
            em.take_sa1_trace().map_err(|e| api_err_to_mcp(&e))?
        };
        let events = events
            .into_iter()
            .map(|ev| Sa1TraceLine {
                pc: ev.pc_full,
                a: ev.a,
                x: ev.x,
                y: ev.y,
                sp: ev.sp,
                p: ev.p,
                db: ev.db,
                dp: ev.dp,
                e: ev.e,
            })
            .collect();
        Ok(rmcp::Json(Sa1TraceResult { events }))
    }

    #[rmcp::tool(
        description = "Start recording a per-opcode Super FX (GSU) trace (PC, opcode, \
                                SFR, R0-R15, mclk, GO/STOP edges), capped at `max_events`: a \
                                ring that drops its oldest half each time it fills, so it \
                                holds the most recent events. Drain with `take_superfx_trace`."
    )]
    async fn enable_superfx_trace(
        &self,
        Parameters(params): Parameters<EnableRingTraceParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_superfx_trace(params.max_events)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the Super FX opcode trace (oldest first) and reset the \
                                ring. Empty when the cart has no GSU."
    )]
    async fn take_superfx_trace(&self) -> Result<rmcp::Json<SuperFxTraceResult>, ErrorData> {
        let events = {
            let mut em = self.emulator.lock().await;
            em.take_superfx_trace().map_err(|e| api_err_to_mcp(&e))?
        };
        let events = events
            .into_iter()
            .map(|ev| SuperFxTraceLine {
                pc: ev.pc_full,
                opcode: ev.opcode,
                sfr: ev.sfr,
                r: ev.r.to_vec(),
                mclk: ev.mclk,
                go_start: ev.go_start,
                stop: ev.stop,
            })
            .collect();
        Ok(rmcp::Json(SuperFxTraceResult { events }))
    }

    #[rmcp::tool(
        description = "Start recording the DSP-1 (µPD77C25) trace: microcode execution \
                                and CPU-side DR/SR port traffic in one stream, capped at \
                                `max_events`. `ports_only` keeps just the handshake traffic. \
                                Drain with `take_dsp1_trace`."
    )]
    async fn enable_dsp1_trace(
        &self,
        Parameters(params): Parameters<EnableDsp1TraceParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_dsp1_trace(params.max_events, params.ports_only)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        self.dsp1_trace_max
            .store(params.max_events, Ordering::Relaxed);
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the DSP-1 trace (oldest first) and reset the ring; empty \
                                when the cart has no DSP-1. With `decode_commands`, also \
                                returns the port traffic decoded into command transactions \
                                (command byte, word counts, match status vs. the known table)."
    )]
    async fn take_dsp1_trace(
        &self,
        Parameters(params): Parameters<TakeDsp1TraceParams>,
    ) -> Result<rmcp::Json<Dsp1TraceResult>, ErrorData> {
        let events = {
            let mut em = self.emulator.lock().await;
            em.take_dsp1_trace().map_err(|e| api_err_to_mcp(&e))?
        };
        // Hitting the cap leaves the final transaction cut off mid-stream;
        // decoding must know that rather than report a short count as a
        // table mismatch (same rule as the CLI --dsp1-trace-commands path).
        let max = self.dsp1_trace_max.load(Ordering::Relaxed);
        let truncated = max > 0 && events.len() >= max;
        let commands = params
            .decode_commands
            .then(|| luna_api::dsp1_commands::decode(&events, truncated));
        let events = events
            .into_iter()
            .map(|ev| Dsp1TraceLine {
                kind: match ev.kind {
                    luna_api::Dsp1TraceKind::Exec => "exec".into(),
                    luna_api::Dsp1TraceKind::DrWrite => "dr_write".into(),
                    luna_api::Dsp1TraceKind::DrRead => "dr_read".into(),
                    luna_api::Dsp1TraceKind::SrRead => "sr_read".into(),
                },
                pc: ev.pc,
                opcode: ev.opcode,
                value: ev.value,
                a: ev.a,
                b: ev.b,
                dr: ev.dr,
                sr: ev.sr,
                rqm: ev.rqm,
            })
            .collect();
        Ok(rmcp::Json(Dsp1TraceResult {
            events,
            commands,
            truncated,
        }))
    }

    #[rmcp::tool(
        description = "Start recording a per-instruction SPC700 trace (PC, registers, \
                                SPC cycle, timer-2 state), capped at `max_events`. Drain with \
                                `take_spc_trace`."
    )]
    async fn enable_spc_trace(
        &self,
        Parameters(params): Parameters<EnableRingTraceParams>,
    ) -> Result<rmcp::Json<EmptyOk>, ErrorData> {
        {
            let mut em = self.emulator.lock().await;
            em.enable_spc_trace(params.max_events)
                .map_err(|e| api_err_to_mcp(&e))?;
        }
        Ok(rmcp::Json(EmptyOk { ok: true }))
    }

    #[rmcp::tool(
        description = "Drain the SPC700 instruction trace (oldest first) and reset the \
                                ring."
    )]
    async fn take_spc_trace(&self) -> Result<rmcp::Json<SpcTraceResult>, ErrorData> {
        let events = {
            let mut em = self.emulator.lock().await;
            em.take_spc_trace().map_err(|e| api_err_to_mcp(&e))?
        };
        let events = events
            .into_iter()
            .map(|ev| SpcTraceLine {
                pc: ev.pc,
                a: ev.a,
                x: ev.x,
                y: ev.y,
                sp: ev.sp,
                psw: ev.psw,
                spc_cycle: ev.spc_cycle,
                t2_int: ev.t2_int,
                t2_out: ev.t2_out,
            })
            .collect();
        Ok(rmcp::Json(SpcTraceResult { events }))
    }
}

impl Default for LunaServer {
    fn default() -> Self {
        Self::new()
    }
}

/// Trivial `{ ok: true }` payload for tools whose only failure mode
/// is an explicit error.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct EmptyOk {
    /// Always `true`. Errors come back as an MCP error response.
    pub ok: bool,
}

#[rmcp::tool_handler]
impl ServerHandler for LunaServer {
    // rmcp's ServerConfig/Implementation are #[non_exhaustive], so a
    // struct expression cannot compile — mutate a Default instead.
    fn get_info(&self) -> rmcp::model::ServerConfig {
        let mut info = rmcp::model::ServerConfig::default();
        let mut implementation = rmcp::model::Implementation::default();
        implementation.name = "luna".into();
        implementation.version = luna_api::VERSION.into();
        info.server_info = implementation;
        info.capabilities = rmcp::model::ServerCapabilities::builder()
            .enable_tools()
            .build();
        info.instructions = Some(
            "luna — a SNES emulator with a full debugging surface. Typical \
                 session: `load_rom` (or start the server as `luna mcp --rom <path>` \
                 and skip it), then `step` / `step_until_frame` / `run` to advance, \
                 `state` / `screenshot` / `frame_hash` to observe, and `peek_memory` / \
                 `peek_vram` / `peek_aram` to inspect memory. Debugging SDK-built \
                 homebrew: `enable_wdm_log` + `enable_nocash_log` before running, then \
                 `take_wdm_log` (assertion hits) and `take_nocash_log` (the ROM's \
                 printf channel) — an empty WDM drain is the green light. Deeper \
                 diagnosis: `enable_cpu_trace` / `enable_mem_trace` and the \
                 coprocessor pairs (dma/dsp/mailbox/sa1/superfx/dsp1/spc), each \
                 drained by its `take_*`. Load symbols (`load_symbols` / \
                 `load_symbols_str`) and every address-taking tool also accepts a \
                 `symbol` name while disassembly and traces become annotated. \
                 `capabilities` lists the live tool catalogue."
                .into(),
        );
        info
    }
}

/// Map [`luna_api::ApiError`] onto an MCP `internal_error` payload.
fn api_err_to_mcp(e: &ApiError) -> ErrorData {
    ErrorData::internal_error(e.to_string(), None)
}

/// Base64-encode bytes with the standard alphabet — the one wire encoding
/// shared by every binary payload this server returns.
fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// Parse an optional symbol-`space` tool param: `cpu` (default) or
/// `aram`/`spc`.
fn parse_space(s: Option<&str>) -> Result<luna_api::SymbolSpace, ErrorData> {
    match s.map(str::to_ascii_lowercase).as_deref() {
        None | Some("cpu") => Ok(luna_api::SymbolSpace::Cpu),
        Some("aram" | "spc") => Ok(luna_api::SymbolSpace::Aram),
        Some(other) => Err(ErrorData::invalid_params(
            format!("unknown space `{other}` (cpu, aram)"),
            None,
        )),
    }
}

/// Parse an optional `force_mapper` tool param into a [`luna_api::MapperKind`],
/// sharing the CLI's `--force-mapper` vocabulary.
fn parse_force_mapper(s: Option<&str>) -> Result<Option<luna_api::MapperKind>, ErrorData> {
    s.map(|k| {
        luna_api::MapperKind::from_cli_str(k).ok_or_else(|| {
            ErrorData::invalid_params(
                format!(
                    "unknown force_mapper `{k}` ({})",
                    luna_api::force_mapper_names()
                ),
                None,
            )
        })
    })
    .transpose()
}

/// Parse an optional `force_region` tool param, sharing the CLI's
/// `--force-region` vocabulary.
fn parse_force_region(s: Option<&str>) -> Result<Option<luna_api::Region>, ErrorData> {
    s.map(|r| {
        luna_api::parse_region(r).ok_or_else(|| {
            ErrorData::invalid_params(format!("unknown force_region `{r}` (ntsc, pal)"), None)
        })
    })
    .transpose()
}

/// Width/height straight from the PNG IHDR (fixed offsets 16..24,
/// big-endian — IHDR is required to be the first chunk), so the reported
/// dimensions are those of whatever the API actually rendered. `(0, 0)`
/// on a malformed buffer.
fn png_dimensions(png: &[u8]) -> (u32, u32) {
    let field = |o: usize| {
        png.get(o..o + 4)
            .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    (field(16), field(20))
}

/// The wire name of a breakpoint's CPU.
const fn cpu_name(cpu: luna_api::BreakCpu) -> &'static str {
    match cpu {
        luna_api::BreakCpu::Snes => "snes",
        luna_api::BreakCpu::Spc => "spc",
        luna_api::BreakCpu::Sa1 => "sa1",
        luna_api::BreakCpu::Gsu => "gsu",
        luna_api::BreakCpu::Dsp => "dsp",
    }
}

/// The wire name of a watchpoint's memory.
const fn space_name(space: luna_api::WatchSpace) -> &'static str {
    match space {
        luna_api::WatchSpace::Bus => "bus",
        luna_api::WatchSpace::Vram => "vram",
        luna_api::WatchSpace::Cgram => "cgram",
        luna_api::WatchSpace::Oam => "oam",
        luna_api::WatchSpace::Aram => "aram",
        luna_api::WatchSpace::Ipl => "ipl",
        luna_api::WatchSpace::DspDataRam => "dsp_data_ram",
        luna_api::WatchSpace::PrgRom => "prg_rom",
        luna_api::WatchSpace::WorkRam => "work_ram",
        luna_api::WatchSpace::SaveRam => "save_ram",
    }
}

/// Flatten a [`luna_api::RunOutcome`] into the wire result shared by
/// `run_until_break` and `run` (issue #92).
fn outcome_to_result(out: &luna_api::RunOutcome) -> RunUntilBreakResult {
    match &out.hit {
        Some(hit) => RunUntilBreakResult {
            steps: out.steps,
            hit: true,
            bp_id: (hit.id != luna_api::BREAK_SOURCE_ID).then_some(hit.id),
            kind: Some(
                match hit.kind {
                    luna_api::BreakKind::Exec => "exec",
                    luna_api::BreakKind::Read => "read",
                    luna_api::BreakKind::Write => "write",
                    luna_api::BreakKind::Brk => "brk",
                    luna_api::BreakKind::Cop => "cop",
                    luna_api::BreakKind::Wdm => "wdm",
                    luna_api::BreakKind::Stp => "stp",
                    luna_api::BreakKind::Nmi => "nmi",
                    luna_api::BreakKind::Irq => "irq",
                    luna_api::BreakKind::Scanline => "scanline",
                    luna_api::BreakKind::Step => "step",
                }
                .into(),
            ),
            cpu: Some(cpu_name(hit.cpu).into()),
            pc: Some(hit.pc),
            addr: hit.addr,
            value: hit.value,
            space: hit.addr.map(|_| space_name(hit.space).into()),
            dma: hit.addr.map(|_| hit.dma),
            interrupted: out.interrupted,
        },
        None => RunUntilBreakResult {
            steps: out.steps,
            hit: false,
            bp_id: None,
            kind: None,
            cpu: None,
            pc: None,
            addr: None,
            value: None,
            space: None,
            dma: None,
            interrupted: out.interrupted,
        },
    }
}

/// Run the Luna MCP server on stdio around `emulator` until the client
/// disconnects — the `luna mcp` entry point (the CLI hands over a fresh
/// `Emulator`, or one preloaded by `--rom <path>`), also used by
/// `claude_desktop_config.json`-style spawns. Blocks until the MCP client
/// closes the stream or sends a shutdown.
pub async fn serve_stdio_with(
    emulator: Emulator,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (stdin, stdout) = stdio();
    let server = LunaServer::with_emulator(emulator)
        .serve((stdin, stdout))
        .await?;
    server.waiting().await?;
    Ok(())
}

// =============================================================================
// Tests
// =============================================================================

#[cfg(test)]
mod tests;
