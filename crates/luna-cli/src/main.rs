//! Luna SNES emulator — command-line entry point.
//!
//! Dispatches the `luna` subcommands (run, test, mcp, state, frames,
//! diff, profile, wram-trace, bench, spc-dump, assets-dump, cart-check).
//! See `ARCHITECTURE.md` §3.2.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

mod audio_check;
mod bench;
mod cart_check;
mod csv;
mod diff;
mod diff_audio;
mod diff_sequence;
mod dumps;
mod fmt;
mod frames;
mod output;
mod parsers;
mod profile;
mod profile_frames;
mod race_sweep;
mod record;
mod render_plan;
mod rom;
mod run;
mod state;
mod strict;
mod test_cmd;
mod ticks;
mod wram_trace;

use diff::{DiffOptions, run_diff};
use diff_audio::{AudioDiffOptions, run_audio_diff};
use diff_sequence::{MinCommon, run_sequence_diff};
use dumps::{run_assets_dump, run_spc_dump};
use frames::run_frames;
use profile::{ProfileOptions, run_profile};
use run::run;
use state::run_state;
use wram_trace::run_wram_trace;

#[derive(Parser, Debug)]
#[command(
    name = "luna",
    version = luna_api::VERSION,
    about = "SNES emulator with introspection API",
    long_about = None,
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// `0x`- or `$`-hex, or decimal, so an address copied out of a linker script or a
/// `.sym` pastes in unchanged.
fn parse_u16_auto(s: &str) -> Result<u16, String> {
    let t = s.trim();
    let (digits, radix) = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .or_else(|| t.strip_prefix('$'))
        .map_or((t, 10), |h| (h, 16));
    u16::from_str_radix(&digits.replace('_', ""), radix)
        .map_err(|e| format!("`{s}`: not a 16-bit address ({e})"))
}

/// A `--force-mapper` help text: `intro`, then the names. They come from
/// `MapperKind::CLI_NAMES` through luna-api, so the nine subcommands that
/// take the flag list the same mappers as the parser accepts.
fn mapper_help(intro: &str) -> String {
    format!("{intro} One of: {}", luna_api::force_mapper_names())
}

#[derive(Subcommand, Debug)]
// The `State` variant carries many optional diagnostic-output paths (one
// per trace/log kind); adding `--sa1-log` tipped it past the 200-byte
// variant-size delta. This enum is parsed exactly once at startup, so the
// size is irrelevant — boxing CLI-arg fields would only add noise.
#[allow(clippy::large_enum_variant)]
enum Command {
    /// Load a ROM, step the CPU N instructions, optionally dump a
    /// screenshot of the resulting PPU state.
    ///
    /// A panic inside the core is caught and reported — the state reached
    /// so far is still dumped.
    Run {
        /// Path to the .sfc / .smc ROM file.
        rom: PathBuf,
        /// Maximum number of CPU instructions to execute before dumping.
        #[arg(short = 'n', long, default_value_t = 64)]
        steps: u64,
        /// Run until PPU frame N (then dump), instead of stopping at the
        /// `-n` instruction count — same as `state --until-frame`. Pins a
        /// `--print-fbhash` / `--screenshot` baseline to a PPU frame so a
        /// codegen change that shifts the instruction count cannot move
        /// the capture onto another animation phase.
        #[arg(long = "until-frame")]
        until_frame: Option<u64>,
        /// If set, render the composited framebuffer as a PNG and write it
        /// to the given path: 256×224, 256×239 while the game runs in
        /// overscan, or 512×448 (512×478 in overscan) with `--native-res`.
        #[arg(long)]
        screenshot: Option<PathBuf>,
        /// Bypass INIDISP forced-blank when rendering. Lets you see
        /// whatever the game has uploaded to VRAM/CGRAM even if its
        /// init left the screen blanked (e.g. a title still waiting on
        /// a Start press).
        #[arg(long)]
        force_display: bool,
        /// If set (1..=4), render ONLY that BG layer. Default is the
        /// composited BG3-over-BG1-over-BG2 frame (right for most
        /// Mode-1 title screens).
        #[arg(long)]
        bg: Option<u8>,
        /// If set, capture the APU's stereo 32 kHz output and write
        /// it to a WAV file at the end of the run. Lets the
        /// emulator be audio-verified without a GUI / sound card.
        #[arg(long)]
        audio_out: Option<PathBuf>,
        /// If set, capture the program's `$21FC` Nocash-TTY output (the SDK's
        /// `SNES_NOCASH` / `SNES_ASSERT` debug channel) and write the raw byte
        /// stream to this file. Lets a headless harness read the ROM's own
        /// log / assertion output with no GUI debugger.
        #[arg(long)]
        nocash_out: Option<PathBuf>,
        /// If set, write captured `WDM $xx` executions (the SDK breakpoint /
        /// `SNES_ASSERT` channel — `WDM $00`) to this file, one
        /// `PC=$xxxxxx operand=$xx` line per hit. A non-empty file means an
        /// assertion or breakpoint fired during the run.
        #[arg(long)]
        wdm_out: Option<PathBuf>,
        /// If set, print a hash of the displayed frame (honouring
        /// `--force-display`) to stdout as `fbhash=<16-hex>`. A stable,
        /// cross-architecture visual-regression key — it hashes the same
        /// pixels `--screenshot` writes, before PNG encoding (so it is immune
        /// to the build-dependent PNG encoder). Ideal as an external test
        /// harness's baseline key. See `docs/trace_determinism.md` for which
        /// outputs (fbhash / trace counts / WRAM bytes) are cross-arch-stable
        /// and how strongly each may be asserted.
        #[arg(long)]
        print_fbhash: bool,
        /// Emit the native 512×448 frame: hi-res modes 5/6 and
        /// pseudo-512 keep their two horizontal subpixels per dot, interlace
        /// keeps both fields as separate lines — instead of the default
        /// 256×224 averaged view. Applies to `--screenshot` and
        /// `--print-fbhash`.
        #[arg(long = "native-res")]
        native_res: bool,
        #[arg(
            long = "force-mapper",
            help = mapper_help(
                "Force a cartridge mapper, bypassing header auto-detection — same as `state`/`frames`. Needed for checksum-invalid homebrew / reference ROMs (e.g. the `PeterLemon` corpus) so they can reach `--print-fbhash`."
            )
        )]
        force_mapper: Option<String>,
        /// Force the video standard (ntsc, pal), overriding the cartridge
        /// header's country byte. Changes the scanline count (262/312) and
        /// frame rate — required to reproduce the golden harness, which runs
        /// the `PeterLemon` corpus as PAL to match krom's reference captures.
        #[arg(long = "force-region")]
        force_region: Option<String>,
        /// What RAM holds before the ROM boots: `zero`
        /// (default), `ones`, `random` (a seed is derived and printed) or
        /// `random=<seed>` (decimal or 0x hex — replays an exact machine).
        /// Fills WRAM, VRAM, CGRAM, OAM, APU RAM and the cartridge RAM no
        /// battery keeps (Game Pak RAM, BW-RAM, I-RAM); a boot bug that only
        /// shows on real hardware's garbage RAM shows here too.
        #[arg(long = "power-on")]
        power_on: Option<String>,
        /// Hardware strict mode: also journal what a real console would
        /// refuse or corrupt (see `luna strict`) and print it after the
        /// state. Exit 1 if there is any fault. Observation only: the run
        /// itself is unchanged.
        #[arg(long = "strict-hw")]
        strict_hw: bool,
    },
    /// Run manifest-driven homebrew tests: one TOML per
    /// test (rom, input, run bound, asserts), executed in-process
    /// through `luna-api`. Exit 0 = all pass, 1 = assert failures,
    /// 2 = manifest/usage errors (2 wins over 1) — the CI contract. A
    /// manifest that errors is named (`ERROR <path>: ...`, and in the
    /// `--report json` `errors` array) and stops the run early; the
    /// manifests that ran are still reported. The machine is set
    /// per manifest, not by flags: `region = "pal"` (or `"ntsc"`) forces
    /// the video standard as `--force-region` does, `force_mapper` the
    /// mapper, `power_on` / `seed` the RAM the ROM boots on.
    Test {
        /// Manifest files, or directories scanned recursively for
        /// `*.toml`. Defaults to `./tests`.
        paths: Vec<std::path::PathBuf>,
        /// Rewrite each manifest's `asserts.fbhash`, the checkpoints'
        /// `fbhash` and the memory blocks that did not match with the
        /// measured values (regenerate goldens after an intended change).
        /// Formatting and comments are preserved.
        #[arg(long)]
        update: bool,
        /// Only run manifests whose path contains this substring.
        #[arg(long)]
        only: Option<String>,
        /// Also print a machine-readable JSON report to stdout.
        #[arg(long = "report", value_parser = ["json"])]
        report: Option<String>,
        /// Run up to N manifests at once (0 = one per CPU). Each manifest
        /// gets its own emulator; the report is the same lines in the same
        /// order, and the same exit code, as a serial run. Manifests chained
        /// through a battery file (one's `srm_out` is another's `srm_in`)
        /// still run one after another, in path order; there is no other
        /// ordering between manifests.
        #[arg(long, default_value_t = 1)]
        jobs: usize,
        /// Compose the picture on every frame, as before. By default a
        /// manifest has it composed only on the frames it reads (a
        /// checkpoint's `fbhash`, the final frame): the machine and the
        /// report are the same, the run is faster. Ignored with
        /// `render = false`, which keeps its meaning.
        #[arg(long = "render-all")]
        render_all: bool,
        /// Run every manifest from power-on, on its own. By default
        /// manifests that start from the same machine (the same ROM, mapper,
        /// region, power-on RAM, ports) and press the same buttons for a
        /// while are chained: each resumes from the state the one before took
        /// at the frame where they part, so their common beginning is played
        /// once. The report, the failure lines and the exit code are the
        /// same; one stderr line, `prefix sharing: ...`, says what was
        /// shared. A manifest with a `[[poke]]`, `inject_*_at`, `input_at`, an
        /// `at_symbol` checkpoint, a `steps` bound, a battery file,
        /// `[asserts.trace]`, or `input2` / `mouse` / `superscope` always
        /// runs alone.
        #[arg(long = "no-share")]
        no_share: bool,
    },
    /// Serve the Luna MCP server on stdio.
    ///
    /// Once started, Luna exposes its full tool catalogue (load / run /
    /// observe / trace — see the book's MCP section, or the
    /// `capabilities` tool at runtime) to any connected MCP client
    /// (Claude Desktop, Claude Code, custom clients). The process stays
    /// alive until the client closes the stream. With `--rom`, the
    /// session starts with the ROM (and symbols) already loaded.
    Mcp {
        /// Preload a ROM so the client can skip `load_rom` (a `<rom>.sym`
        /// beside it is auto-loaded, wlalink-style).
        #[arg(long)]
        rom: Option<std::path::PathBuf>,
        /// Explicit WLA-DX `.sym` to load after the ROM (overrides the
        /// beside-ROM auto-detection).
        #[arg(long, requires = "rom")]
        sym: Option<std::path::PathBuf>,
        #[arg(
            long = "force-mapper",
            requires = "rom",
            help = mapper_help(
                "Force the mapper for `--rom` instead of header auto-detection."
            )
        )]
        force_mapper: Option<String>,
        /// Force the video standard for `--rom` (ntsc, pal).
        #[arg(long = "force-region", requires = "rom")]
        force_region: Option<String>,
    },
    /// Run the emulator through `luna-api` and emit a JSON state
    /// snapshot — the same data the MCP `state` tool returns.
    ///
    /// This is the dogfood path: the API surface that the CLI, GUI and
    /// MCP server all share. Use it to test the API directly without
    /// going through any transport.
    State {
        /// Path to the .sfc / .smc ROM file.
        #[arg(required_unless_present = "schema")]
        rom: Option<PathBuf>,
        /// Print the JSON Schema of the state JSON (`EmulatorState`, plus
        /// the `peeks` array `--out` adds) to stdout and exit — no ROM
        /// needed. The machine-readable map of every nested field a harness
        /// can `jq`.
        #[arg(long)]
        schema: bool,
        /// CPU instructions to execute before snapshotting.
        #[arg(short = 'n', long, default_value_t = 1000)]
        steps: u64,
        #[arg(
            long = "force-mapper",
            help = mapper_help(
                "Force a cartridge mapper, bypassing header auto-detection. Needed for headerless homebrew test ROMs (e.g. the `PeterLemon` Super FX / GSU plot tests)."
            )
        )]
        force_mapper: Option<String>,
        /// Force the video standard (ntsc, pal), overriding the cartridge
        /// header's country byte. Changes the scanline count (262/312) and
        /// frame rate — required to reproduce the golden harness, which runs
        /// the `PeterLemon` corpus as PAL to match krom's reference captures.
        #[arg(long = "force-region")]
        force_region: Option<String>,
        /// What RAM holds before the ROM boots: `zero`
        /// (default), `ones`, `random` (a seed is derived and printed) or
        /// `random=<seed>` (decimal or 0x hex — replays an exact machine).
        /// Fills WRAM, VRAM, CGRAM, OAM, APU RAM and the cartridge RAM no
        /// battery keeps (Game Pak RAM, BW-RAM, I-RAM); a boot bug that only
        /// shows on real hardware's garbage RAM shows here too.
        #[arg(long = "power-on")]
        power_on: Option<String>,
        /// Install a DSP coprocessor firmware (`dsp1b.rom`) into luna's
        /// firmware folder, then load — needed for DSP-1 games (Super
        /// Mario Kart, Pilotwings). Persists for future runs.
        #[arg(long = "dsp1-rom")]
        dsp1_rom: Option<PathBuf>,
        /// Load a WLA-DX `.sym` symbol file (overrides the automatic
        /// `<rom>.sym` detection). Symbol names then annotate the CPU
        /// disassembly and resolve in the debug tooling.
        #[arg(long = "sym")]
        sym: Option<PathBuf>,
        /// Load a save state (a `.luna` blob from the GUI's save-state
        /// slots, `~/.local/luna/states/<rom-slug>.slot<N>.luna`) right
        /// after the ROM loads, before the `-n` warm-up. Lets a headless
        /// run resume from a GUI-captured scene (e.g. to inspect a bug the
        /// CLI can't reach without input). The state must match this ROM.
        #[arg(long = "load-state")]
        load_state: Option<PathBuf>,
        /// Write the machine state (the `.luna` blob the GUI's slots and
        /// `--load-state` read) at the end of the run, after the bounds and
        /// every other output. Pair it with `--load-state` to cut a long run
        /// in two. The last frame is composed, so the picture it holds is
        /// whole (not with `--no-render`).
        #[arg(long = "save-state", value_name = "FILE")]
        save_state: Option<PathBuf>,
        /// Write captured `WDM $xx` executions (the SDK breakpoint /
        /// `SNES_ASSERT` channel) to this file — parity with `luna run`,
        /// so an input-driven test keeps the WDM oracle.
        #[arg(long = "wdm-out")]
        wdm_out: Option<PathBuf>,
        /// Print `fbhash=<16-hex>` — the cross-arch-stable displayed-frame key
        /// (same as `luna run --print-fbhash`) — so an input-driven
        /// `state` run can also emit a visual baseline.
        #[arg(long)]
        print_fbhash: bool,
        /// Track the 65C816 call stack (JSR/JSL/RTS/RTL + interrupts)
        /// during the run; the `--out` JSON gains a
        /// `call_stack` array of `{pc, from, kind, symbol}` frames.
        #[arg(long = "call-stack")]
        call_stack: bool,
        /// Emit the native 512×448 frame: hi-res modes 5/6 and
        /// pseudo-512 keep their two horizontal subpixels per dot, interlace
        /// keeps both fields as separate lines — instead of the default
        /// 256×224 averaged view. Applies to `--screenshot` and
        /// `--print-fbhash`.
        #[arg(long = "native-res")]
        native_res: bool,
        /// Leave the picture uncomputed. The machine runs exactly the
        /// same (cycles, registers, VRAM / OAM / CGRAM, the `$213E` sprite
        /// flags) but no pixel is composed, about half the time of a run.
        /// For a run that reads memory and never the screen; refused with
        /// an option that reads the picture.
        #[arg(
            long = "no-render",
            conflicts_with_all = [
                "screenshot", "screenshot_frames", "print_fbhash", "native_res", "layer_shots"
            ]
        )]
        no_render: bool,
        /// Compose the picture on every frame, as before. By default a run
        /// bounded by `--until-frame` composes it only on the frames an
        /// output reads (the last one, the `--screenshot-frames` ones): the
        /// machine, the report and the pictures are the same, the run is
        /// faster. Ignored with `--no-render`.
        #[arg(long = "render-all", conflicts_with = "no_render")]
        render_all: bool,
        /// Write each layer of the last frame alone into this directory:
        /// `bg1.png` … `bg4.png`, `obj.png`, transparent where the layer
        /// shows nothing. Each is composed with the picture, line by line,
        /// so it is the same instant as `--screenshot`, HDMA and mid-frame
        /// writes included. A layer shows its own colour (before colour
        /// math, master brightness applied) wherever it reaches the main
        /// or the sub screen, TM / TS and their windows applied. The
        /// `--out` JSON gains `layers.overlaps`: every pair of layers that
        /// both show a pixel, with the count and the box around them.
        #[arg(long = "layer-shots")]
        layer_shots: Option<PathBuf>,
        /// With `--layer-shots`: only these layers, comma-separated
        /// (`bg1,bg2,bg3,bg4,obj`; default all five).
        #[arg(long = "layers", requires = "layer_shots")]
        layers: Option<String>,
        /// Mesen2's trace logger for the 65C816: one text row per
        /// instruction, written to PATH as Mesen2 writes its trace file —
        /// the 24-bit PC, two spaces, then the row as the format lays it
        /// out. The default format is Mesen2's (disassembly, effective
        /// address, value, registers, flags, scanline and dot).
        #[arg(long = "trace-log")]
        trace_log: Option<PathBuf>,
        /// With `--trace-log`: the row format, in Mesen2's tags
        /// (`[Disassembly]`, `[A,4h]`, `[Scanline,3]`, `[Align,38]`…; see
        /// the guide).
        #[arg(long = "trace-format", requires = "trace_log")]
        trace_format: Option<String>,
        /// With `--trace-log`: only the instructions for which this
        /// expression (the debugger's language) holds, at the opcode fetch
        /// or at one of the instruction's memory accesses.
        #[arg(long = "trace-condition", requires = "trace_log")]
        trace_condition: Option<String>,
        /// With `--trace-log`: addresses as numbers, without the names
        /// of the labels and the loaded symbols (Mesen2's "Use labels"
        /// unticked).
        #[arg(long = "trace-no-labels", requires = "trace_log")]
        trace_no_labels: bool,
        /// Dump all 64 KB of PPU VRAM (raw bytes) to this file after the
        /// run. For diagnosing the framebuffer DMA → VRAM → display path.
        #[arg(long = "dump-vram")]
        dump_vram: Option<PathBuf>,
        /// Dump the coprocessor work RAM (Super FX Game Pak RAM) raw bytes
        /// to this file, bypassing GSU ownership gating. For comparing
        /// luna's CPU-prepared GSU inputs against a reference.
        #[arg(long = "dump-coproc-ram")]
        dump_coproc_ram: Option<PathBuf>,
        /// Dump all 64 KB of APU audio RAM (ARAM) raw bytes to this file.
        /// For diagnosing the SPC700 sound driver / CPU↔SPC handshake.
        #[arg(long = "dump-aram")]
        dump_aram: Option<PathBuf>,
        /// Where to write the JSON state. Use `-` for stdout.
        #[arg(long, default_value = "-")]
        out: PathBuf,
        /// Optional screenshot output path (PNG).
        #[arg(long)]
        screenshot: Option<PathBuf>,
        /// Write one PNG per frame of a range into `--screenshot-dir`, in
        /// this one run: `A..B` is every frame from `A` to `B` included,
        /// `A..B/K` one frame in `K` from `A`. Each file is
        /// `frame_NNNNNN.png`, the picture `--until-frame N --screenshot`
        /// would write. Repeatable. Example: `--screenshot-frames
        /// 1090..1150/2 --screenshot-frames 1440..1560/3 --screenshot-dir
        /// shots --until-frame 1560`.
        #[arg(
            long = "screenshot-frames",
            value_name = "A..B[/K]",
            requires_all = ["screenshot_dir", "until_frame"],
            conflicts_with_all = ["cpu_trace_from", "mem_trace_from", "dma_trace_from", "superfx_trace_from"]
        )]
        screenshot_frames: Vec<String>,
        /// The directory `--screenshot-frames` writes into (created if
        /// absent).
        #[arg(long = "screenshot-dir", requires = "screenshot_frames")]
        screenshot_dir: Option<PathBuf>,
        /// Write who wrote what into VRAM over the run: one line per range
        /// of words and per source — the label a DMA read its bytes from,
        /// or the routine that wrote `$2118/$2119` — then the ranges two
        /// different sources both wrote. A tile sheet loaded over a
        /// tilemap shows there, where a frame hash only says the picture
        /// changed. The JSON report carries the same table
        /// (`vram_writers`).
        #[arg(
            long = "vram-writers",
            value_name = "PATH",
            conflicts_with = "dma_trace"
        )]
        vram_writers: Option<PathBuf>,
        /// With `--vram-writers`: leave out the writes before this frame
        /// (the loading of the first screen).
        #[arg(
            long = "vram-writers-from",
            value_name = "FRAME",
            default_value_t = 0,
            requires = "vram_writers"
        )]
        vram_writers_from: u64,
        /// Optional audio dump path (32 kHz stereo WAV).
        #[arg(long)]
        audio_out: Option<PathBuf>,
        /// Also write each S-DSP voice on its own, `voice0.wav` to
        /// `voice7.wav` in this folder (created if absent): 32 kHz stereo,
        /// the voice's output after its envelope and its left / right
        /// volume, before the main volume, the echo and the `FLG` mute.
        /// Sample `n` of a file is sample `n` of `--audio-out`, so a note
        /// can be followed voice by voice. Sixty seconds unless
        /// `--voice-wav-seconds` says otherwise. Example:
        /// `--until-frame 1800 --voice-wav-dir voices/`.
        #[arg(long = "voice-wav-dir")]
        voice_wav_dir: Option<PathBuf>,
        /// With `--voice-wav-dir`: how many seconds of each voice to keep
        /// (default 60; each second costs about a megabyte of memory for
        /// the eight voices). A longer run says how many samples the
        /// files lack.
        #[arg(
            long = "voice-wav-seconds",
            requires = "voice_wav_dir",
            value_parser = clap::value_parser!(u32).range(1..=3600)
        )]
        voice_wav_seconds: Option<u32>,
        /// Scripted joypad-1 input. Format: comma-separated
        /// `frame:hex` checkpoints (frame number in decimal, hex
        /// mask with optional `0x` prefix). The mask is latched at
        /// the start of the named PPU frame and held until the next
        /// checkpoint overrides it.
        ///
        /// Example: `--input "100:0x1000,110:0"` holds Start
        /// (`$1000`) for frames 100..=109 then releases.
        ///
        /// JOY1 bit layout: B(15) Y(14) Sel(13) Start(12)
        /// Up/Down/Left/Right(11..8) A(7) X(6) L(5) R(4).
        #[arg(long)]
        input: Option<String>,
        /// Scripted joypad-2 input, same `frame:hex` grammar as `--input`
        /// (a two-player probe, or replaying an MCP `script_p2` capture).
        #[arg(long)]
        input2: Option<String>,
        /// Scripted input for Super Multitap pads B, C, D — players 3, 4, 5
        /// with `--port2 multitap` (pad A is player 2, `--input2`). Same
        /// grammar as `--input`.
        #[arg(long)]
        input3: Option<String>,
        /// Player 4 (multitap pad C) — see `--input3`.
        #[arg(long)]
        input4: Option<String>,
        /// Player 5 (multitap pad D) — see `--input3`.
        #[arg(long)]
        input5: Option<String>,
        /// Controller port-1 device: `pad` (default), `mouse`, `superscope`,
        /// `multitap`, or `none` for an unplugged port (its data lines read
        /// 0 for ever, where a pad's idle high — auto-read cannot tell them
        /// apart, only a manual read past bit 15 can).
        #[arg(long, default_value = "pad")]
        port1: String,
        /// Controller port-2 device: `pad` (default), `mouse`, `superscope`,
        /// `multitap` (players 2-5: `--input2` … `--input5`), or `none` for
        /// an unplugged port — see `--port1`.
        #[arg(long, default_value = "pad")]
        port2: String,
        /// Scripted SNES Mouse motion, applied to whichever port is set to
        /// `mouse`. `frame:dx,dy,buttons` entries separated by `;` (signed
        /// dx/dy; buttons bit0=left, bit1=right). Example: `--mouse "60:5,-3,1"`.
        #[arg(long)]
        mouse: Option<String>,
        /// Scripted Super Scope aim, applied to whichever port is set to
        /// `superscope`. `frame:x,y,buttons` entries separated by `;` (absolute
        /// screen pixels; buttons bit0=trigger, bit1=cursor, bit2=turbo,
        /// bit3=pause). Example: `--superscope "120:128,112,1"`.
        #[arg(long)]
        superscope: Option<String>,
        /// Optional memory peek(s) after snapshot.  Format:
        /// `BANK:OFFSET:COUNT` (ALL hex — `:20` is 32 bytes; a count can
        /// say its base, `:0x20` hex or `:#32` decimal), or a WLA-DX label `NAME[:COUNT]` resolved through the
        /// loaded `.sym` table (auto-detected `<rom>.sym` or `--sym`;
        /// count defaults to 1).  Can be specified multiple times.  The
        /// whole 24-bit space is readable (WRAM, ROM incl. `$C0-$FF`
        /// `HiROM`, SRAM, coproc RAM); the `$2000-$5FFF` register band
        /// reads `0` (no side effects), except the DMA registers
        /// `$4300-$437F` which read their real values, and an unmapped range reads `$FF`
        /// with a stderr note and `unmapped` in the JSON entry.  Output
        /// goes to stderr as a labelled hex dump.  Examples:
        /// `--peek 7E:0200:220`, `--peek monster_x:2`.
        /// `APU:OFFSET:COUNT` reads the SPC700's RAM, and `VRAM:WORD:COUNT`
        /// reads `COUNT` bytes of PPU VRAM from a **word** address (as
        /// `VMADD` takes it): `--peek VRAM:7340:6` is three tilemap entries.
        /// `CGRAM:COLOR:COUNT` reads `COUNT` bytes of the palette from a
        /// colour index (as `CGADD` takes it): `--peek CGRAM:10:#32` is
        /// the sixteen colours of palette 1. `OAM:OFFSET:COUNT` reads the
        /// PPU's own OAM (544 bytes, offset in hex; not the WRAM mirror):
        /// `--peek OAM:0:#16` is the first four sprites. `PPU:REGISTER:COUNT`
        /// reads `COUNT` write-only PPU registers as the PPU holds them:
        /// `--peek PPU:2101:1` is OBSEL (INIDISP, OBSEL, BGMODE, MOSAIC,
        /// M7SEL, `$2123-$212F`, CGWSEL, CGADSUB, SETINI; any other is refused).
        #[arg(long = "peek")]
        peek: Vec<String>,
        /// Assert memory equals expected bytes after warm-up. Format:
        /// `BANK:OFFSET=HEX` (all hex), or a WLA-DX label `NAME=HEX`
        /// resolved through the loaded `.sym` table. Prints `PASS`/`FAIL`
        /// per spec and exits non-zero if any fails. Repeatable.
        /// Examples: `--assert 7E:0010=AB12`, `--assert r_done=EFBE`.
        #[arg(long = "assert")]
        assert: Vec<String>,
        /// Assert APU-RAM equals expected bytes (`OFFSET=HEX`). Like
        /// `--assert` but over ARAM. Repeatable.
        #[arg(long = "assert-aram")]
        assert_aram: Vec<String>,
        /// Assert VRAM equals expected bytes (`OFFSET=HEX`). Like
        /// `--assert` but over VRAM. Repeatable.
        #[arg(long = "assert-vram")]
        assert_vram: Vec<String>,
        /// Assert CGRAM (palette) equals expected bytes (`OFFSET=HEX`, byte
        /// offset into the 512-byte CGRAM, low byte of each colour first).
        /// Like `--assert` but over CGRAM. Repeatable.
        #[arg(long = "assert-cgram")]
        assert_cgram: Vec<String>,
        /// Run until PPU frame N (then snapshot), instead of stopping at the
        /// `-n` instruction count. Makes input→assert probes land on an exact
        /// frame rather than a generous `-n`. The stop is at the wrap back to
        /// line 0: `--screenshot` shows the picture drawn in the previous
        /// lines 1-224, while `--peek` of OAM / PPU / VRAM reads what the
        /// V-blank NMI has since written for the NEXT picture, one frame
        /// ahead. To read the state that drew the picture, stop with
        /// `--until-pc` on the NMI handler instead (see the guide).
        #[arg(long = "until-frame")]
        until_frame: Option<u64>,
        /// Run until execution reaches this routine (then snapshot): a
        /// `.sym` label, `label+N`, or `BANK:OFFSET` in hex. The stop is
        /// just before its first instruction runs, so `--peek` reads the
        /// state the routine receives — consistent where a frame boundary
        /// falls in the middle of a game tick. `--input` scripts stay
        /// indexed by frame. Bounded by `--until-frame` when given (else
        /// 36000 frames); not reaching it is an error, exit 1. The frame
        /// and scanline of the stop are printed and land in the JSON as
        /// `until_pc`. Example: `--until-pc tickEnd --hit 120`.
        #[arg(
            long = "until-pc",
            conflicts_with_all = ["cpu_trace_from", "mem_trace_from", "dma_trace_from", "superfx_trace_from"]
        )]
        until_pc: Option<String>,
        /// With `--until-pc`: stop the N-th time execution reaches it
        /// (default 1, the first).
        #[arg(
            long = "hit",
            default_value_t = 1,
            requires = "until_pc",
            value_parser = clap::value_parser!(u64).range(1..)
        )]
        hit: u64,
        /// With `--until-pc`: stop only at an arrival where this expression,
        /// in Mesen2's debugger language, is non-zero (`--hit N`: the N-th
        /// such arrival). Labels stand for their address, `[label]` reads a
        /// byte and `{label}` a word. The JSON's `until_pc.hits_seen` is the
        /// arrival it stopped on. Example: `--until-pc tick --until-if
        /// "[score] != 0"`.
        #[arg(long = "until-if", requires = "until_pc")]
        until_if: Option<String>,
        /// With `--until-pc`: run N more frames after the stop, then take
        /// the screenshot, the `--layer-shots`, the `--peek`s and the
        /// `--out` as usual — one run per screen instead of one to find the
        /// arrival and one to capture. The scripted input and the
        /// `--poke-at`s keep going on those frames; the JSON's `until_pc`
        /// still gives the frame and the line of the arrival. Example:
        /// `--until-pc matchDecide --hit 6382 --then-frames 40
        /// --screenshot end.png`.
        #[arg(long = "then-frames", requires = "until_pc", value_parser = clap::value_parser!(u64).range(1..))]
        then_frames: Option<u64>,
        /// Read every `--peek` EACH time execution reaches this routine
        /// (same forms as `--until-pc`), one line per arrival with its
        /// frame and scanline: a whole run's worth of consistent samples
        /// in one emulator run, with no trace code in the ROM. The run
        /// length stays `-n` / `--until-frame` / `--until-pc`. Rows go to
        /// stderr, to `--peek-at-out` as CSV, and into the JSON as
        /// `peek_hits`. Example:
        /// `--peek-at tickEnd --peek pl_x:#36 --until-frame 600`.
        #[arg(
            long = "peek-at",
            conflicts_with_all = ["cpu_trace_from", "mem_trace_from", "dma_trace_from", "superfx_trace_from"]
        )]
        peek_at: Option<String>,
        /// Write the `--peek-at` rows as CSV (`hit,frame,line` then one
        /// column of hex bytes per `--peek`) instead of printing them.
        #[arg(long = "peek-at-out", requires = "peek_at")]
        peek_at_out: Option<PathBuf>,
        /// Write every `--poke` into memory when execution reaches this
        /// routine (a `.sym` label, `label+N`, `BANK:OFFSET`), at its
        /// `--poke-hit`-th arrival, just before its first instruction:
        /// puts the game in a state it does not reach by itself, with no
        /// test code in the ROM. A `--peek-at` on the same routine reads
        /// the bytes written. Example: `--poke-at tickStart --poke-hit 91
        /// --poke ball_x=4001 --poke ball_y=3000`. Repeatable: each
        /// `--poke-at` takes the `--poke-hit` and the `--poke`s that
        /// follow it, up to the next one.
        #[arg(
            long = "poke-at",
            requires = "poke",
            conflicts_with_all = ["cpu_trace_from", "mem_trace_from", "dma_trace_from", "superfx_trace_from"]
        )]
        poke_at: Vec<String>,
        /// With `--poke-at`: the arrival the bytes are written at
        /// (default 1, the first). One per `--poke-at`.
        #[arg(
            long = "poke-hit",
            requires = "poke_at",
            value_parser = clap::value_parser!(u64).range(1..)
        )]
        poke_hit: Vec<u64>,
        /// Bytes to write at the `--poke-at` before it: `NAME=HEX` or
        /// `BANK:OFFSET=HEX`, the `--assert` grammar — hex bytes in memory
        /// order, so a 16-bit `$0140` is `4001`. WRAM only (`$7E`/`$7F` or the low
        /// RAM mirror): any other address is refused, exit 2. Repeatable.
        #[arg(long = "poke", requires = "poke_at")]
        poke: Vec<String>,
        /// Force an NMI just BEFORE the instruction at this routine
        /// (`SPEC` or `SPEC:N`: a `.sym` label, `label+N`, or `BANK:OFFSET`;
        /// `N` = the arrival, default 1; with a bare `BANK:OFFSET` write
        /// `BANK:OFFSET:N`). A synthetic extra edge, not hardware: the real
        /// `VBlank` NMI still comes, so a frame can see two. Not injected, with
        /// the reason, when `NMITIMEN.7` is clear. Never reached: an error.
        /// Repeatable; sweep a race by running once per `N`.
        #[arg(long = "inject-nmi-at", value_name = "SPEC[:N]")]
        inject_nmi_at: Vec<String>,
        /// Force an IRQ just BEFORE the instruction at this routine (same
        /// `SPEC[:N]` as `--inject-nmi-at`). A single edge, `$4211` untouched.
        /// Not injected, with the reason, while the I flag is set.
        #[arg(long = "inject-irq-at", value_name = "SPEC[:N]")]
        inject_irq_at: Vec<String>,
        /// Index every input script (`--input` … `--input5`, `--mouse`,
        /// `--superscope`) by **arrivals on this routine** instead of by
        /// frame: entry `N:` applies the N-th time execution reaches it
        /// (a `.sym` label, `label+N`, or `BANK:OFFSET`). A frame number
        /// lands in a different game tick when the code gets faster or
        /// slower; an arrival does not, so the run depends on the game's
        /// logic alone. The press changes the controller, and the game
        /// sees it at its next read: with the auto-read, from arrival N+1.
        /// A joypad entry `N+K:` sets the mask K frames after the N-th
        /// arrival, for a screen that ignores a button held as it opens.
        /// Example: `--input-at tickStart --input "81:0x0800,96:0"`, or
        /// `--input-at screen_open --input "3+30:0x8000,3+36:0"`.
        #[arg(
            long = "input-at",
            conflicts_with_all = ["cpu_trace_from", "mem_trace_from", "dma_trace_from", "superfx_trace_from"]
        )]
        input_at: Option<String>,
        /// Load battery SRAM from a `.srm` file before running (the other
        /// half of a power-cycle test — write it with `--srm-out` in run A,
        /// read it back in run B).
        #[arg(long = "srm-in")]
        srm_in: Option<PathBuf>,
        /// Write battery SRAM to a `.srm` file after the run.
        #[arg(long = "srm-out")]
        srm_out: Option<PathBuf>,
        /// Optional CPU↔APU mailbox traffic log. When set, every
        /// CPU read/write of `$2140-$2143` during the run is captured
        /// and written to the given path as CSV with columns:
        /// `mclk_total,frame_ntsc,pc,kind,port,value` (one row per event).
        /// Useful for diagnosing APU handshake stalls (e.g. SMW's
        /// music-driver "wait for ack" deadlock).
        #[arg(long = "apu-log")]
        apu_log: Option<PathBuf>,
        /// Optional DSP register-write trace. Captures every
        /// write to a `$00-$7F` DSP register with an SPC-cycle timestamp
        /// and writes CSV columns `spc_cycles,reg,name,value` — `name`
        /// decodes the register (`V0_ADSR1`, `KON`, `FLG`, …). Answers
        /// "did my KON/KOFF sequence reach the chip in the order I
        /// intended?", which a WAV capture cannot show.
        #[arg(long = "dsp-trace")]
        dsp_trace: Option<PathBuf>,
        /// Cap on captured DSP register writes (see `--dsp-trace`).
        #[arg(long = "dsp-trace-max", default_value_t = 100_000)]
        dsp_trace_max: usize,
        /// Optional DSP note events, JSON lines: one per voice keyed on
        /// by a `KON` (`$4C`) write, with the PPU frame number, the SPC
        /// cycle of the write and that voice's `srcn`, `pitch` (14 bits),
        /// `vol_l`, `vol_r` (signed), `adsr1`, `adsr2` and `gain`, read
        /// when the voice really starts (the end of the 5-sample KON delay,
        /// `start_spc_cycles`), so a `PITCH` written just after the `KON`
        /// is seen. A `PITCH` written later than that delay is not: use
        /// `--dsp-trace` for the full register story. A whole piece of
        /// music lines up with the picture from one command.
        #[arg(long = "dsp-events")]
        dsp_events: Option<PathBuf>,
        /// Cap on captured notes (see `--dsp-events`).
        #[arg(long = "dsp-events-max", default_value_t = 100_000)]
        dsp_events_max: usize,
        /// Optional SA-1 MMIO traffic log. When set, every CPU read/write
        /// of an SA-1 register `$2200-$23FF` during the run is captured and
        /// written to the given path as CSV with columns:
        /// `mclk_total,frame_ntsc,pc,kind,reg,value` (one row per event).
        /// Useful for diagnosing the CPU↔SA-1 handshake (e.g. the SMRPG
        /// intro deadlock).
        #[arg(long = "sa1-log")]
        sa1_log: Option<PathBuf>,
        /// Optional SA-1-*side* execution log. When set, the SA-1's own
        /// reads/writes of its registers `$2200-$23FF` AND its *writes*
        /// to I-RAM (`$3000-$37FF`, reported as `$30xx` even via the
        /// `$0000-$07FF` mirror) are captured with the SA-1 PC and
        /// written as CSV (`seq,sa1_pc,kind,reg,value`). The I-RAM
        /// writes expose the cross-CPU handshake flags (e.g. Kirby's
        /// `$300A`/`$300E`) that the MMIO-only view can't show. Reads of
        /// I-RAM are NOT logged (they flood when the SA-1 spins on a
        /// flag). Complements `--sa1-log` (S-CPU side) to see why the
        /// SA-1 (re)asserts a register, e.g. the SMRPG SCNT=$87 loop.
        #[arg(long = "sa1-side-log")]
        sa1_side_log: Option<PathBuf>,
        /// Optional FULL SA-1 instruction trace: a pre-opcode register
        /// snapshot per SA-1 instruction, written as CSV
        /// (`seq,pc,a,x,y,sp,p,db,dp,e`). Diff this PC stream against a
        /// bsnes/Mesen2 SA-1 trace to localise the SMRPG deadlock.
        #[arg(long = "sa1-trace")]
        sa1_trace: Option<PathBuf>,
        /// Cap the SA-1 instruction trace at this many events (default
        /// 200 000).
        #[arg(long = "sa1-trace-max", default_value_t = 200_000)]
        sa1_trace_max: usize,
        /// Optional FULL Super FX (GSU) instruction trace: a per-opcode
        /// snapshot written as CSV (`seq,mclk,go,stop,pc,opcode,sfr,r0..r15`).
        /// Diff this
        /// PC/register stream against a bsnes/siena GSU trace to localise
        /// rendering divergences.
        #[arg(long = "superfx-trace")]
        superfx_trace: Option<PathBuf>,
        /// Cap the Super FX instruction trace at this many events (default
        /// 200 000).
        #[arg(long = "superfx-trace-max", default_value_t = 200_000)]
        superfx_trace_max: usize,
        /// Instruction count at which to begin the Super FX trace, like
        /// `--dma-trace-from` (an instruction count, not a frame: for frame
        /// N, take `stats.instructions_executed` from
        /// `luna state --until-frame N --out -`). The trace is a ring that
        /// keeps the most recent events once full, so the run's end picks
        /// the window; this trims its head, giving exactly [from, end] as
        /// long as that fits under `--superfx-trace-max`.
        #[arg(long = "superfx-trace-from", default_value_t = 0)]
        superfx_trace_from: u64,
        /// Optional Super FX bus-ownership trace: every CPU read of Game
        /// Pak ROM or RAM made while the GSU owned it, as CSV
        /// (`seq,frame,line,mclk,pc,addr,kind`). Those reads return the
        /// busy vector or open bus — silently, on hardware too — so this
        /// names the instruction that did it. `gsu.bus_violations` in
        /// `--out -` counts them without the trace.
        #[arg(long = "gsu-bus-trace")]
        gsu_bus_trace: Option<PathBuf>,
        /// Cap the Super FX bus-ownership trace (default 200 000).
        #[arg(long = "gsu-bus-trace-max", default_value_t = 200_000)]
        gsu_bus_trace_max: usize,
        /// Optional DSP-1 (`µPD77C25`) trace: microcode execution AND the
        /// CPU-side DR/SR port traffic in ONE interleaved stream, as CSV
        /// (`seq,kind,pc,opcode,value,a,b,dr,sr,rqm`). `kind` is E/W/R/S
        /// (exec, DR write, DR read, SR poll) — so the command handshake
        /// is readable directly: did the byte land before or after RQM
        /// cleared? Parity with `--superfx-trace` / `--sa1-trace`.
        #[arg(long = "dsp1-trace")]
        dsp1_trace: Option<PathBuf>,
        /// Cap the DSP-1 trace at this many events (default 200 000).
        #[arg(long = "dsp1-trace-max", default_value_t = 200_000)]
        dsp1_trace_max: usize,
        /// Restrict `--dsp1-trace` to the CPU-side DR/SR transactions,
        /// dropping microcode execution. The stock firmware idles in an
        /// RQM wait loop, so a full trace is almost entirely idle spin
        /// and the cap is exhausted before the interesting command
        /// lands — use this to read the command handshake itself.
        #[arg(long = "dsp1-trace-ports")]
        dsp1_trace_ports: bool,
        /// Group the DSP-1 port trace into command transactions, as CSV
        /// (`seq,cmd,name,pc,in_words,out_words,expected_in,expected_out,
        /// confidence,status,in,out`). One row per command: the byte, the
        /// input words it consumed, the output words it produced.
        ///
        /// Transaction boundaries come from the protocol (an 8-bit `DRC`
        /// write opens a command), never from the word-count table — so a
        /// stale table entry surfaces as `status=mismatch` on that one row
        /// instead of silently mis-grouping the rest. `confidence` says how
        /// far the expected counts can be trusted; open-ended operations
        /// (Raster, ROM dump) report their observed length and assert
        /// nothing. Implies `--dsp1-trace-ports`.
        #[arg(long = "dsp1-trace-commands")]
        dsp1_trace_commands: Option<PathBuf>,
        /// Optional FULL SPC700 instruction trace: a per-opcode register
        /// snapshot written as CSV
        /// (`seq,pc,a,x,y,sp,psw,spc_cycle,t2_int,t2_out`). Diff this PC
        /// stream against a Mesen2 SPC700 trace to localise audio-driver
        /// (Akao CPU↔SPC handshake) divergences (e.g. SMRPG/CT).
        #[arg(long = "spc-trace")]
        spc_trace: Option<PathBuf>,
        /// Cap the SPC700 instruction trace at this many events (default
        /// 200 000).
        #[arg(long = "spc-trace-max", default_value_t = 200_000)]
        spc_trace_max: usize,
        /// Optional CPU instruction trace. When set, captures a
        /// per-instruction register snapshot (PC, A, X, Y, SP, P, DB,
        /// DP, e) into the given CSV file. Capture starts at instr
        /// count `--cpu-trace-from` (default 0) and stops after
        /// `--cpu-trace-max` events (default 100 000). Memory cost is
        /// ≈ 40 bytes × max-events.
        #[arg(long = "cpu-trace")]
        cpu_trace: Option<PathBuf>,
        /// Instruction count at which to begin populating
        /// `--cpu-trace`. Default 0 (= capture from the very first
        /// step). Set to a value near the scene you want to debug to
        /// keep the buffer small.
        #[arg(long = "cpu-trace-from", default_value_t = 0)]
        cpu_trace_from: u64,
        /// Max number of trace events to capture (hard cap on log
        /// size). Default 100 000 ≈ 4 MB CSV.
        #[arg(long = "cpu-trace-max", default_value_t = 100_000)]
        cpu_trace_max: usize,
        /// Optional memory access trace. When set, captures every
        /// CPU bus read/write into a CSV at PATH, columns
        /// `mclk_total,frame_ntsc,pc,addr,kind,value,line,hclock,blank,force_blank,origin,symbol`
        /// (`line` / `hclock` = the beam position, `blank` = V-blank,
        /// `force_blank` = INIDISP `$2100` bit 7 at the access; a VRAM write
        /// is safe iff `blank||force_blank`; `origin` = `cpu`, `dma<n>` or
        /// `hdma<n>`; `symbol` = the nearest label at or below the PC, empty
        /// without a `.sym`). Default: all
        /// banks. Combine with `--mem-trace-bank 7E` to focus on
        /// WRAM and skip ROM fetches. Gated by `--mem-trace-from`
        /// and `--mem-trace-max` analogous to `--cpu-trace-*`.
        #[arg(long = "mem-trace")]
        mem_trace: Option<PathBuf>,
        #[arg(long = "mem-trace-from", default_value_t = 0)]
        mem_trace_from: u64,
        #[arg(long = "mem-trace-max", default_value_t = 100_000)]
        mem_trace_max: usize,
        /// Hex bank to filter the memory trace on (e.g. `7E` for
        /// WRAM main page). Omit to capture every access.
        #[arg(long = "mem-trace-bank")]
        mem_trace_bank: Option<String>,
        /// Hex offset range `LO:HI` (inclusive) to filter the memory
        /// trace on, e.g. `2100:21FF` to capture only PPU/CPU MMIO
        /// across all banks without the bank filter's code-fetch flood.
        /// Composes with `--mem-trace-bank` (both must match).
        #[arg(long = "mem-trace-addr")]
        mem_trace_addr: Option<String>,
        /// The "who wrote this register" hunt: record only
        /// WRITES to these hex offsets (any bank), e.g. `2121,2122,420C`.
        /// Each row's `origin` column says who — `cpu`, `dma<n>` or
        /// `hdma<n>` — with the frame / line / PC. The interrupt markers
        /// stay in the CSV to place the writes in time: `kind` `N` (NMI,
        /// at `$4210`) and `I` (IRQ, at `$4211`) — filter on `kind` `W` to
        /// count writes. Composes with `--mem-trace-bank`; needs
        /// `--mem-trace <PATH>`.
        #[arg(long = "trace-writes", requires = "mem_trace")]
        trace_writes: Option<String>,
        /// Optional DMA→VRAM transfer-time trace. Captures every byte an
        /// MDMA writes to `$2118/$2119` as CSV
        /// (`seq,frame,line,blank,force_blank,src,vram_word,reg,value`) —
        /// `blank` = V-blank period, `force_blank` = INIDISP (`$2100`) bit 7
        /// at the write (a write is safe iff `blank||force_blank`), `src` the
        /// 24-bit A-bus source, `vram_word` the VMADD word the byte lands at,
        /// `reg` $18/$19. The byte is captured AS READ during the transfer, so
        /// a coprocessor (Super FX) overwriting its source buffer afterwards
        /// can't confound the source→VRAM comparison. Gated by
        /// `--dma-trace-from`/`--dma-trace-max`.
        #[arg(long = "dma-trace")]
        dma_trace: Option<PathBuf>,
        /// Instruction count at which to begin the DMA→VRAM trace.
        #[arg(long = "dma-trace-from", default_value_t = 0)]
        dma_trace_from: u64,
        /// Max DMA→VRAM trace events (default 500 000).
        #[arg(long = "dma-trace-max", default_value_t = 500_000)]
        dma_trace_max: usize,
    },
    /// Capture a sequence of EXACTLY-consecutive PPU frames as PNGs in
    /// one run, via the same `luna-api` render path the GUI uses. Use
    /// this to diagnose *temporal* artefacts (flicker / double-buffer
    /// page-flip desync) that a single `state --screenshot` cannot show
    /// — it samples one frame, so a frame-to-frame "blink" is invisible
    /// to it. Each frame's PNG is tagged with its frame number and the
    /// INIDISP forced-blank flag, so you can see exactly what the GUI
    /// would (and would not) display.
    Frames {
        /// Path to the .sfc / .smc ROM file.
        rom: PathBuf,
        /// Warm-up CPU instructions to execute before capturing begins.
        #[arg(short = 'n', long, default_value_t = 1000)]
        steps: u64,
        /// Start the capture at PPU frame N instead of after the `-n`
        /// warm-up instructions (which are then ignored) — the first PNG
        /// is frame N. Frame-indexed like `state --until-frame`, so the
        /// sequence is stable across codegen changes.
        #[arg(long = "from-frame")]
        from_frame: Option<u64>,
        /// Number of consecutive frames to capture.
        #[arg(short = 'c', long = "count", default_value_t = 8)]
        count: u64,
        /// Output directory for the PNG sequence (created if absent).
        #[arg(long = "out-dir", default_value = "/tmp/luna_frames")]
        out_dir: PathBuf,
        #[arg(
            long = "force-mapper",
            help = mapper_help(
                "Force a cartridge mapper, bypassing header auto-detection."
            )
        )]
        force_mapper: Option<String>,
        /// Force the video standard (ntsc, pal), overriding the cartridge
        /// header's country byte. Changes the scanline count (262/312) and
        /// frame rate — required to reproduce the golden harness, which runs
        /// the `PeterLemon` corpus as PAL to match krom's reference captures.
        #[arg(long = "force-region")]
        force_region: Option<String>,
        /// What RAM holds before the ROM boots: `zero`
        /// (default), `ones`, `random` (a seed is derived and printed) or
        /// `random=<seed>` (decimal or 0x hex — replays an exact machine).
        /// Fills WRAM, VRAM, CGRAM, OAM, APU RAM and the cartridge RAM no
        /// battery keeps (Game Pak RAM, BW-RAM, I-RAM); a boot bug that only
        /// shows on real hardware's garbage RAM shows here too.
        #[arg(long = "power-on")]
        power_on: Option<String>,
        /// Scripted joypad-1 input, same `frame:hex` format as
        /// `state --input`, applied during the warm-up so the capture
        /// can land in gameplay rather than at a title screen.
        #[arg(long)]
        input: Option<String>,
    },
    /// Record a run as a small video, a text timeline and contact
    /// sheets: `<OUT>.mp4` (H.264 + AAC, the picture at twice its size
    /// with a strip under it naming the frame, the time and the buttons
    /// held), `<OUT>.md` (when the picture moves, holds or goes off, when
    /// the pad changes, the sound second by second) and `<OUT>-1.png` …
    /// (one labelled picture per second). The video is for eyes and for
    /// the models that take one; the text and the sheets are for the
    /// ones that do not. The video needs `ffmpeg` on the machine;
    /// `--no-video` writes the rest without it. Exit 0 = written, 1 =
    /// the run or the encoder failed, 2 = usage error.
    Record {
        /// Path to the .sfc / .smc ROM file.
        rom: PathBuf,
        /// Base path of the files written: `--out /tmp/demo` gives
        /// `/tmp/demo.mp4`, `/tmp/demo.md`, `/tmp/demo-1.png` … (a
        /// trailing `.mp4` is dropped).
        #[arg(short = 'o', long, required_unless_present = "raw")]
        out: Option<PathBuf>,
        /// Write the bare picture instead of the video: every frame as
        /// raw RGB (3 bytes a dot), 512 dots wide, rows as the screen
        /// draws them, to this file or to stdout (`-`). No strip, no
        /// timeline, no sheets, no `ffmpeg`. The size and the rate are
        /// said on stderr as one JSON line before the first frame, the
        /// sound rate in a second one at the end.
        #[arg(long, value_name = "FILE|-", conflicts_with_all = ["no_video", "sheet_every"])]
        raw: Option<PathBuf>,
        /// With `--raw`: where the sound goes, 16-bit stereo little-endian
        /// PCM (default: `<OUT>.pcm` when `--out` is given, else none).
        #[arg(long = "raw-audio", requires = "raw")]
        raw_audio: Option<PathBuf>,
        /// First PPU frame recorded, frame-indexed like
        /// `state --until-frame`.
        #[arg(long = "from-frame", default_value_t = 1)]
        from_frame: u64,
        /// Number of consecutive frames recorded (600 is ten seconds of
        /// NTSC).
        #[arg(short = 'c', long = "count", default_value_t = 600)]
        count: u64,
        /// Frames between two pictures of the contact sheets. Default:
        /// one per second (60 on NTSC, 50 on PAL).
        #[arg(long = "sheet-every")]
        sheet_every: Option<u64>,
        /// Bitrate the picture is held to, in kbit/s: what bounds the
        /// size of the file (at 500, a minute weighs 3 to 5 MB with its
        /// sound; a busy scene is soft at that rate and sharp at 1000).
        #[arg(long = "video-kbps", default_value_t = record::DEFAULT_VIDEO_KBPS)]
        video_kbps: u32,
        /// The `ffmpeg` to run.
        #[arg(long, default_value = "ffmpeg")]
        ffmpeg: String,
        /// Write the timeline and the contact sheets only: no video, and
        /// no `ffmpeg` needed.
        #[arg(long = "no-video")]
        no_video: bool,
        #[arg(
            long = "force-mapper",
            help = mapper_help(
                "Force a cartridge mapper, bypassing header auto-detection."
            )
        )]
        force_mapper: Option<String>,
        /// Force the video standard (ntsc, pal), overriding the cartridge
        /// header's country byte.
        #[arg(long = "force-region")]
        force_region: Option<String>,
        /// What RAM holds before the ROM boots: `zero` (default), `ones`,
        /// `random` (a seed is derived and printed) or `random=<seed>`.
        #[arg(long = "power-on")]
        power_on: Option<String>,
        /// Scripted joypad-1 input, same `frame:hex` format as
        /// `state --input`; an event before `--from-frame` is applied
        /// on its frame during the warm-up.
        #[arg(long)]
        input: Option<String>,
        /// Scripted joypad-2 input (`state --input2` grammar).
        #[arg(long)]
        input2: Option<String>,
        /// Index the input scripts by arrivals on this routine instead of
        /// by frame (`state --input-at`; `N+K:` = K frames after arrival N).
        #[arg(long = "input-at")]
        input_at: Option<String>,
        /// Write every `--poke` into memory when execution reaches this
        /// routine, at its `--poke-hit`-th arrival counted from power-on
        /// (`state --poke-at`): record a scene the game only reaches
        /// through a menu. Repeatable: each `--poke-at` takes the
        /// `--poke-hit` and the `--poke`s that follow it.
        #[arg(long = "poke-at", requires = "poke")]
        poke_at: Vec<String>,
        /// With `--poke-at`: the arrival the bytes are written at
        /// (default 1, the first). One per `--poke-at`.
        #[arg(
            long = "poke-hit",
            requires = "poke_at",
            value_parser = clap::value_parser!(u64).range(1..)
        )]
        poke_hit: Vec<u64>,
        /// Bytes to write at the `--poke-at` before it: `NAME=HEX` or
        /// `BANK:OFFSET=HEX`, hex bytes in memory order. WRAM only (`$7E`/`$7F` or
        /// the low-RAM mirror): any other address is refused, exit 2. Repeatable.
        #[arg(long = "poke", requires = "poke_at")]
        poke: Vec<String>,
        /// Force an NMI just BEFORE the instruction at this routine
        /// (`SPEC` or `SPEC:N`: a `.sym` label, `label+N`, or `BANK:OFFSET`;
        /// `N` = the arrival, default 1; with a bare `BANK:OFFSET` write
        /// `BANK:OFFSET:N`). A synthetic extra edge, not hardware: the real
        /// `VBlank` NMI still comes, so a frame can see two. Not injected, with
        /// the reason, when `NMITIMEN.7` is clear. Never reached: an error.
        /// Repeatable; sweep a race by running once per `N`.
        #[arg(long = "inject-nmi-at", value_name = "SPEC[:N]")]
        inject_nmi_at: Vec<String>,
        /// Force an IRQ just BEFORE the instruction at this routine (same
        /// `SPEC[:N]` as `--inject-nmi-at`). A single edge, `$4211` untouched.
        /// Not injected, with the reason, while the I flag is set.
        #[arg(long = "inject-irq-at", value_name = "SPEC[:N]")]
        inject_irq_at: Vec<String>,
        /// Symbol file naming the routines and variables of `--poke-at`,
        /// `--poke` and `--input-at`. Default: the `.sym` beside the ROM.
        #[arg(long)]
        sym: Option<PathBuf>,
    },
    /// Compare two ROMs frame by frame: run both in one
    /// process, hash the displayed frame at every PPU frame, and print
    /// MATCH / DIFF for each requested frame — MATCH when A's frame `F`
    /// equals B's frame at some `F ± tolerance` (the boot-length offset a
    /// codegen change can introduce). The "compare at equal frame"
    /// protocol that validates a compiler / library change. Exit 0 = all
    /// match, 1 = any DIFF, 2 = usage error.
    ///
    /// With `--audio`, the two ROMs' sound is compared instead: both run
    /// to `--until-frame`, the output is cut into windows and each
    /// window's RMS level compared. MATCH when every window is within
    /// `--tolerance-pct` — the comparison that survives the same sound
    /// arriving a few samples earlier or later, which an audio hash does
    /// not.
    ///
    /// With `--sequence`, time is ignored: every frame of `--from`..`--to`
    /// is hashed, each run of identical frames counts as one picture, and
    /// the longest run of pictures both ROMs show in the same order is
    /// measured. SAME-SEQUENCE when it reaches `--min-common` — the same
    /// animation at another cadence, or after a boot of another length.
    Diff {
        /// The reference build.
        rom_a: PathBuf,
        /// The build under test.
        rom_b: PathBuf,
        /// PPU frames to compare, comma-separated (e.g. `200,400`).
        #[arg(
            long,
            value_delimiter = ',',
            required_unless_present_any = ["audio", "sequence"],
            conflicts_with_all = ["audio", "sequence"]
        )]
        frames: Vec<u64>,
        /// Accept a match up to this many frames away (`b = a ± n`).
        #[arg(long, default_value_t = 0, conflicts_with_all = ["audio", "sequence"])]
        tolerance: u64,
        /// Compare the sequence of pictures over a range of frames instead
        /// of the frames one by one.
        #[arg(long, requires = "to", conflicts_with = "audio")]
        sequence: bool,
        /// `--sequence`: first PPU frame of the range [default: 1].
        #[arg(long)]
        from: Option<u64>,
        /// `--sequence`: last PPU frame of the range.
        #[arg(long)]
        to: Option<u64>,
        /// `--sequence`: SAME-SEQUENCE when the longest common run holds
        /// at least this many pictures.
        #[arg(long = "min-common", conflicts_with = "min_common_pct")]
        min_common: Option<usize>,
        /// `--sequence`: SAME-SEQUENCE when the longest common run holds at
        /// least this percentage of the pictures of the ROM that shows
        /// fewer of them [default: 90].
        #[arg(long = "min-common-pct")]
        min_common_pct: Option<f64>,
        /// Compare the audio output instead of the displayed frames.
        #[arg(long, requires = "until_frame")]
        audio: bool,
        /// `--audio`: run both ROMs to this PPU frame.
        #[arg(long = "until-frame")]
        until_frame: Option<u64>,
        /// `--audio`: window length, in milliseconds of output
        /// [default: 500].
        #[arg(long = "window-ms")]
        window_ms: Option<u64>,
        /// `--audio`: largest RMS difference a window may show, in percent
        /// of the louder of the two [default: 2].
        #[arg(long = "tolerance-pct")]
        tolerance_pct: Option<f64>,
        /// `--audio`: compare each window with the stretch of the other
        /// ROM's output that fits it best within `--max-shift` samples,
        /// and print the shift kept — for the same sounds, each a few
        /// samples earlier or later.
        #[arg(long = "align-onset")]
        align_onset: bool,
        /// `--align-onset`: how far a window may be moved, in samples. A
        /// frame is 534 [default: 64].
        #[arg(long = "max-shift")]
        max_shift: Option<usize>,
        /// `--audio`: sample level counted as silence (0-32767). It is the
        /// threshold of the reported onset, and the floor a window's
        /// difference is measured against [default: 64].
        #[arg(long)]
        silence: Option<u16>,
        /// Scripted joypad-1 input applied to BOTH machines (`state --input`
        /// grammar).
        #[arg(long)]
        input: Option<String>,
        /// Write `frame_<F>_a.png` / `frame_<F>_b.png` here for every DIFF
        /// frame.
        #[arg(long = "screenshot-dir", conflicts_with_all = ["audio", "sequence"])]
        screenshot_dir: Option<PathBuf>,
        /// Also write a JSON report (`-` = stdout after the text lines).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Hash the frame with INIDISP forced-blank bypassed (as `run
        /// --force-display`).
        #[arg(long, conflicts_with = "audio")]
        force_display: bool,
        /// Hash the native 512×448 frame.
        #[arg(long = "native-res", conflicts_with = "audio")]
        native_res: bool,
        #[arg(
            long = "force-mapper",
            help = mapper_help(
                "Force a cartridge mapper for both ROMs."
            )
        )]
        force_mapper: Option<String>,
        /// Force the video standard for both ROMs (ntsc, pal).
        #[arg(long = "force-region")]
        force_region: Option<String>,
        /// Power-on RAM state for both machines (`zero`, `ones`,
        /// `random[=<seed>]`).
        #[arg(long = "power-on")]
        power_on: Option<String>,
    },
    /// Real master cycles per symbol: every step credits its
    /// cycles — bus + internal cycles plus the DMA / HDMA / refresh
    /// stalls charged during it — to the instruction's address; the
    /// report folds those onto the nearest `.sym` label (or a 256-byte
    /// page without one), heaviest first. Replaces static instruction
    /// weights with what the machine paid.
    Profile {
        /// Path to the .sfc / .smc ROM file.
        rom: PathBuf,
        /// CPU instructions to profile (after `--from-frame`).
        #[arg(short = 'n', long, default_value_t = 3_000_000)]
        steps: u64,
        /// Profile until PPU frame N instead of the `-n` count.
        #[arg(long = "until-frame")]
        until_frame: Option<u64>,
        /// Start profiling at PPU frame N (warm-up before it is not
        /// counted) — e.g. skip the boot to profile the game loop.
        #[arg(long = "from-frame", default_value_t = 0)]
        from_frame: u64,
        /// Scripted joypad-1 input (`state --input` grammar).
        #[arg(long)]
        input: Option<String>,
        /// Scripted joypad-2 input (`state --input2` grammar).
        #[arg(long)]
        input2: Option<String>,
        /// Multitap pads B, C, D — players 3, 4, 5 (`state --input3`).
        #[arg(long)]
        input3: Option<String>,
        /// Player 4 (multitap pad C) — see `--input3`.
        #[arg(long)]
        input4: Option<String>,
        /// Player 5 (multitap pad D) — see `--input3`.
        #[arg(long)]
        input5: Option<String>,
        /// Controller port-1 device: `pad` (default), `mouse`, `superscope`,
        /// `multitap`, or `none` for an unplugged port (its data lines read
        /// 0 for ever, where a pad's idle high — auto-read cannot tell them
        /// apart, only a manual read past bit 15 can).
        #[arg(long, default_value = "pad")]
        port1: String,
        /// Controller port-2 device: `pad` (default), `mouse`, `superscope`,
        /// `multitap`, or `none` for an unplugged port — see `--port1`.
        #[arg(long, default_value = "pad")]
        port2: String,
        /// Scripted SNES Mouse motion (`state --mouse` grammar), applied to
        /// whichever port is set to `mouse`.
        #[arg(long)]
        mouse: Option<String>,
        /// Scripted Super Scope aim (`state --superscope` grammar), applied
        /// to whichever port is set to `superscope`.
        #[arg(long)]
        superscope: Option<String>,
        /// WLA-DX `.sym` to fold PCs onto (overrides the `<rom>.sym`
        /// auto-detection).
        #[arg(long)]
        sym: Option<PathBuf>,
        /// Rows to print (the JSON report always has them all).
        #[arg(long, default_value_t = 25)]
        top: usize,
        /// Write the full report as JSON (`-` = stdout after the table).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Write the set of executed 24-bit PCs (sorted, deduplicated,
        /// little-endian `u32` each) to this file — the input a code-coverage
        /// tool folds onto symbols and source lines. Whole 24-bit space:
        /// `HiROM` `$C0-$FF`, `FastROM` mirrors and WRAM-resident code included.
        #[arg(long = "pc-set")]
        pc_set: Option<PathBuf>,
        /// Gate: `SYMBOL=MCLK` — the symbol's worst completed frame must
        /// not exceed MCLK master cycles, else exit 1 (repeatable; an
        /// unknown symbol is a usage error, exit 2). The VBlank-budget
        /// check for CI: `--budget NmiHandler=6000`.
        #[arg(long = "budget")]
        budget: Vec<String>,
        /// Gate: the stack must never reach below this address, else exit 1
        /// — the RAM-budget check a link-time guess cannot make
        /// (`--stack-floor 0x1C60`). Accepts `0x`- or `$`-hex, or decimal. The
        /// figure is reported either way, with the routine that went
        /// deepest when a `.sym` is loaded.
        #[arg(long = "stack-floor", value_parser = parse_u16_auto)]
        stack_floor: Option<u16>,
        /// Write the set of executed **GSU** PCs (same encoding as
        /// `--pc-set`): a separate file, because a GSU PC and a 65816 PC
        /// can be the same number and mean different code — merging them
        /// would mis-attribute coverage. Lets a coverage tool count `.sfx`.
        #[arg(long = "gsu-pc-set")]
        gsu_pc_set: Option<PathBuf>,
        /// Index the input scripts by arrivals on this routine instead of
        /// by frame (`state --input-at`): the same script then drives two
        /// builds of a game through the same ticks, whatever their speed
        /// (`N+K:` = K frames after arrival N).
        #[arg(long = "input-at")]
        input_at: Option<String>,
        /// Write every `--poke` into memory when execution reaches this
        /// routine, at its `--poke-hit`-th arrival counted from power-on,
        /// just before its first instruction (`state --poke-at`): profile
        /// a scene the game only reaches through a menu. Repeatable: each
        /// `--poke-at` takes the `--poke-hit` and the `--poke`s that
        /// follow it. Example: `--poke-at main --poke skip_menu=01`.
        #[arg(long = "poke-at", requires = "poke")]
        poke_at: Vec<String>,
        /// With `--poke-at`: the arrival the bytes are written at
        /// (default 1, the first). One per `--poke-at`.
        #[arg(
            long = "poke-hit",
            requires = "poke_at",
            value_parser = clap::value_parser!(u64).range(1..)
        )]
        poke_hit: Vec<u64>,
        /// Bytes to write at the `--poke-at` before it: `NAME=HEX` or
        /// `BANK:OFFSET=HEX`, hex bytes in memory order. WRAM only (`$7E`/`$7F` or
        /// the low-RAM mirror): any other address is refused, exit 2. Repeatable.
        #[arg(long = "poke", requires = "poke_at")]
        poke: Vec<String>,
        /// Force an NMI just BEFORE the instruction at this routine
        /// (`SPEC` or `SPEC:N`: a `.sym` label, `label+N`, or `BANK:OFFSET`;
        /// `N` = the arrival, default 1; with a bare `BANK:OFFSET` write
        /// `BANK:OFFSET:N`). A synthetic extra edge, not hardware: the real
        /// `VBlank` NMI still comes, so a frame can see two. Not injected, with
        /// the reason, when `NMITIMEN.7` is clear. Never reached: an error.
        /// Repeatable; sweep a race by running once per `N`.
        #[arg(long = "inject-nmi-at", value_name = "SPEC[:N]")]
        inject_nmi_at: Vec<String>,
        /// Force an IRQ just BEFORE the instruction at this routine (same
        /// `SPEC[:N]` as `--inject-nmi-at`). A single edge, `$4211` untouched.
        /// Not injected, with the reason, while the I flag is set.
        #[arg(long = "inject-irq-at", value_name = "SPEC[:N]")]
        inject_irq_at: Vec<String>,
        /// End the profile when execution reaches this routine (a `.sym`
        /// label, `label+N`, or `BANK:OFFSET` in hex), just before its
        /// first instruction: a window of N game ticks rather than N
        /// frames, which stays the same work when the code gets faster.
        /// Bounded by `--until-frame` when given (else 36000 frames; `-n`
        /// does not apply); not reaching it is an error, exit 1. Example:
        /// `--from-frame 60 --until-pc tickEnd --hit 340`.
        #[arg(long = "until-pc")]
        until_pc: Option<String>,
        /// With `--until-pc`: which arrival, counted from power-on
        /// [default: 1].
        #[arg(long)]
        hit: Option<u64>,
        /// Write the window frame by frame as CSV
        /// (`frame,active_mclk,idle_mclk,cpu_mclk,dma_mclk,hdma_mclk,refresh_mclk,total_mclk,nmi,lag,refresh_in_wai_mclk`):
        /// `active` is what the program used (CPU + the DMA it started),
        /// `idle` the time parked in `WAI`, `refresh_in_wai` the DRAM
        /// refresh that fell while parked (idle + it = the time parked), `lag` = full frame: the NMI
        /// found the CPU still executing (it is NOT the duration of a game
        /// tick: a two-frame tick lags every other frame by design; see
        /// `luna ticks --intervals`). The same rows are `frame_series` in
        /// `--out`. Finds WHICH frame overran, in one run.
        #[arg(long = "frames-out")]
        frames_out: Option<PathBuf>,
        /// Print the per-symbol table of the N heaviest frames (by
        /// `active_mclk`), and put them in `--out` as `worst_frames` —
        /// what was running in the frame that overran.
        #[arg(long = "worst", default_value_t = 0)]
        worst: usize,
        /// Gate: no completed frame may use more than N active master
        /// cycles, else exit 1.
        #[arg(long = "max-frame-mclk")]
        max_frame_mclk: Option<u64>,
        /// Gate: at most N lag frames in the window, else exit 1. A lag
        /// frame is a FULL frame: its NMI came while the CPU was executing
        /// rather than parked in `WAI`. It does not measure how long a
        /// game tick lasts (`luna ticks --intervals` does).
        #[arg(long = "max-lag-frames")]
        max_lag_frames: Option<u64>,
        /// Gate: at most N lag frames (full frames, not tick durations) IN A
        /// ROW, else exit 1. A game whose
        /// tick takes two frames lags every other frame by design:
        /// `--max-lag-run 1` passes it and fails the tick that spills
        /// into a third.
        #[arg(long = "max-lag-run")]
        max_lag_run: Option<u64>,
        /// Leave the picture uncomputed: the same cycles and the same
        /// report, in about half the time. A profile never reads the
        /// screen.
        #[arg(long = "no-render")]
        no_render: bool,
        #[arg(long = "force-mapper", help = mapper_help("Force a cartridge mapper."))]
        force_mapper: Option<String>,
        /// Force the video standard (ntsc, pal).
        #[arg(long = "force-region")]
        force_region: Option<String>,
        /// Power-on RAM state (`zero`, `ones`, `random[=<seed>]`).
        #[arg(long = "power-on")]
        power_on: Option<String>,
    },
    /// Record named memory zones at every tick of a game, as JSONL in the
    /// `tick-record` format (version 1): a header line, one line per tick,
    /// and an end line a complete record always has. A tick is an arrival
    /// on a routine the spec names, read just before its first
    /// instruction, so two runs line up tick by tick whatever their speed
    /// — two builds of a game, or a port and the program it reproduces,
    /// recorded by another emulator in the same format. The zones are raw
    /// bytes in memory order; the header gives the byte order. Exit 0 =
    /// the record is complete, 1 = the run fell short of it (the end line
    /// says why), 2 = the spec was refused and nothing ran.
    ///
    /// `--compare A B` compares two records instead (no ROM, no spec) and
    /// reports the first tick where a zone differs: exit 0 = identical,
    /// 1 = they diverge, 2 = they cannot be compared.
    Ticks {
        /// Path to the .sfc / .smc ROM file.
        #[arg(required_unless_present_any = ["schema", "compare", "intervals"])]
        rom: Option<PathBuf>,
        /// The spec (TOML): the tick routine, the zones, and optionally a
        /// start point, a limit, an input script, pokes and pictures. See
        /// the guide for every key.
        #[arg(long, required_unless_present_any = ["schema", "compare", "intervals"])]
        spec: Option<PathBuf>,
        /// Compare two records (JSONL files, `-` for one of them on stdin)
        /// and report the first tick where a zone differs. Pairs ticks by
        /// `t`; the clock fields are never compared. Exit 0 = identical,
        /// 1 = they diverge, 2 = they cannot be compared.
        #[arg(
            long,
            num_args = 2,
            value_names = ["A", "B"],
            conflicts_with_all = ["rom", "spec", "out", "shots_dir", "audio_out", "schema", "sym", "force_mapper", "force_region", "power_on", "intervals"]
        )]
        compare: Option<Vec<PathBuf>>,
        /// The duration of each tick of a record already written (by luna
        /// or by any program that writes the format; `-` for stdin): from
        /// one arrival on the tick routine to the next, in frames and
        /// milliseconds, with the longest tick. This is NOT `luna profile`'s
        /// lag (a frame whose NMI found the CPU executing, which a
        /// two-frame tick has every other frame by design). A luna record
        /// converts by its header; any other `clock.cycles` unit needs
        /// `--frame-cycles`. Exit 0 = measured, 2 = cannot be measured.
        #[arg(
            long,
            value_name = "RECORD",
            conflicts_with_all = ["rom", "spec", "out", "shots_dir", "audio_out", "schema", "sym", "force_mapper", "force_region", "power_on", "compare", "zone"]
        )]
        intervals: Option<PathBuf>,
        /// With `--intervals`: cycles of one frame in the record's
        /// `clock.cycles` unit. Required unless the record is luna's
        /// (`snes_master` at the NTSC or PAL rate, from which it is known).
        #[arg(long = "frame-cycles", requires = "intervals")]
        frame_cycles: Option<u64>,
        /// With `--intervals`: cycles per second of that unit, for the
        /// milliseconds (default: the header's rate for a luna record;
        /// otherwise no milliseconds).
        #[arg(long = "cycle-hz", requires = "intervals")]
        cycle_hz: Option<u64>,
        /// With `--intervals`: list the ticks lasting more than N frames
        /// (fractional: `2.5` lists the ticks that spilled into a third).
        #[arg(long, requires = "intervals")]
        over: Option<f64>,
        /// With `--compare`: write every differing zone of every tick as CSV
        /// (`t,zone,first_offset,a,b,differing_bytes`) to this file, `-` for
        /// stdout. With `--intervals`: one row per tick,
        /// `t,frame_delta,cycles,frames,ms,over`.
        #[arg(long)]
        csv: Option<PathBuf>,
        /// With `--compare`: compare only this zone (repeatable). Without
        /// it, both records must name the same zones.
        #[arg(long = "zone", requires = "compare")]
        zone: Vec<String>,
        /// Where the record goes; `-` is stdout.
        #[arg(long, default_value = "-")]
        out: PathBuf,
        /// Folder of the `[shots]` pictures (default: `<OUT>.shots`).
        #[arg(long = "shots-dir")]
        shots_dir: Option<PathBuf>,
        /// A 16-bit stereo WAV of the sound of the `every_frame` pictures:
        /// the same frames, counted from the same anchor tick, not from
        /// power-on. Needs `[shots] every_frame = true`.
        #[arg(long = "audio-out")]
        audio_out: Option<PathBuf>,
        /// Write the machine state (the `.luna` blob of `luna state
        /// --load-state` and the GUI slots) at the Nth tick, at the point
        /// of its line: just before the tick routine's first instruction.
        /// The record is byte for byte the same with or without it. Resume
        /// it with `--load-state FILE --first-tick N`. Beside the state it
        /// writes `FILE.arrivals`: how many times each routine the spec names
        /// was entered since power-on, which a state does not carry and a
        /// resumed record needs for `on` pokes, `until.hit`, inputs clocked
        /// by `at`, `tick.if` and `start`.
        #[arg(long = "save-state-at", num_args = 2, value_names = ["N", "FILE"])]
        save_state_at: Option<Vec<String>>,
        /// Resume the record from a state written by `--save-state-at`: the
        /// first line is that arrival (numbered by `--first-tick`), the
        /// lines after it are those of the whole run. Exit 2 when the state
        /// is another ROM's or another version's, or when the spec depends
        /// on history the state does not carry (the message says which).
        /// Reads `FILE.arrivals` when it exists, which lifts the refusal of
        /// `on` pokes, `until.hit` above 1, an input clocked on another
        /// routine than the tick's, `tick.if` and `start`.
        #[arg(long = "load-state", value_name = "FILE")]
        load_state: Option<PathBuf>,
        /// With `--load-state`: the number of the arrival the state stands
        /// at (the `N` it was saved with; default: the one in `FILE.arrivals`,
        /// else 1).
        #[arg(long = "first-tick", value_name = "N", requires = "load_state")]
        first_tick: Option<u64>,
        /// Print the JSON Schema of the three kinds of line and exit — no
        /// ROM needed.
        #[arg(long)]
        schema: bool,
        /// WLA-DX `.sym` file (default: `<ROM>.sym` when it exists).
        #[arg(long)]
        sym: Option<PathBuf>,
        #[arg(long = "force-mapper", help = mapper_help("Force a cartridge mapper."))]
        force_mapper: Option<String>,
        /// Force the video standard (ntsc, pal).
        #[arg(long = "force-region")]
        force_region: Option<String>,
        /// Power-on RAM state (`zero`, `ones`, `random[=<seed>]`).
        #[arg(long = "power-on")]
        power_on: Option<String>,
    },
    /// Emit per-frame (vblank-aligned) WRAM page hashes for a
    /// confound-free cross-emulator differential. Each line is
    /// `<ppu_frame> <h0> <h1> ... <hN>` where each `h` is the FNV-1a
    /// hash of one WRAM page (`--page-size` bytes, default 4 KiB → 32
    /// pages). Because WRAM-at-vblank-N is the SAME game-frame in both
    /// luna and a reference emulator (no input ⟹ game logic advances
    /// once per NMI), the first frame whose page hash differs from the
    /// reference pins the first REAL state divergence — unlike scene-
    /// level windows the boot-frame offset confounds.
    WramTrace {
        /// Path to the .sfc / .smc ROM file.
        rom: PathBuf,
        /// Warm-up CPU instructions before frame-0 of the trace.
        #[arg(short = 'n', long, default_value_t = 0)]
        steps: u64,
        /// Number of consecutive frames to hash.
        #[arg(short = 'c', long = "count", default_value_t = 300)]
        count: u64,
        /// WRAM page size in bytes (power of two dividing 0x20000).
        #[arg(long = "page-size", default_value_t = 0x1000)]
        page_size: usize,
        /// Output path for the hash table (one line per frame).
        #[arg(long = "out", default_value = "/tmp/luna_wram_hashes.txt")]
        out: PathBuf,
        /// Optionally also dump the full 128 KiB WRAM as a raw .bin when the
        /// trace reaches this PPU frame (for byte-level diffing).
        #[arg(long = "dump-frame")]
        dump_frame: Option<u64>,
        /// Output path for the `--dump-frame` raw WRAM snapshot.
        #[arg(long = "dump-out", default_value = "/tmp/luna_wram_frame.bin")]
        dump_out: PathBuf,
        #[arg(long = "force-mapper", help = mapper_help("Force a cartridge mapper."))]
        force_mapper: Option<String>,
        /// Force the video standard (ntsc, pal), overriding the cartridge
        /// header's country byte. Changes the scanline count (262/312) and
        /// frame rate — required to reproduce the golden harness, which runs
        /// the `PeterLemon` corpus as PAL to match krom's reference captures.
        #[arg(long = "force-region")]
        force_region: Option<String>,
        /// Scripted joypad-1 input, same `frame:hex` format as `state --input`.
        #[arg(long)]
        input: Option<String>,
    },
    /// Run every ROM in a directory headless, detect anomalies (crashes,
    /// freezes, dead APU, missing firmware), and write a compatibility
    /// report + one markdown bug file per finding. Stresses the CLI/API
    /// across the whole corpus. Reports stay local (under `--out`).
    Bench {
        /// Directory of ROMs to scan (`.sfc` / `.smc`).
        #[arg(default_value = "tests/roms")]
        dir: PathBuf,
        /// Output directory for the report, screenshots, and bug files.
        #[arg(long, default_value = "tests/roms/bench")]
        out: PathBuf,
        /// Frames to run per ROM.
        #[arg(short = 'f', long, default_value_t = 600)]
        frames: u64,
        /// Override the default Start-pulse input (`frame:hex`, like
        /// `state --input`) applied to clear title screens.
        #[arg(long)]
        input: Option<String>,
        /// Bench up to N ROMs at once (0 = one per CPU). Each ROM gets its
        /// own emulator; the progress lines, the report and the bug files
        /// are the same, in the same order, as a serial run.
        #[arg(long, default_value_t = 1)]
        jobs: usize,
    },
    /// Search the interrupt races of a routine: force an NMI (or an IRQ)
    /// before EACH instruction of `--from`..`--to`, from one snapshot, and
    /// compare the outcome with the run that was not interrupted. Warm up
    /// (`--warm-until-pc` / `--warm-frames`), snapshot, run the baseline to
    /// the end condition (`--until-pc` / `--until-frame`), read the
    /// `--compare` bytes, then for every instruction address of the range
    /// the baseline executed: restore, interrupt there, run to the same
    /// end, compare. A trial is identical, DIFFERS (the bytes are listed),
    /// NOT TAKEN (injection refused: NMITIMEN.7 clear, I flag set; never a
    /// pass) or END NOT REACHED (a hang, a lost wake-up). The injected edge
    /// is synthetic, as for `--inject-nmi-at`. Deterministic: the report is
    /// the same for any `--jobs`. The window must hold no interrupt of its
    /// own (a natural NMI): the baseline counts them and the sweep is
    /// refused unless `--allow-baseline-interrupt` (then NESTED trials).
    ///
    /// Exit 0 = report printed, 1 = with `--fail-on-race`: a race was found
    /// (or every injection was refused), 2 = usage error.
    RaceSweep {
        /// Path to the .sfc / .smc ROM file.
        rom: PathBuf,
        /// Symbol file naming the routines and variables. Default: the
        /// `.sym` beside the ROM.
        #[arg(long)]
        sym: Option<PathBuf>,
        /// First instruction address swept (a `.sym` label, `label+N`, or
        /// `BANK:OFFSET` in hex).
        #[arg(long, value_name = "SPEC")]
        from: String,
        /// Last address swept, inclusive (same forms).
        #[arg(long, value_name = "SPEC")]
        to: String,
        /// Interrupt forced at each address: nmi, irq or both.
        #[arg(long, default_value = "nmi")]
        kind: String,
        /// Inject at this arrival of each address (default 1); an address
        /// the baseline reaches fewer times is not swept.
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u64).range(1..))]
        hit: u64,
        /// Start the sweep at the arrival on this routine (the machine is
        /// snapshotted there). Default: right after reset.
        #[arg(long = "warm-until-pc", value_name = "SPEC")]
        warm_until_pc: Option<String>,
        /// With --warm-until-pc: the arrival (default 1).
        #[arg(long = "warm-hit", default_value_t = 1, value_parser = clap::value_parser!(u64).range(1..))]
        warm_hit: u64,
        /// Start the sweep at this absolute frame number.
        #[arg(long = "warm-frames", value_name = "N")]
        warm_frames: Option<u64>,
        /// End of every run: the arrival on this routine.
        #[arg(long = "until-pc", value_name = "SPEC")]
        until_pc: Option<String>,
        /// With --until-pc: the arrival (default 1, counted from the
        /// snapshot; standing on it counts).
        #[arg(long = "until-hit", default_value_t = 1, value_parser = clap::value_parser!(u64).range(1..))]
        until_hit: u64,
        /// End of every run: this absolute frame number.
        #[arg(long = "until-frame", value_name = "N")]
        until_frame: Option<u64>,
        /// Bytes that must be equal at the end: `SPEC` or `SPEC:COUNT`
        /// (`BANK:OFFSET` in hex, or a symbol; a symbol's count defaults to
        /// its size in the `.sym`; with a bare `BANK:OFFSET` write
        /// `BANK:OFFSET:COUNT`). Repeatable.
        #[arg(long, value_name = "SPEC[:COUNT]")]
        compare: Vec<String>,
        /// Instruction budget of the baseline, and the cap of a trial
        /// (a trial gets 4x the baseline + 100000, within this).
        #[arg(long = "max-steps", default_value_t = 20_000_000)]
        max_steps: u64,
        /// Run although the window takes a real interrupt by itself (a
        /// natural NMI): without it the sweep is refused (exit 2), since
        /// every trial would add a second interrupt the hardware cannot
        /// give. With it, the addresses the baseline runs inside the
        /// handler are NESTED (not run, never a race) and the report
        /// warns that the other trials stack a second interrupt.
        #[arg(long = "allow-baseline-interrupt")]
        allow_baseline_interrupt: bool,
        /// Trials in parallel (0 = one per CPU). Same report for any value.
        #[arg(long, default_value_t = 1)]
        jobs: usize,
        /// Print the report as JSON (schema 1) instead of text.
        #[arg(long)]
        json: bool,
        /// Write the report to this file instead of stdout.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Exit 1 when a race was found (a trial differs or loses its end)
        /// or when every injection was refused.
        #[arg(long = "fail-on-race")]
        fail_on_race: bool,
        #[arg(
            long = "force-mapper",
            help = mapper_help("Force a cartridge mapper, bypassing header auto-detection.")
        )]
        force_mapper: Option<String>,
        /// Force the video standard (ntsc, pal).
        #[arg(long = "force-region")]
        force_region: Option<String>,
        /// What RAM holds before the ROM boots (zero, ones, random, random=<seed>).
        #[arg(long = "power-on")]
        power_on: Option<String>,
    },
    /// Audio fault analyzer: find a gap (a hole in a sound that was playing),
    /// a click (a jump out of the slope of the signal), saturation (clipped
    /// runs) and, with --voices-dir, a voice cut (a voice that falls to
    /// silence with no release decay) in a WAV written by
    /// `luna state --audio-out` (and `--voice-wav-dir`). One line per fault
    /// (kind, frame, time, measured numbers, threshold name), or --json
    /// (schema 1). Frames are nominal: a WAV has no frame marks. It reads the
    /// core's stream, not the host's resampling or pacing.
    ///
    /// Exit 0 = clean, 1 = at least one fault of a --fail-on kind, 2 = usage
    /// or I/O error.
    AudioCheck {
        /// The WAV to analyse (16-bit PCM, mono or stereo).
        wav: PathBuf,
        /// Directory holding voice0.wav .. voice7.wav (`state --voice-wav-dir`):
        /// enables the voice-cut check.
        #[arg(long)]
        voices_dir: Option<PathBuf>,
        /// Video region, which sets the nominal frame length: ntsc (default,
        /// ~533.1 samples at 32040 Hz) or pal (~640.7).
        #[arg(long, default_value = "ntsc")]
        region: String,
        /// Print the report as JSON (schema 1).
        #[arg(long)]
        json: bool,
        /// Comma-separated kinds that fail the exit code (gap, click,
        /// saturation, voice-cut). Default: gap,click,saturation (a voice cut
        /// is listed, but the hardware does the same at the end of an unlooped
        /// BRR sample, so it fails only when asked for).
        #[arg(long)]
        fail_on: Option<String>,
        /// A stretch is silent below this RMS (default 16).
        #[arg(long)]
        gap_floor: Option<f64>,
        /// The sound before a gap must average at least this RMS (default 256).
        #[arg(long)]
        gap_level: Option<f64>,
        /// Frames of sound required before a gap (default 3).
        #[arg(long)]
        gap_before: Option<usize>,
        /// Shortest gap, in frames (default 0.75).
        #[arg(long)]
        gap_min_frames: Option<f64>,
        /// Longest gap, in frames; longer is a pause (default 60).
        #[arg(long)]
        gap_max_frames: Option<f64>,
        /// Gap start: the RMS of the 32 samples before the hole must be this
        /// fraction of the sound's level; a musical rest fades out and
        /// fails it (default 0.35).
        #[arg(long)]
        gap_edge_ratio: Option<f64>,
        /// Click: second difference over the local mean (default 40).
        #[arg(long)]
        click_ratio: Option<f64>,
        /// Click: smallest second difference, absolute (default 4000).
        #[arg(long)]
        click_floor: Option<f64>,
        /// Saturation: consecutive samples at the rails (default 4).
        #[arg(long)]
        sat_run: Option<usize>,
        /// Voice cut: the voice peaked above this (default 2000).
        #[arg(long)]
        voice_level: Option<i32>,
        /// Voice cut: falls to silence in fewer samples than this (default 32).
        #[arg(long)]
        voice_cut_samples: Option<usize>,
        /// Voice cut: a release decay leaves less than this fraction of the
        /// earlier peak in the last samples (default 0.25).
        #[arg(long)]
        voice_decay_ratio: Option<f64>,
    },
    /// Audit a ROM's header for a physical cartridge (repro board / flash):
    /// copier header, checksum, sizes, map byte, vectors, SRAM and chipset,
    /// country, title. One line per finding, `SEVERITY CODE: message`.
    ///
    /// Exit 0 = no Error/Warn (Info allowed), 1 = at least one Error/Warn,
    /// 2 = the file cannot be read.
    CartCheck {
        /// Path to the .sfc / .smc ROM file.
        rom: PathBuf,
        /// Print the findings as JSON instead of text.
        #[arg(long)]
        json: bool,
        /// Refuse any declared save RAM (SRAM size byte or a RAM/battery
        /// chipset): `ERROR SRAM_DECLARED`. For cartridges that save nothing.
        #[arg(long)]
        no_sram: bool,
    },
    /// Hardware strict mode: run a ROM and list what a real console would
    /// have refused or corrupted — a VRAM/OAM/CGRAM write or a PPU memory
    /// read while the picture is drawn (R1-R4), a DMA through the blocked
    /// A-bus zone (R5) or between WRAM and $2180 (R6), a manual joypad read
    /// during the auto-read (R8), or of `$4218-$421F` (R9), a write to `$2100` with bit 7 on the data bus (R10) or to `$2133` over a different bus byte (R11) while the picture is drawn, brightness 0 with the display on over a lit picture for a whole frame (R12, an advisory: a console shows it faintly, luna draws black), a general DMA begun while the picture is drawn with an HDMA channel enabled (R13, an advisory: a model-1 5A22 can crash if it ends right before an HDMA transfer). It also checks, once a frame, the sprite
    /// tiles the picture draws: a tile with pixels that no write ever
    /// filled (S1, its content is the power-on VRAM) or that was uploaded
    /// under another OBSEL layout (S4). The journal only observes: the run
    /// is identical to a plain one. One line per distinct (rule, pc,
    /// address), one per distinct (S1/S4, tile).
    ///
    /// Exit 0 = no fault, 1 = at least one fault, 2 = the ROM cannot be
    /// loaded.
    Strict {
        /// Path to the .sfc / .smc ROM file.
        rom: PathBuf,
        /// Number of PPU frames to run.
        #[arg(long, default_value_t = 600)]
        frames: u64,
        /// Print the report as JSON instead of text.
        #[arg(long)]
        json: bool,
        #[arg(
            long = "force-mapper",
            help = mapper_help("Force a cartridge mapper, bypassing header auto-detection.")
        )]
        force_mapper: Option<String>,
        /// Force the video standard (ntsc, pal).
        #[arg(long = "force-region")]
        force_region: Option<String>,
        /// What RAM holds before the ROM boots (zero, ones, random, random=<seed>).
        #[arg(long = "power-on")]
        power_on: Option<String>,
        /// Scripted joypad-1 input, `frame:hex` as in `state --input`:
        /// play the menus, the match, the GAME OVER under the journal.
        #[arg(long)]
        input: Option<String>,
        /// Scripted joypad-2 input (`state --input2` grammar).
        #[arg(long)]
        input2: Option<String>,
        /// Number the input scripts by arrivals on this routine instead of
        /// by frame (`state --input-at`; `N+K:` = K frames after arrival N).
        #[arg(long = "input-at")]
        input_at: Option<String>,
        /// Write every `--poke` when execution reaches this routine, at its
        /// `--poke-hit`-th arrival (`state --poke-at`). Repeatable. A poke
        /// never reached is an error (exit 2): the scenario was not played.
        #[arg(long = "poke-at", requires = "poke")]
        poke_at: Vec<String>,
        /// With `--poke-at`: the arrival the bytes are written at (default 1).
        #[arg(
            long = "poke-hit",
            requires = "poke_at",
            value_parser = clap::value_parser!(u64).range(1..)
        )]
        poke_hit: Vec<u64>,
        /// Bytes to write at the `--poke-at`: `NAME=HEX` or `BANK:OFFSET=HEX`.
        #[arg(long = "poke", requires = "poke_at")]
        poke: Vec<String>,
        /// Force an NMI just BEFORE the instruction at this routine
        /// (`SPEC` or `SPEC:N`: a `.sym` label, `label+N`, or `BANK:OFFSET`;
        /// `N` = the arrival, default 1; with a bare `BANK:OFFSET` write
        /// `BANK:OFFSET:N`). A synthetic extra edge, not hardware: the real
        /// `VBlank` NMI still comes, so a frame can see two. Not injected, with
        /// the reason, when `NMITIMEN.7` is clear. Never reached: an error.
        /// Repeatable; sweep a race by running once per `N`.
        #[arg(long = "inject-nmi-at", value_name = "SPEC[:N]")]
        inject_nmi_at: Vec<String>,
        /// Force an IRQ just BEFORE the instruction at this routine (same
        /// `SPEC[:N]` as `--inject-nmi-at`). A single edge, `$4211` untouched.
        /// Not injected, with the reason, while the I flag is set.
        #[arg(long = "inject-irq-at", value_name = "SPEC[:N]")]
        inject_irq_at: Vec<String>,
        /// Symbol file naming `--poke-at`, `--poke` and `--input-at`.
        /// Default: the `.sym` beside the ROM.
        #[arg(long)]
        sym: Option<PathBuf>,
    },
    /// Run a ROM until its music driver is playing, then export the APU
    /// state as a `.spc` sound file (SNES-SPC700 Sound File Data v0.30):
    /// SPC700 registers + 64 KB ARAM + DSP registers + IPL ROM, playable
    /// in any SPC player. Step far enough in (and pulse Start via
    /// `--input`) that the music has started before the snapshot.
    SpcDump {
        /// Path to the .sfc / .smc ROM file.
        rom: PathBuf,
        /// CPU instructions to execute before the snapshot.
        #[arg(short = 'n', long, default_value_t = 5_000_000)]
        steps: u64,
        /// Output path for the `.spc`. Defaults to the ROM's name with a
        /// `.spc` extension, in the current directory.
        #[arg(short = 'o', long)]
        out: Option<PathBuf>,
        #[arg(long = "force-mapper", help = mapper_help("Force a cartridge mapper."))]
        force_mapper: Option<String>,
        /// Force the video standard (ntsc, pal), overriding the cartridge
        /// header's country byte. Changes the scanline count (262/312) and
        /// frame rate — required to reproduce the golden harness, which runs
        /// the `PeterLemon` corpus as PAL to match krom's reference captures.
        #[arg(long = "force-region")]
        force_region: Option<String>,
        /// Install a DSP coprocessor firmware (`dsp1b.rom`) then load —
        /// needed for DSP-1 games (Super Mario Kart, Pilotwings).
        #[arg(long = "dsp1-rom")]
        dsp1_rom: Option<PathBuf>,
        /// Scripted joypad-1 input, same `frame:hex` format as
        /// `state --input`, applied before the snapshot so playback can
        /// start past a title screen.
        #[arg(long)]
        input: Option<String>,
    },
    /// Run a ROM to a scene, then dump every graphics asset currently
    /// loaded as PNGs: the VRAM tile sheet, the four BG tilemaps, the
    /// CGRAM palette, the OAM sprite sheet, and the composited screen —
    /// plus raw `vram.bin` / `cgram.bin` and `oam.json`. This captures
    /// the assets *loaded at this instant* (already decompressed by the
    /// game); snapshot several scenes (via `--input` / different `-n`) to
    /// cover a whole game. A static whole-ROM rip is NOT possible — SNES
    /// graphics are game-specific-compressed with no standard layout.
    AssetsDump {
        /// Path to the .sfc / .smc ROM file.
        rom: PathBuf,
        /// CPU instructions to execute before the snapshot.
        #[arg(short = 'n', long, default_value_t = 5_000_000)]
        steps: u64,
        /// Run until PPU frame N (then dump), instead of stopping at the
        /// `-n` instruction count — same as `state --until-frame`. Takes
        /// the assets at the frame a manifest checks, whatever the speed
        /// of the code that got there.
        #[arg(long = "until-frame", conflicts_with = "steps")]
        until_frame: Option<u64>,
        /// Output directory (created if absent).
        #[arg(long = "out", default_value = "/tmp/luna_assets")]
        out: PathBuf,
        /// VRAM tile-sheet bits-per-pixel (2/4/8). Default: auto from the
        /// current BG1 mode.
        #[arg(long)]
        bpp: Option<u8>,
        /// CGRAM sub-palette row for the VRAM tile sheet (2bpp/4bpp).
        #[arg(long, default_value_t = 0)]
        palette: u8,
        #[arg(long = "force-mapper", help = mapper_help("Force a cartridge mapper."))]
        force_mapper: Option<String>,
        /// Force the video standard (ntsc, pal), overriding the cartridge
        /// header's country byte. Changes the scanline count (262/312) and
        /// frame rate — required to reproduce the golden harness, which runs
        /// the `PeterLemon` corpus as PAL to match krom's reference captures.
        #[arg(long = "force-region")]
        force_region: Option<String>,
        /// Install a DSP coprocessor firmware (`dsp1b.rom`) then load.
        #[arg(long = "dsp1-rom")]
        dsp1_rom: Option<PathBuf>,
        /// Scripted joypad-1 input, same `frame:hex` format as
        /// `state --input`, applied before the snapshot.
        #[arg(long)]
        input: Option<String>,
    },
}

/// The values of one option of `luna state` or `luna profile`, each with
/// its place on the command line.
fn indexed<T: Clone + Send + Sync + 'static>(
    matches: &clap::ArgMatches,
    id: &str,
) -> Vec<(usize, T)> {
    let Some((_, sub)) = matches
        .subcommand()
        .filter(|(name, _)| matches!(*name, "state" | "profile" | "record" | "strict"))
    else {
        return Vec::new();
    };
    match (sub.indices_of(id), sub.get_many::<T>(id)) {
        (Some(indices), Some(values)) => indices.zip(values.cloned()).collect(),
        _ => Vec::new(),
    }
}

fn main() -> ExitCode {
    use clap::{CommandFactory, FromArgMatches};
    let matches = Cli::command().get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    // `--poke-at` is repeatable and owns the flags that follow it: only
    // the argument indices say which.
    let poke_groups = match state::PokeGroup::group(
        &indexed::<String>(&matches, "poke_at"),
        &indexed::<u64>(&matches, "poke_hit"),
        &indexed::<String>(&matches, "poke"),
    ) {
        Ok(groups) => groups,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let mut poke_groups = poke_groups;
    for (kind, id) in [
        (luna_api::InterruptKind::Nmi, "inject_nmi_at"),
        (luna_api::InterruptKind::Irq, "inject_irq_at"),
    ] {
        let specs: Vec<String> = indexed::<String>(&matches, id)
            .into_iter()
            .map(|(_, v)| v)
            .collect();
        match state::PokeGroup::injections(kind, &specs) {
            Ok(groups) => poke_groups.extend(groups),
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(2);
            }
        }
    }
    match cli.command {
        Command::Run {
            rom,
            steps,
            until_frame,
            screenshot,
            force_display,
            bg,
            audio_out,
            nocash_out,
            wdm_out,
            print_fbhash,
            native_res,
            force_mapper,
            force_region,
            power_on,
            strict_hw,
        } => run(
            &rom,
            steps,
            until_frame,
            screenshot.as_deref(),
            force_display,
            bg,
            audio_out.as_deref(),
            nocash_out.as_deref(),
            wdm_out.as_deref(),
            print_fbhash,
            native_res,
            force_mapper.as_deref(),
            force_region.as_deref(),
            power_on.as_deref(),
            strict_hw,
        ),
        Command::Test {
            paths,
            update,
            only,
            report,
            jobs,
            render_all,
            no_share,
        } => test_cmd::run_tests(
            &paths,
            update,
            only.as_deref(),
            report.as_deref() == Some("json"),
            jobs,
            render_all,
            !no_share,
        ),
        Command::Mcp {
            rom,
            sym,
            force_mapper,
            force_region,
        } => serve_mcp(
            rom.as_deref(),
            sym.as_deref(),
            force_mapper.as_deref(),
            force_region.as_deref(),
        ),
        Command::State {
            rom,
            schema,
            steps,
            force_mapper,
            force_region,
            power_on,
            dsp1_rom,
            sym,
            load_state,
            save_state,
            dump_vram,
            out,
            screenshot,
            audio_out,
            voice_wav_dir,
            voice_wav_seconds,
            input,
            input2,
            input3,
            input4,
            input5,
            port1,
            port2,
            mouse,
            superscope,
            peek,
            assert,
            assert_aram,
            assert_vram,
            assert_cgram,
            until_frame,
            until_pc,
            hit,
            until_if,
            then_frames,
            peek_at,
            peek_at_out,
            input_at,
            poke_at: _,
            poke_hit: _,
            poke: _,
            inject_nmi_at: _,
            inject_irq_at: _,
            screenshot_frames,
            screenshot_dir,
            vram_writers,
            vram_writers_from,
            srm_in,
            srm_out,
            apu_log,
            dsp_trace,
            dsp_trace_max,
            dsp_events,
            dsp_events_max,
            sa1_log,
            sa1_side_log,
            sa1_trace,
            sa1_trace_max,
            superfx_trace,
            superfx_trace_max,
            superfx_trace_from,
            gsu_bus_trace,
            gsu_bus_trace_max,
            dsp1_trace,
            dsp1_trace_max,
            dsp1_trace_ports,
            dsp1_trace_commands,
            spc_trace,
            spc_trace_max,
            cpu_trace,
            cpu_trace_from,
            cpu_trace_max,
            mem_trace,
            mem_trace_from,
            mem_trace_max,
            mem_trace_bank,
            mem_trace_addr,
            trace_writes,
            dma_trace,
            dma_trace_from,
            dma_trace_max,
            dump_coproc_ram,
            dump_aram,
            wdm_out,
            print_fbhash,
            call_stack,
            native_res,
            no_render,
            render_all,
            layer_shots,
            layers,
            trace_log,
            trace_format,
            trace_condition,
            trace_no_labels,
        } => {
            if schema {
                // `--schema` needs no ROM: print the `--out` payload's JSON
                // Schema and stop (issue #222).
                println!("{}", state::schema_json());
                return ExitCode::SUCCESS;
            }
            // clap enforces `required_unless_present = "schema"`, so a
            // missing ROM here is unreachable; keep the message anyway.
            let Some(rom) = rom else {
                eprintln!("error: <ROM> is required unless --schema is given");
                return ExitCode::from(2);
            };
            run_state(
                &rom,
                steps,
                force_mapper.as_deref(),
                force_region.as_deref(),
                dump_vram.as_deref(),
                dump_coproc_ram.as_deref(),
                dump_aram.as_deref(),
                &out,
                screenshot.as_deref(),
                audio_out.as_deref(),
                voice_wav_dir.as_deref(),
                voice_wav_seconds,
                input.as_deref(),
                &[
                    (1, input2.as_deref()),
                    (2, input3.as_deref()),
                    (3, input4.as_deref()),
                    (4, input5.as_deref()),
                ],
                &port1,
                &port2,
                mouse.as_deref(),
                superscope.as_deref(),
                &peek,
                &assert,
                &assert_aram,
                &assert_vram,
                &assert_cgram,
                until_frame,
                srm_in.as_deref(),
                srm_out.as_deref(),
                apu_log.as_deref(),
                dsp_trace.as_deref(),
                dsp_trace_max,
                dsp_events.as_deref(),
                dsp_events_max,
                sa1_log.as_deref(),
                sa1_side_log.as_deref(),
                sa1_trace.as_deref(),
                sa1_trace_max,
                superfx_trace.as_deref(),
                superfx_trace_max,
                superfx_trace_from,
                gsu_bus_trace.as_deref(),
                gsu_bus_trace_max,
                dsp1_trace.as_deref(),
                dsp1_trace_max,
                dsp1_trace_ports,
                dsp1_trace_commands.as_deref(),
                spc_trace.as_deref(),
                spc_trace_max,
                cpu_trace.as_deref(),
                cpu_trace_from,
                cpu_trace_max,
                mem_trace.as_deref(),
                mem_trace_from,
                mem_trace_max,
                mem_trace_bank.as_deref(),
                mem_trace_addr.as_deref(),
                trace_writes.as_deref(),
                dma_trace.as_deref(),
                dma_trace_from,
                dma_trace_max,
                dsp1_rom.as_deref(),
                sym.as_deref(),
                load_state.as_deref(),
                save_state.as_deref(),
                wdm_out.as_deref(),
                print_fbhash,
                call_stack,
                native_res,
                no_render,
                render_all,
                power_on.as_deref(),
                until_pc.as_deref(),
                hit,
                until_if.as_deref(),
                then_frames,
                peek_at.as_deref(),
                peek_at_out.as_deref(),
                input_at.as_deref(),
                &poke_groups,
                &screenshot_frames,
                screenshot_dir.as_deref(),
                vram_writers.as_deref(),
                vram_writers_from,
                layer_shots.as_deref(),
                layers.as_deref(),
                trace_log.as_deref(),
                trace_format.as_deref(),
                trace_condition.as_deref(),
                trace_no_labels,
            )
        }
        Command::Frames {
            rom,
            steps,
            from_frame,
            count,
            out_dir,
            force_mapper,
            force_region,
            power_on,
            input,
        } => run_frames(
            &rom,
            steps,
            from_frame,
            count,
            &out_dir,
            force_mapper.as_deref(),
            force_region.as_deref(),
            input.as_deref(),
            power_on.as_deref(),
        ),
        Command::Record {
            rom,
            out,
            raw,
            raw_audio,
            from_frame,
            count,
            sheet_every,
            video_kbps,
            ffmpeg,
            no_video,
            force_mapper,
            force_region,
            power_on,
            input,
            input2,
            input_at,
            poke_at: _,
            poke_hit: _,
            poke: _,
            inject_nmi_at: _,
            inject_irq_at: _,
            sym,
        } => record::run_record(&record::RecordOptions {
            rom: &rom,
            out: out.as_deref(),
            raw: raw.as_deref(),
            raw_audio: raw_audio.as_deref(),
            from_frame,
            count,
            sheet_every,
            video_kbps,
            ffmpeg: &ffmpeg,
            no_video,
            force_mapper: force_mapper.as_deref(),
            force_region: force_region.as_deref(),
            power_on: power_on.as_deref(),
            input: input.as_deref(),
            input2: input2.as_deref(),
            input_at: input_at.as_deref(),
            pokes: &poke_groups,
            sym: sym.as_deref(),
        }),
        Command::Diff {
            rom_a,
            rom_b,
            audio: true,
            until_frame: Some(until_frame),
            window_ms,
            tolerance_pct,
            silence,
            align_onset,
            max_shift,
            input,
            out,
            force_mapper,
            force_region,
            power_on,
            ..
        } => {
            // clap's `requires` is satisfied by a flag's default `false`.
            if max_shift.is_some() && !align_onset {
                eprintln!("error: --max-shift belongs to --align-onset");
                return ExitCode::from(2);
            }
            run_audio_diff(
                &rom_a,
                &rom_b,
                &AudioDiffOptions {
                    force_mapper: force_mapper.as_deref(),
                    force_region: force_region.as_deref(),
                    power_on: power_on.as_deref(),
                    input_script: input.as_deref(),
                    until_frame,
                    window_ms: window_ms.unwrap_or(500),
                    tolerance_pct: tolerance_pct.unwrap_or(2.0),
                    silence: silence.unwrap_or(64),
                    align_onset,
                    max_shift: max_shift.unwrap_or(64),
                    out: out.as_deref(),
                },
            )
        }
        Command::Diff {
            rom_a,
            rom_b,
            frames,
            tolerance,
            input,
            screenshot_dir,
            out,
            force_display,
            native_res,
            force_mapper,
            force_region,
            power_on,
            until_frame,
            window_ms,
            tolerance_pct,
            silence,
            align_onset,
            max_shift,
            sequence,
            from,
            to,
            min_common,
            min_common_pct,
            ..
        } => {
            // clap's `requires` is satisfied by a flag's default `false`,
            // so the audio-only options are refused here.
            if until_frame.is_some()
                || window_ms.is_some()
                || tolerance_pct.is_some()
                || silence.is_some()
                || align_onset
                || max_shift.is_some()
            {
                eprintln!(
                    "error: --until-frame, --window-ms, --tolerance-pct, --silence, \
                     --align-onset and --max-shift belong to `luna diff --audio`"
                );
                return ExitCode::from(2);
            }
            let options = DiffOptions {
                force_mapper: force_mapper.as_deref(),
                force_region: force_region.as_deref(),
                power_on: power_on.as_deref(),
                input_script: input.as_deref(),
                force_display,
                native_res,
                tolerance,
                screenshot_dir: screenshot_dir.as_deref(),
                out: out.as_deref(),
            };
            match (sequence, to) {
                (true, Some(to)) => run_sequence_diff(
                    &rom_a,
                    &rom_b,
                    (from.unwrap_or(1), to),
                    min_common
                        .map(MinCommon::Pictures)
                        .or_else(|| min_common_pct.map(MinCommon::Percent)),
                    &options,
                ),
                _ if from.is_some()
                    || to.is_some()
                    || min_common.is_some()
                    || min_common_pct.is_some() =>
                {
                    eprintln!(
                        "error: --from, --to, --min-common and --min-common-pct \
                         belong to `luna diff --sequence`"
                    );
                    ExitCode::from(2)
                }
                _ => run_diff(&rom_a, &rom_b, &frames, &options),
            }
        }
        Command::Profile {
            rom,
            steps,
            until_frame,
            from_frame,
            input,
            input2,
            input3,
            input4,
            input5,
            port1,
            port2,
            mouse,
            superscope,
            sym,
            top,
            out,
            pc_set,
            budget,
            stack_floor,
            gsu_pc_set,
            input_at,
            poke_at: _,
            poke_hit: _,
            poke: _,
            inject_nmi_at: _,
            inject_irq_at: _,
            until_pc,
            hit,
            frames_out,
            worst,
            max_frame_mclk,
            max_lag_frames,
            max_lag_run,
            no_render,
            force_mapper,
            force_region,
            power_on,
        } => run_profile(
            &rom,
            &ProfileOptions {
                steps,
                until_frame,
                from_frame,
                input: parsers::InputFlags {
                    input: input.as_deref(),
                    extra_pads: &[
                        (1, input2.as_deref()),
                        (2, input3.as_deref()),
                        (3, input4.as_deref()),
                        (4, input5.as_deref()),
                    ],
                    port1: &port1,
                    port2: &port2,
                    mouse: mouse.as_deref(),
                    superscope: superscope.as_deref(),
                    clocked: input_at.is_some(),
                },
                sym: sym.as_deref(),
                top,
                out: out.as_deref(),
                pc_set: pc_set.as_deref(),
                budgets: &budget,
                stack_floor,
                gsu_pc_set: gsu_pc_set.as_deref(),
                input_at: input_at.as_deref(),
                pokes: &poke_groups,
                no_render,
                until_pc: until_pc.as_deref(),
                hit: hit.unwrap_or(1),
                frames_out: frames_out.as_deref(),
                worst,
                frame_gates: profile_frames::FrameGates {
                    frame_mclk: max_frame_mclk,
                    lag_frames: max_lag_frames,
                    lag_run: max_lag_run,
                },
                force_mapper: force_mapper.as_deref(),
                force_region: force_region.as_deref(),
                power_on: power_on.as_deref(),
            },
        ),
        Command::Ticks {
            rom,
            spec,
            compare,
            intervals,
            frame_cycles,
            cycle_hz,
            over,
            csv,
            zone,
            out,
            shots_dir,
            audio_out,
            save_state_at,
            load_state,
            first_tick,
            schema,
            sym,
            force_mapper,
            force_region,
            power_on,
        } => {
            if schema {
                println!("{}", ticks::schema_json());
                return ExitCode::SUCCESS;
            }
            if let Some([a, b]) = compare.as_deref() {
                return ticks::run_compare(a, b, csv.as_deref(), &zone);
            }
            if let Some(record) = intervals.as_deref() {
                return ticks::run_intervals(record, frame_cycles, cycle_hz, over, csv.as_deref());
            }
            if csv.is_some() {
                eprintln!("error: --csv needs --compare or --intervals");
                return ExitCode::from(2);
            }
            let (Some(rom), Some(spec)) = (rom, spec) else {
                eprintln!("error: <ROM> and --spec are required unless --schema is given");
                return ExitCode::from(2);
            };
            let save_state_at = match save_state_at.as_deref() {
                None => None,
                Some([n, file]) => match n.parse::<u64>() {
                    Ok(n) if n >= 1 => Some((n, PathBuf::from(file))),
                    _ => {
                        eprintln!("error: --save-state-at {n}: a tick number, counted from 1");
                        return ExitCode::from(2);
                    }
                },
                Some(_) => unreachable!("clap takes exactly two values"),
            };
            ticks::run_ticks(
                &rom,
                &ticks::TicksOptions {
                    spec: &spec,
                    out: &out,
                    shots_dir: shots_dir.as_deref(),
                    audio_out: audio_out.as_deref(),
                    save_state_at: save_state_at.as_ref().map(|(n, p)| (*n, p.as_path())),
                    load_state: load_state.as_deref(),
                    first_tick,
                    sym: sym.as_deref(),
                    force_mapper: force_mapper.as_deref(),
                    force_region: force_region.as_deref(),
                    power_on: power_on.as_deref(),
                },
            )
        }
        Command::WramTrace {
            rom,
            steps,
            count,
            page_size,
            out,
            dump_frame,
            dump_out,
            force_mapper,
            force_region,
            input,
        } => run_wram_trace(
            &rom,
            steps,
            count,
            page_size,
            &out,
            dump_frame,
            &dump_out,
            force_mapper.as_deref(),
            force_region.as_deref(),
            input.as_deref(),
        ),
        Command::Bench {
            dir,
            out,
            frames,
            input,
            jobs,
        } => {
            // No `--input` keeps bench's own Start pulses.
            let script = match input.as_deref() {
                Some(s) => match parsers::input_script(&parsers::InputFlags::pad1(Some(s))) {
                    Ok(script) => Some(script),
                    Err(code) => return ExitCode::from(code),
                },
                None => None,
            };
            bench::run_bench(&dir, &out, frames, script, jobs)
        }
        Command::RaceSweep {
            rom,
            sym,
            from,
            to,
            kind,
            hit,
            warm_until_pc,
            warm_hit,
            warm_frames,
            until_pc,
            until_hit,
            until_frame,
            compare,
            max_steps,
            allow_baseline_interrupt,
            jobs,
            json,
            out,
            fail_on_race,
            force_mapper,
            force_region,
            power_on,
        } => race_sweep::run_race_sweep(&race_sweep::RaceSweepOpts {
            rom: &rom,
            sym: sym.as_deref(),
            from: &from,
            to: &to,
            kind: &kind,
            hit,
            warm_until_pc: warm_until_pc.as_deref(),
            warm_hit,
            warm_frames,
            until_pc: until_pc.as_deref(),
            until_hit,
            until_frame,
            compare: &compare,
            max_steps,
            allow_baseline_interrupt,
            jobs,
            json,
            out: out.as_deref(),
            fail_on_race,
            force_mapper: force_mapper.as_deref(),
            force_region: force_region.as_deref(),
            power_on: power_on.as_deref(),
        }),
        Command::AudioCheck {
            wav,
            voices_dir,
            region,
            json,
            fail_on,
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
            voice_decay_ratio,
        } => {
            let mut th = luna_api::AudioThresholds::default();
            macro_rules! set {
                ($($f:ident),*) => { $(if let Some(v) = $f { th.$f = v; })* };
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
            audio_check::run_audio_check(
                &wav,
                voices_dir.as_deref(),
                &region,
                fail_on.as_deref(),
                th,
                json,
            )
        }
        Command::CartCheck { rom, json, no_sram } => {
            cart_check::run_cart_check(&rom, json, no_sram)
        }
        Command::Strict {
            rom,
            frames,
            json,
            force_mapper,
            force_region,
            power_on,
            input,
            input2,
            input_at,
            sym,
            ..
        } => strict::run_strict(&strict::StrictOpts {
            rom: &rom,
            frames,
            json,
            force_mapper: force_mapper.as_deref(),
            force_region: force_region.as_deref(),
            power_on: power_on.as_deref(),
            input: input.as_deref(),
            input2: input2.as_deref(),
            input_at: input_at.as_deref(),
            pokes: &poke_groups,
            sym: sym.as_deref(),
        }),
        Command::SpcDump {
            rom,
            steps,
            out,
            force_mapper,
            force_region,
            dsp1_rom,
            input,
        } => run_spc_dump(
            &rom,
            steps,
            out.as_deref(),
            force_mapper.as_deref(),
            force_region.as_deref(),
            dsp1_rom.as_deref(),
            input.as_deref(),
        ),
        Command::AssetsDump {
            rom,
            steps,
            until_frame,
            out,
            bpp,
            palette,
            force_mapper,
            force_region,
            dsp1_rom,
            input,
        } => run_assets_dump(
            &rom,
            steps,
            until_frame,
            &out,
            bpp,
            palette,
            force_mapper.as_deref(),
            force_region.as_deref(),
            dsp1_rom.as_deref(),
            input.as_deref(),
        ),
    }
}

/// `luna mcp` — serve the Luna MCP server on stdio until the client
/// disconnects.
fn serve_mcp(
    rom: Option<&std::path::Path>,
    sym: Option<&std::path::Path>,
    force_mapper: Option<&str>,
    force_region: Option<&str>,
) -> ExitCode {
    // Preload before the transport comes up, so the client's first
    // `state` already sees the ROM (issue #174). Failures are startup
    // errors — an MCP client can't fix a bad --rom path interactively.
    let mut em = luna_api::Emulator::new();
    if let Some(rom) = rom {
        if let Err(e) =
            crate::rom::load_rom_into(&mut em, rom, force_mapper, force_region, None, None)
        {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
        if let Some(sym) = sym.filter(|s| !crate::rom::is_auto_sym(rom, s)) {
            match em.load_symbols(sym) {
                Ok(n) => eprintln!("loaded {n} symbols from {}", sym.display()),
                Err(e) => {
                    eprintln!("error: reading {}: {e}", sym.display());
                    return ExitCode::from(1);
                }
            }
        }
    }
    // Build a fresh tokio runtime here rather than `#[tokio::main]` so
    // the rest of the CLI (which doesn't need async) stays sync.
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("error: building tokio runtime: {e}");
            return ExitCode::from(1);
        }
    };
    match rt.block_on(luna_mcp_server::serve_stdio_with(em)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: MCP server: {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;
    use clap::Parser;

    /// `luna profile` must take the same controller flags as `luna state`.
    ///
    /// They drifted once: `profile` had `--input` alone, so a coverage run
    /// replaying a mouse or Super Scope manifest silently ran with nothing
    /// plugged into the port, and the peripheral's code counted as
    /// "executed" without ever being driven (`OpenSNES` R2). The two now
    /// share `parsers::apply_input_flags`; this pins the surface.
    #[test]
    fn superfx_trace_from_parses_as_an_instruction_count() {
        // Same unit as every other `*-trace-from`: two sibling flags that
        // counted in different units would be a trap.
        let argv = [
            "luna",
            "state",
            "rom.sfc",
            "--superfx-trace",
            "t.csv",
            "--superfx-trace-from",
            "8000000",
        ];
        assert!(Cli::try_parse_from(argv).is_ok());
        let bad = [
            "luna",
            "state",
            "rom.sfc",
            "--superfx-trace-from",
            "frame12",
        ];
        assert!(Cli::try_parse_from(bad).is_err(), "not a count");
    }

    #[test]
    fn profile_takes_the_same_controller_flags_as_state() {
        let peripherals = [
            "--input2",
            "--input3",
            "--input4",
            "--input5",
            "--port1",
            "--port2",
            "--mouse",
            "--superscope",
        ];
        for flag in peripherals {
            let value = match flag {
                "--port1" | "--port2" => "mouse",
                "--mouse" | "--superscope" => "30:0,0,0",
                _ => "10:0x1000",
            };
            for verb in ["state", "profile"] {
                let argv = ["luna", verb, "rom.sfc", flag, value];
                assert!(
                    Cli::try_parse_from(argv).is_ok(),
                    "`luna {verb}` rejected {flag}"
                );
            }
        }
    }
}
