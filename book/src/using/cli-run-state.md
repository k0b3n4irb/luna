# `luna run` and `luna state`

The two subcommands that run a ROM and look at the machine: `luna run`
for a picture, a sound or a hash, `luna state` for everything else (the
JSON snapshot, memory, asserts, traces). The exit codes are on
[the CLI overview](cli-api-mcp.md#exit-codes-the-ci-contract).

## `luna run` — quick render / audio dump

```
luna run [OPTIONS] <ROM>
```

| Option | Default | Purpose |
|---|---|---|
| `<ROM>` | — | Path to the `.sfc` / `.smc` ROM. |
| `-n, --steps <N>` | `64` | CPU instructions to execute before dumping. |
| `--until-frame <F>` | — | Run until PPU frame `F` instead of the `-n` count (which is then ignored). Pins a baseline to a **frame**, not an instruction count — see below. |
| `--screenshot <PATH>` | — | Render a PNG of the framebuffer to `PATH` — 256×224, or 256×239 while the game runs in overscan (SETINI bit 2). |
| `--force-display` | off | Bypass INIDISP forced-blank so you see whatever is in VRAM/CGRAM. |
| `--bg <1..=4>` | composited | Render ONLY that BG layer instead of the composited frame. |
| `--audio-out <PATH>` | — | Capture the APU's stereo output to a WAV (32 040 Hz, the S-DSP's rate). |
| `--force-mapper <M>` | auto | Force a mapper for a headerless / checksum-invalid ROM: `lorom`, `hirom`, `exhirom`, `sa1`, `superfx`, `dsp1`, `sdd1`. (`spc7110` is recognised but not emulated: forcing it fails at load with an unsupported-mapper error.) |
| `--force-region <R>` | header | Force the video standard (`ntsc`/`pal`) — changes the scanline count (262/312) and frame rate. |
| `--power-on <S>` | `zero` | What RAM holds before the ROM boots: `zero`, `ones`, `random` (seed derived and printed) or `random=<seed>`. See *Power-on memory state* below. |
| `--native-res` | off | Emit the native **512×448** frame for `--screenshot` *and* `--print-fbhash` (both, since v1.24.0 — `run`'s screenshot used to stay 256×224 while its hash went native): hi-res modes 5/6 & pseudo-512 keep both horizontal subpixels, interlace keeps both fields as lines. `--bg N` has no native form and stays 256 wide. |
| `--wdm-out <PATH>` | — | Write captured `WDM $xx` executions (the `SNES_ASSERT` channel) — a non-empty file means an assertion fired. |
| `--nocash-out <PATH>` | — | Write everything the ROM printed to the `$21FC` Nocash TTY (the SDK's `SNES_NOCASH` text channel), as raw bytes — the ROM's own log, readable with no debugger attached. |
| `--print-fbhash` | off | Print `fbhash=<16-hex>`, a cross-arch-stable key for the displayed frame. |
| `--strict-hw` | off | Also journal what a real console would refuse or corrupt and print it after the final state (exit 1 on a fault); the run itself is unchanged. See [`luna strict`](cli-analysis.md#luna-strict--what-a-real-console-would-have-refused). |

```bash
luna run -n 12000000 --screenshot /tmp/title.png "game.sfc"

# Visual baseline for a reference ROM with a bad header (e.g. a PeterLemon
# test ROM): force the mapper so it renders, and print the hash key.
luna run -n 3000000 --force-mapper lorom --print-fbhash "WaveHDMA.sfc"
# → fbhash=7429bf441a1c7d6c   (record this as the test's expected value)

# Read the ROM's own printf channel and its assertion channel after 60 frames.
luna run --until-frame 60 --nocash-out /tmp/tty.txt --wdm-out /tmp/wdm.txt "game.sfc"
# → Nocash ($21FC) log written to /tmp/tty.txt  (0 bytes)     <- the ROM printed nothing
#   WDM log written to /tmp/wdm.txt  (0 hit(s))               <- no assertion fired
```

**Index baselines by frame, not by instruction count.** A `-n` baseline
lands on whatever the ROM is doing after N instructions, so any change to
the code between boot and the capture — a codegen improvement, a longer
zero-fill, five bytes more of crt0 — moves the capture onto another
animation phase and the hash changes without any rendering regression.
`--until-frame` stops at the start of PPU frame `F` instead (the wrap back to
line 0, see *A frame boundary is one picture behind the memory* below), so the
same game frame is captured before and after the change:

```bash
# Visual baseline at PPU frame 200 — stable across codegen changes.
luna run --until-frame 200 --print-fbhash --screenshot f200.png "game.sfc"
# → fbhash=303497668ba19add
```

Scripted input is frame-indexed too, so the two combine: each `--input`
checkpoint lands on its exact PPU frame and any checkpoint past the target
frame simply never fires.

```bash
# Hold Right from frame 10, snapshot at frame 130.
luna state --until-frame 130 --input "10:0x0100" --peek player_x:2 game.sfc
```

The same option exists on `luna state` (with `--input`, asserts and
traces), and `luna test` manifests take the run bound as `frames = N` /
`[[checkpoint]] at_frame = N` for the same reason.

**Power-on memory state (`--power-on`).** Real RAM does not come up
zeroed, and luna's default all-zero machine hides every boot bug that
depends on it: a ROM that forgets to force-blank the screen renders a
black frame from zero VRAM/CGRAM, and passes. `--power-on random` fills
WRAM, VRAM, CGRAM (kept to 15 bits), OAM and APU RAM with seeded
pseudo-random bytes before the ROM boots — what ares does on power
(`cpu.cpp`, `ppu.cpp`, `dsp.cpp`) and Mesen2's `Random` RAM state — so
the bug shows on the emulator too. `ones` fills with `$FF` (Mesen2's
`AllOnes`), the other classic tripwire. A soft reset keeps memory, as the
hardware and both references do. `random` also draws the PPU registers
and latches that come up undefined (ares does; `zero` and `ones` leave
them at their defaults).

**Random power-on also draws the picture registers.** A program that
forgets to initialise COLDATA, CGWSEL, CGADSUB, the windows, TM/TS and
TMW/TSW, OBSEL, MOSAIC, the BG tilemap and character bases, the scrolls
(and their write-twice latches) or the OAM/VRAM/CGRAM latches always
passes on an all-zero PPU, and shows garbage on a console. With
`--power-on random[=seed]` each of them starts at a seeded random value
within its hardware range, as ares does on power (`Background`, `Object`,
`Window`, `DAC` and `Mosaic` `power()`); Mesen2's `RandomizeState` covers
the same fields, and where they differ ares wins (INIDISP stays forced
blank at brightness 0, BGMODE's mode and BG3-priority bits stay 0). The
same seed gives the same registers; `zero` and `ones` are unchanged. There
is no new option. Compare two seeds at the entry of a ROM:

```bash
luna state game.sfc --power-on random=1 --until-pc main --out a.json
luna state game.sfc --power-on random=2 --until-pc main --out b.json
diff <(jq .ppu a.json) <(jq .ppu b.json)   # registers the ROM never set differ
```

The cartridge's own RAM follows the same rule when **no battery keeps
it**: a Super FX board's Game Pak RAM (`$70:0000`), an SA-1 board's
BW-RAM (`$40:0000`) and I-RAM (`$00:3000`), the save RAM of a `ROM+RAM`
header. A read of a Super FX framebuffer nobody cleared, or of an I-RAM
byte nobody wrote, then shows as it would on a console. RAM the header
declares battery-backed (`$FFD6` low nibble 2, 5, 6, 9 or A) is the save:
it stays zero, or what `--srm-in` loaded. The I-RAM is filled either way
(no save file carries it). It is drawn after everything else, so a seed
still gives the WRAM, VRAM and APU RAM it gave when the cartridge was
left out.

```bash
# Seed 1: the Game Pak RAM no longer reads zero before the GSU has drawn.
luna state --power-on random=1 --until-frame 0 --peek 70:0000:10 game.sfc
# →   $700000  8E 84 DB 22 1D 73 AC 2D A6 11 DA B0 B5 B9 2A AB
```

```bash
# Boot under garbage RAM; the derived seed is printed so a failure replays.
luna run --power-on random --until-frame 2 --print-fbhash game.sfc
# → power-on: random (seed=0x18c2a5e34f9b1d07)
#   fbhash=…
# Replay that exact machine.
luna run --power-on random=0x18c2a5e34f9b1d07 --until-frame 2 --print-fbhash game.sfc
```

Run a corpus in both modes: `luna test` manifests take `power_on =
"random"` (+ `seed`, default 1) — see the homebrew CI chapter.

## `luna state` — JSON snapshot + diagnostics (the workhorse)

```
luna state [OPTIONS] <ROM>
```

Emits the same `EmulatorState` JSON the MCP `state` tool returns ([the state JSON](state-json.md)),
and is the hub for every headless diagnostic.

| Option | Default | Purpose |
|---|---|---|
| `<ROM>` | — | Path to the ROM (not needed with `--schema`). |
| `-n, --steps <N>` | `1000` | CPU instructions before snapshotting. |
| `--until-frame <F>` | — | Run until PPU frame `F` (then snapshot) instead of the `-n` count, which is then ignored. Frame-indexed baselines and asserts (see `run`). |
| `--until-pc <SYMBOL>` | — | Run until execution **reaches a routine** (then snapshot): a `.sym` label, `label+N`, or `BANK:OFFSET` in hex. The stop is just before its first instruction runs. Bounded by `--until-frame` when given, else by 36000 frames; not reaching it is an error (exit 1). See *Stopping on a routine* below. |
| `--hit <N>` | `1` | With `--until-pc`: stop the `N`-th time execution reaches it. |
| `--then-frames <N>` | — | With `--until-pc`: run `N` more frames after the stop, then take the screenshot, the `--layer-shots`, the peeks and the `--out`. One run per screen instead of two (one to find the arrival, one to capture); `until_pc` in the JSON still gives the arrival's frame and line, and the scripted input and `--poke-at`s go on through those frames. |
| `--until-if <EXPR>` | — | With `--until-pc`: stop only at an arrival where this [expression](mcp.md#expressions) is non-zero (`--hit N`: the `N`-th such arrival). The JSON's `until_pc.hits_seen` is the arrival it stopped on. |
| `--peek-at <SYMBOL>` | — | Read every `--peek` **each time** execution reaches this routine, one line per arrival with its frame and scanline. The run length stays `-n` / `--until-frame` / `--until-pc`. |
| `--peek-at-out <PATH>` | — | Write the `--peek-at` rows as CSV (`hit,frame,line`, then one column of hex bytes per `--peek`) instead of printing them. |
| `--poke-at <SYMBOL>`, `--poke-hit <N>`, `--poke <NAME=HEX>` | —, `1`, — | Write bytes into memory at the `N`-th arrival on a routine, just before its first instruction: puts the game in a state it does not reach by itself. Repeatable: each `--poke-at` takes the `--poke-hit` and `--poke`s that follow it. See *Stopping on a routine* below. |
| `--inject-nmi-at <SPEC[:N]>`, `--inject-irq-at <SPEC[:N]>` | — | Force an NMI / an IRQ **just before** the `N`-th execution (default 1) of a routine: a synthetic extra edge, not hardware. Repeatable. See *Forcing an interrupt* below. |
| `--input-at <SYMBOL>` | — | Index the input scripts by arrivals on this routine instead of by frame, so the presses land in the same game ticks whatever the speed of the code; a joypad entry `N+K:` lands K frames after the N-th arrival ([input scripts](input-scripts.md#a-script-clocked-by-the-game-not-by-the-frame)). |
| `--schema` | off | Print the JSON Schema of the `--out` payload ([the state JSON](state-json.md)) and exit — no ROM needed. |
| `--out <PATH>` | `-` | Where to write the JSON (`-` = stdout). |
| `--force-mapper <M>` | auto | Force a mapper for headerless ROMs: `lorom`, `hirom`, `exhirom`, `sa1`, `superfx`, `dsp1`, `sdd1` (as in `run`; `spc7110` is recognised but not emulated). |
| `--force-region <R>` | header | Force the video standard: `ntsc` or `pal`. |
| `--power-on <S>` | `zero` | What RAM holds before the ROM boots: `zero`, `ones`, `random` (seed derived and printed) or `random=<seed>`. See *Power-on memory state* above. |
| `--native-res` | off | As in `run` — native 512×448 output for `--screenshot` and `--print-fbhash`. |
| `--no-render` | off | Leave the picture uncomputed: the same machine state in about half the time. Refused with `--screenshot`, `--screenshot-frames`, `--print-fbhash` and `--native-res`. See [A run that never looks at the screen](#a-run-that-never-looks-at-the-screen---no-render). |
| `--render-all` | off | Compose the picture on every frame, as before. By default a run bounded by `--until-frame` composes it only on the frames an output reads: same machine, same pictures, same report, less time. See [A run composes only the pictures it reads](#a-run-composes-only-the-pictures-it-reads---render-all). Refused with `--no-render`. |
| `--sym <PATH>` | auto-detect `<rom>.sym` | Load a WLA-DX symbol file (annotated disasm, named addresses). |
| `--dsp1-rom <PATH>` | — | Install `dsp1b.rom` firmware then load (Mario Kart, Pilotwings). Persists. The file must be exactly 8192 bytes or it is refused with the reason, leaving any working install untouched — a firmware dump cannot be re-downloaded, and an empty or truncated one that installed "successfully" would leave every DSP-1 game running with an inert chip and no error. A dump that is present but unusable is reported as missing. |
| `--load-state <PATH>` | — | Load a `.luna` save-state right after ROM load, before warm-up (resume a GUI-captured scene). |
| `--save-state <PATH>` | — | Write the machine state (the same `.luna` blob) at the end of the run, after the bounds and every other output: cut a long run in two, then resume it with `--load-state`. The last frame of a run bounded by `--until-frame` is composed, so the picture the state holds is whole (not with `--no-render`). Example: `luna state game.sfc --until-frame 36000 --save-state mid.luna`, later `luna state game.sfc --load-state mid.luna --until-frame 36600`. For a state at a game tick, see [`luna ticks --save-state-at`](cli-analysis.md#cutting-a-long-run-in-two----save-state-at-and---load-state). |
| `--input <SCRIPT>` | — | Scripted joypad-1 input ([input scripts](input-scripts.md)). |
| `--input2 <SCRIPT>` | — | Scripted joypad-2 input, same grammar ([input scripts](input-scripts.md)) — a two-player probe, or replaying an MCP `script_p2` capture. |
| `--input3`, `--input4`, `--input5 <SCRIPT>` | — | Players 3-5: a Super Multitap's pads B-D with `--port2 multitap` (pad A is player 2). Same grammar. |
| `--port1 <DEV>`, `--port2 <DEV>` | `pad` | What is plugged into each controller port: `pad`, `mouse`, `superscope`, `multitap` or `none` ([input scripts](input-scripts.md)). |
| `--mouse <SCRIPT>`, `--superscope <SCRIPT>` | — | Scripted SNES Mouse motion / Super Scope aim for whichever port holds that device ([input scripts](input-scripts.md)). |
| `--srm-in <PATH>` | — | Load battery SRAM from a `.srm` file before running — the second half of a power-cycle test. See *Asserting on memory* below. |
| `--srm-out <PATH>` | — | Write battery SRAM to a `.srm` file after the run (an empty file on a cartridge with no battery). |
| `--screenshot <PATH>` | — | Also write a PNG. |
| `--vram-writers <PATH>`, `--vram-writers-from <FRAME>` | —, `0` | Who wrote what into VRAM over the run: ranges of words by source, and the words two sources both wrote. See *Who wrote this into VRAM?* below. |
| `--screenshot-frames <A..B[/K]>`, `--screenshot-dir <DIR>` | — | One PNG per frame of a range, in this one run: `frame_NNNNNN.png` in `DIR`. Repeatable. Needs `--until-frame`. See *A picture per frame, in one run* below. |
| `--audio-out <PATH>` | — | Also write a 32 040 Hz stereo WAV. |
| `--voice-wav-dir <DIR>` | — | Also write each S-DSP voice on its own, `voice0.wav` to `voice7.wav` in this folder: 32 040 Hz stereo, the voice's output after its envelope and its left / right volume, **before** the main volume, the echo and the `FLG` mute. Sample `n` of every file is sample `n` of `--audio-out`, so a note can be followed voice by voice (compare a port's music with the original's channel by channel instead of on the mix). Sixty seconds are kept. |
| `--voice-wav-seconds <N>` | `60` | With `--voice-wav-dir`: how many seconds of each voice to keep, 1 to 3600 — a whole piece of music. The eight voices cost about a megabyte of memory per second, so five minutes is about 300 MB; a run longer than that says how many samples the files lack. |
| `--peek <B:O:C>` | — | Hex-dump `COUNT` bytes at `BANK:OFFSET` to stderr (repeatable; **all three fields are hex** — `7E:0200:20` is 32 bytes; a count can say its base, `:0x20` hex or `:#32` decimal). With a label, `NAME[:COUNT]`. The whole 24-bit space is readable: WRAM, ROM (including `$C0-$FF` HiROM banks), SRAM, coprocessor RAM; the `$2000-$5FFF` register band reads `0` (no side effects), except the DMA channel registers `$4300-$437F`, which read their real values (`$FF` at power-on). An unmapped range reads `$FF` like the open bus, with a stderr note and an `unmapped` count in the JSON entry. Each result is mirrored into the `--out` JSON `peeks` array (see [the state JSON](state-json.md)) — the machine-readable channel a harness should parse. |
| `--assert <SPEC>` | — | After the run, check that memory holds the expected bytes: `BANK:OFFSET=HEX` (all hex) or `SYMBOL=HEX` through the loaded `.sym`. Prints `PASS` / `FAIL` per spec; any `FAIL` makes the exit code `1`. Repeatable. See *Asserting on memory* below. |
| `--assert-aram <SPEC>`, `--assert-vram <SPEC>`, `--assert-cgram <SPEC>` | — | The same check over APU RAM, VRAM and CGRAM: `OFFSET=HEX`, a hex byte offset into that memory (CGRAM is 512 bytes, low byte of each colour first). Repeatable. |
| `--call-stack` | off | Track the 65C816 call stack during the run (JSR / JSL / RTS / RTL and interrupts); the `--out` JSON gains a `call_stack` array. See *Where is the CPU, and how did it get there* below. |
| `--dump-vram <PATH>` | — | Dump all 64 KB PPU VRAM (raw). |
| `--dump-aram <PATH>` | — | Dump all 64 KB APU ARAM (raw). |
| `--dump-coproc-ram <PATH>` | — | Dump coprocessor work RAM (Super FX Game Pak RAM), ungated. |
| `--apu-log <PATH>` | — | CSV of every `$2140-$2143` CPU↔APU mailbox access. |
| `--dsp1-trace <PATH>` | — | DSP-1 (µPD77C25) trace: microcode execution **and** CPU-side DR/SR traffic in one stream — `seq,kind,pc,opcode,value,a,b,dr,sr,rqm` (`kind` = E/W/R/S). |
| `--dsp1-trace-ports` | off | Restrict the above to the DR/SR transactions (the stock firmware idles in an RQM loop, so a full trace is mostly idle spin). |
| `--dsp1-trace-commands <PATH>` | — | The DSP-1 port traffic grouped into one CSV row per command (implies `--dsp1-trace-ports`). See *Command transactions* below. |
| `--dsp1-trace-max <N>` | `200000` | Cap on captured DSP-1 events. |
| `--dsp-trace <PATH>` | — | CSV of every DSP register write: `spc_cycles,reg,name,value,frame`, with `name` decoded (`V0_ADSR1`, `KON`, `FLG`, …) and `frame` the PPU frame number of the write. `spc_cycles` counts SPC700 cycles from the start of the run (1 024 000 per second; 32 per output sample). |
| `--dsp-trace-max <N>` | `100000` | Cap on captured DSP writes. |
| `--dsp-events <PATH>` | — | JSON lines, one per note: every voice bit a `KON` (`$4C`) write raises, with the PPU `frame` and the `spc_cycles` of the write (when the driver played the note) and that voice's `srcn`, `pitch` (14 bits, `$1000` = 32 kHz), `vol_l` and `vol_r` (signed), `adsr1`, `adsr2` and `gain`, read when the voice really starts (`start_spc_cycles`: the end of the 5-sample KON delay of the DSP pipeline, 5 to 7 samples after the write), not at the write. A `PITCH` written a few cycles after the `KON`, as many drivers do, is therefore seen; one written later than the delay is not (`--dsp-trace` has the whole register story). A voice keyed again or keyed off before its start, and a note still waiting when the run ends, are completed with the registers as they stand then. A whole piece of music is read from one command, to line up with another console's notes. |
| `--dsp-events-max <N>` | `100000` | Cap on captured notes. |
| `--sa1-log <PATH>` | — | CSV of every `$2200-$23FF` SA-1 MMIO access. |
| `--sa1-side-log <PATH>` | — | The same registers seen from the **SA-1's** side: its own reads and writes of `$2200-$23FF`, plus its writes to I-RAM (`$3000-$37FF`), each with the SA-1 PC — `seq,sa1_pc,kind,reg,value`. Shows the handshake flags the two CPUs exchange, which the S-CPU-side `--sa1-log` cannot. |
| `--cpu-trace <PATH>` | — | Per-instruction 65C816 register trace: `mclk_total,frame_ntsc,pc,a,x,y,sp,p,db,dp,e` (pre-opcode snapshot). The stream to diff against a Mesen2 trace when bisecting a divergence — see the example below. |
| `--cpu-trace-from <N>`, `--cpu-trace-max <N>` | `0`, `100000` | Start capturing at instruction count `N`; hard cap on captured events (≈ 40 bytes each). Aim the window at the scene under test instead of tracing from reset. |
| `--sa1-trace <PATH>`, `--sa1-trace-max <N>` | —, `200000` | Per-instruction SA-1 trace (`seq,pc,a,x,y,sp,p,db,dp,e`) and its event cap. |
| `--superfx-trace <PATH>`, `--superfx-trace-max <N>` | —, `200000` | Per-opcode GSU trace (`seq,mclk,go,stop,pc,opcode,sfr,r0..r15`; `go` / `stop` are `1` on the row where a job starts / ends) and its event cap. |
| `--superfx-trace-from <N>` | `0` | Start the GSU trace at instruction `N` — an instruction count like `--dma-trace-from`, not a frame. The trace is a ring that keeps the most recent events once full, so the run's end (`-n` / `--until-frame`) chooses the window and this trims its head: you get exactly `[N, end]` as long as it fits under the cap. For frame `F`, read `stats.instructions_executed` from `luna state --until-frame F --out -`. |
| `--gsu-bus-trace <PATH>`, `--gsu-bus-trace-max <N>` | —, `200000` | Every CPU read of Game Pak ROM or RAM made **while the Super FX owned it** (`seq,frame,line,mclk,pc,addr,kind`). See *Who owns the cartridge* below. |
| `--spc-trace <PATH>`, `--spc-trace-max <N>` | —, `200000` | Per-instruction SPC700 trace (`seq,pc,a,x,y,sp,psw,spc_cycle,t2_int,t2_out`) and its event cap. |
| `--dma-trace <PATH>` | — | DMA→VRAM bytes as read during the transfer. Columns: `seq,frame,line,blank,force_blank,src,vram_word,reg,value,end_line,end_hclock` — the A-bus `src` and the `vram_word` each byte lands at. `line` and `blank` are those of the byte's own 8-clock slot (a burst is walked from its first byte, so a long one shows the lines it crosses), and `end_line` / `end_hclock` (the master clock 0..1363 in that line) say where the burst ends and the CPU gets the bus back, the same on every row of one burst. A burst whose `end_line` is a picture line while its first `line` is in `VBlank` ran past the end of the `VBlank`: the console loses the bytes written on the picture lines, and so does luna (`luna strict` R1 counts them). Example: a 352-byte VRAM upload started on the last line of the frame comes out as `…,261,1,0,…` for its first rows and `…,0,0,0,…` once the frame has wrapped, every row ending `,1,414`. |
| `--dma-trace-from <N>`, `--dma-trace-max <N>` | `0`, `500000` | Instruction count at which the DMA trace starts; its event cap. |
| `--mem-trace <PATH>` | — | CSV of bus accesses: `mclk_total,frame_ntsc,pc,addr,kind,value,line,hclock,blank,force_blank,origin,symbol`. `origin` = `cpu`, `dma<n>` or `hdma<n>` — DMA / HDMA writes (B-bus `$21xx` and A-bus) are in the same stream as CPU accesses, stamped with the burst / line start and the PC whose access ran them. `symbol`, last, is the nearest label at or below the PC (`name` or `name+0xNN`) when a `.sym` is loaded, and empty otherwise: the routine that wrote, without a lookup by hand. |
| `--mem-trace-from <N>`, `--mem-trace-max <N>` | `0`, `100000` | Instruction count at which the memory trace starts; its event cap. |
| `--mem-trace-bank <B>`, `--mem-trace-addr <LO:HI>` | all | Bank / offset-range filters for `--mem-trace` (both must match). |
| `--trace-writes <O,…>` | — | With `--mem-trace`: keep only **writes** to these hex offsets, any bank (`2121,2122,420C`). The "who wrote this register" hunt — see below. |
| `--print-fbhash` | off | Print `fbhash=<16-hex>` for the displayed frame — the same key as `run`, so an `--input`-driven test can carry a visual baseline. |
| `--wdm-out <PATH>` | — | Write captured `WDM $xx` (`SNES_ASSERT`) executions — keeps the assertion oracle on an `--input` test. |

```bash
# JSON snapshot to stdout, plus a peek at SMW shadow-OAM
luna state -n 1000000 --peek 7E:0200:220 "game.sfc"

# Reach the name-entry screen by pulsing Start, then screenshot
luna state -n 55000000 \
  --input "1600:0x1000,1610:0,2000:0x1000,2010:0" \
  --screenshot /tmp/name.png "game.sfc"

# A self-contained gameplay regression test: drive input, then emit BOTH a
# visual baseline (fbhash) and the assertion oracle (WDM) in one run.
luna state -n 55000000 --input @repro.input \
  --print-fbhash --wdm-out /tmp/asserts.txt "game.sfc"

# Two players: pad 1 presses Start, pad 2 holds A from frame 200; the
# latched words land in `cpu_regs.joy1` / `cpu_regs.joy2`.
luna state --until-frame 300 --input "100:0x1000,110:0" \
  --input2 "200:0x0080" --out - "game.sfc"

# Did the crt0 clear the DMA channels? `$43x0-$43xB` come up $FF on a real
# console; a build that clears them reads zeros here.
luna state -n 200 --power-on random --peek 00:4300:10 "game.sfc"
```

Reproduce the golden harness's configuration exactly — it runs the homebrew
corpus as **PAL** to match krom's reference captures, which a blank test-ROM
header can't say:

```bash
luna state -n 5000000 --force-mapper lorom --force-region pal \
  --screenshot /tmp/bra.png "CPUTest/CPU/BRA/CPUBRA.sfc"
```

Exact-resolution regression for the hi-res / interlace demos: the
PPU really computes 512 horizontal subpixels and two interlace fields, then
averages them into the displayed 256×224 — `--native-res` keeps them:

```bash
luna state -n 8000000 --force-mapper lorom --force-region pal --native-res \
  --screenshot /tmp/font.png --print-fbhash \
  "PPU/Interlace/InterlaceFont/InterlaceFont.sfc"   # → a 512×448 PNG
```

### Asserting on memory (`--assert*`, `--srm-in` / `--srm-out`)

A one-off check does not need a `luna test` manifest. `--assert` compares
bytes on the CPU bus after the run, and its three siblings do the same in
APU RAM, VRAM and CGRAM; each spec prints a `PASS` or `FAIL` line on stdout
and one `FAIL` is enough for exit code `1`. The expected value is a run of
hex bytes **in memory order**, so a 16-bit variable holding `$FDA5` is
written `A5FD`.

```bash
luna state --until-frame 120 \
  --assert 7E:0000=A5FD --assert-aram 0000=0000 \
  --assert-vram 0000=00000000 --assert-cgram 0000=0000 \
  --out /dev/null "game.sfc"
# PASS $7E:0000=a5fd
# PASS aram:0000=0000
# PASS vram:0000=00000000
# PASS cgram:0000=0000                                   → exit 0
# FAIL $7E:0000 expected a5fe got a5fd                   → exit 1 (when it differs)
```

With a symbol file loaded (`--sym`, or a `<rom>.sym` beside the ROM) the
CPU-bus form takes a label instead of an address: `--assert r_done=EFBE`.

### A picture per frame, in one run

Looking for one picture among many — the frame a replay shows again, the
first frame of a transition — took one `--until-frame N --screenshot`
per frame, each run starting over from power-on with its input script.
`--screenshot-frames` writes them all as the run crosses them:

```bash
# One frame in 2 from 1090 to 1150, one in 3 from 1440 to 1560.
luna state --until-frame 1560 --input "600:0x1000,610:0" \
  --screenshot-frames 1090..1150/2 --screenshot-frames 1440..1560/3 \
  --screenshot-dir shots --out /dev/null game.sfc
# 72 screenshot(s) written to shots
```

`A..B` is every frame from `A` to `B`, both included; `A..B/K` is `A`,
`A+K`, `A+2K`… up to `B`. Each file is `frame_NNNNNN.png` (the frame
number on six digits), byte for byte the picture `--until-frame N
--screenshot` writes; `--native-res` applies to them too. The range
must end at or before `--until-frame`. Everything else the run was
asked for (`--input-at`, `--poke-at`, `--peek-at`, the final
`--screenshot`) works as without it; a run that `--until-pc` ends early
writes the pictures it reached and says how many.

`luna frames` remains the tool for a flicker: it tags each consecutive
frame with whether the screen showed anything.

### Each layer alone (`--layer-shots`)

Two elements that bite into each other on screen — a label over a
border, a face under a line of text — come from two layers both drawing
the same pixel. `--layer-shots DIR` writes each layer of the last frame
alone, `bg1.png` … `bg4.png` and `obj.png`, transparent where the layer
shows nothing, and lists the pairs of layers that both show a pixel:

```bash
luna state --until-frame 600 --layers bg1,obj --layer-shots layers \
  --out state.json "Super Mario World (USA).sfc"
# 2 layer(s) written to layers, 1 overlapping pair(s)
#   bg1 and obj: 383 pixel(s) in x 107..=132, y 155..=174, obj in front
```

- **The same instant as the picture.** Each layer is kept by the
  compositor while it composes the frame, line by line: an HDMA effect, a
  mode switched for a status bar, a write in the middle of a line show in
  the layers as they show on screen. It is not a redraw from the state
  the PPU ends the frame in.
- **What a layer shows** is its own colour (before colour math, master
  brightness applied) wherever it reaches the main or the sub screen:
  TM / TS and their windows apply, priorities do not (a layer behind
  another still shows its pixels). Lines in forced blank show nothing.
- **`--layers`** restricts the files and the pairs to some layers
  (`bg1,bg2,bg3,bg4,obj`, the default all five).
- **In the `--out` JSON**, `layers.written` names the files and
  `layers.overlaps` gives each pair: `a`, `b`, `pixels`, the box `x0`,
  `y0`, `x1`, `y1` around them, and `regions`: each patch of touching
  pixels with its own count and box, largest first, so two overlaps far
  apart are told apart. The text lists the regions when there are
  several.
- **Which one is in front.** The pair, and each region, carry
  `a_in_front` and `b_in_front`: of its pixels, those where `a` comes
  first in the PPU's priority order (for the mode, the tiles' priority
  bits and the sprites' priorities), and those where `b` does. The text
  says `obj in front`, or splits it (`bg1 in front on 12, obj on 30`).
  That tells who covers whom without looking at the capture; whether
  the pixel in front is the one on screen still depends on TM / TS and
  colour math. An overlap is not an error in
  itself — a scene puts its sprites in front of its ground — it is where
  to look; a test can assert the pairs a screen must not have.
- `--no-render` composes nothing, so it is refused with `--layer-shots`.

### A run that never looks at the screen (`--no-render`)

Composing the pixels of each scanline is more than half of what luna
does in a run (59 % of the instructions executed, measured on a game
checking its league tables). A run that only reads memory — a
`--peek`, an `--assert`, a `--peek-at` table over a whole season — pays
for a picture nobody opens. `--no-render` skips it:

```bash
luna state game.sfc --until-pc round_done --hit 14 --until-frame 600000 \
  --peek-at round_done --peek standings:#16 --peek-at-out league.csv \
  --no-render --out /dev/null
```

The machine is the same one: the compositor only reads the PPU, so the
cycles, the registers, WRAM, VRAM, OAM and CGRAM, and the sprite
evaluation behind the `$213E` overflow flags are computed as before. The
report says so with `"ppu": { "rendering": false, … }`, its only
difference. What reads the screen is refused on the command line
(`--screenshot`, `--screenshot-frames`, `--print-fbhash`,
`--native-res`), exit 2, rather than answered with a black frame.

### A run composes only the pictures it reads (`--render-all`)

Composing the pixels of each scanline is more than half of what luna
does in a run, and `--until-frame 3000 --screenshot a.png` reads one
picture out of 3000. So a run bounded by `--until-frame F` composes the
picture only on the frames an output reads: the last one (`--screenshot`,
`--layer-shots`, `--print-fbhash`, `--native-res`) and the frames of
`--screenshot-frames`, switched on and off at frame boundaries only, so
the frame that ends on a read frame is composed whole. The machine
never sees the difference (cycles, registers, memory, audio), and the
`--out` JSON, the PNGs and the hashes are byte for byte those of a run
that composed every frame; the JSON has no field derived from the picture
(`ppu.rendering` is `true` at the end).

A run whose read frame is not known in advance keeps every frame
composed: a bound in instructions (`-n`, no `--until-frame`),
`--until-pc` and `--then-frames`, `--input-at`. `--render-all` restores
that everywhere, to check a doubt or to compare, and `--no-render` keeps
its meaning (no picture at all):

```bash
luna state game.sfc --until-frame 3000 --screenshot final.png --out s.json
luna state game.sfc --until-frame 3000 --screenshot final.png --out s.json --render-all
```

### A frame boundary is one picture behind the memory

`--until-frame F` stops at the wrap back to line 0 of frame `F`. By then the
picture the run can capture is the one drawn during lines 1-224 of the
frame before, and the V-blank NMI (line 225) has already run: the game has
written the OAM, the PPU registers and the VRAM of the *next* picture. So in
one command, `--screenshot` shows frame `F-1`'s picture while `--peek` of
`OAM:`, `PPU:` and `VRAM:` (and of the WRAM the NMI updates) reads the state
that will draw frame `F`'s: the memory is one picture ahead of the capture.
Comparing a peek with a capture, or with a model indexed by frame, is wrong by
one frame unless that is known.

To read the state that drew the picture, stop where the picture is complete
and the NMI has not yet written anything: on the first instruction of the NMI
handler, with `--until-pc`. `--hit K` is the arrival at the end of frame
`K-1`'s picture, so the capture and the peeks are of the same state:

```bash
# A ROM whose NMI increments a counter and writes it as sprite 0's X.
luna state --force-mapper lorom --until-frame 30 --screenshot f30.png \
    --peek OAM:0:2 --peek 7E:0100:1 nmi_demo.sfc
#   OAM   1E 64    counter 1E  (X = 30)   -- but f30.png shows the sprite at x = 29..36
luna state --force-mapper lorom --until-pc nmi --hit 31 --screenshot p.png \
    --peek OAM:0:2 --peek 7E:0100:1 nmi_demo.sfc
# reached nmi ($00:8070), hit 31 -- frame 30, line 225
#   OAM   1E 64    counter 1E  (X = 30)   -- and p.png shows the sprite at x = 30..37
```

The stop at the NMI entry is a single instant, so the screenshot there is the
complete picture of that frame. `--peek-at nmi` gives the same state for every
frame of a run (`hit N` at frame `N-1`, line 225), one row per picture.

### Stopping on a routine, not on a frame

`--until-frame N` snapshots at a frame boundary (the wrap back to line 0,
after the V-blank NMI: the memory is one picture ahead of the screenshot,
see above). That is the right place
as long as the game finishes its work inside the frame. Once a game tick
spans two frames or more, the boundary almost always falls in the middle
of one: half of the objects updated, the other half not yet. Comparing
that state to a reference model compares nothing.

`--until-pc` stops where the *program* is instead: just before the first
instruction of a routine, the `--hit`-th time execution reaches it.
`--input` scripts stay indexed by frame.

```bash
# The state at the end of the third tick: both halves are in.
luna state --until-pc tick_end --hit 3 --peek half_a:2 --out /dev/null game.sfc
# reached tick_end ($00:8015), hit 3 — frame 8, line 260
# peek $7E:0010 +0002:
#   $7E0010  03 03
# The same instant by frame number is mid-tick:
luna state --until-frame 8 --peek half_a:2 --out /dev/null game.sfc
#   $7E0010  03 02
```

**Stopping where something happens, not at a number.** `--until-if`
adds a condition: the run stops at the first arrival where it holds. The
arrival number then comes out of the run instead of going into it, so a
check stays on the event when the game's logic moves it:

```bash
# The first tick where both halves read 3.
luna state --until-pc tick --until-if "{half_a} == $0303" --out - game.sfc
# reached tick ($00:8007), hit 1 where `{half_a} == $0303` held, arrival 4 — frame 9, line 225
#   (until_pc.hits_seen = 4, until_pc.matches = 1 in the JSON)
# The second tick where the score is non-zero.
luna state --until-pc tick --until-if "[score] != 0" --hit 2 --out - game.sfc
```

To capture a screen "N frames after" an arrival, say so in the same run
instead of finding the arrival first and running again to the frame:

```bash
# The picture 40 frames after the 6382nd arrival on matchDecide.
luna state game.sfc --until-pc matchDecide --hit 6382 --then-frames 40 \
    --screenshot end.png --layer-shots shots/
```

`until_pc` in the JSON keeps the frame and the line of the arrival; the
machine itself stands `N` frames later, as after `--until-frame`.
With `N` of 2 or more the search for the arrival composes no picture (over
half the work of a run); the last frames are rendered whole, and the picture
is byte for byte the one a second run to the same frame gives.

The condition is an expression in Mesen2's debugger language
([Expressions](mcp.md#expressions)), evaluated as an exec breakpoint's
just before the routine's first instruction:
- a label stands for its address, `[label]` reads a byte, `{label}` a
  word;
- the registers (`a`, `x`, `pc`…), `scanline` and `frame` are there;
- C's operators apply.

An expression that does not parse is a usage error (exit 2). One that
never holds is a miss like any other (exit 1), with the count of the
arrivals where it did:
`hit 1 where … held not reached by frame 600 (reached 97 time(s), 0 where it held)`.

The target is a label of the `.sym`, `label+N` (decimal, or `0x`-hex),
or `BANK:OFFSET` in hex; a label linked in `$00-$7D` also matches the
same code running in `$80-$FD` under FastROM. The frame and scanline of
the stop are printed and land in the JSON as `until_pc` — which also
answers *does this routine still start inside VBlank* (line 225 or
later; 240 with overscan). A routine that is not reached by
`--until-frame` (36000 frames without it) is an error: exit 1, with the
number of times it was reached.

`--peek-at` reads every `--peek` at **each** arrival, in one run of the
emulator — the samples a debug build of the ROM would have had to copy
into trace arrays, without the trace code and without its cost:

```bash
luna state --peek-at tick_end --peek half_a --peek half_b \
  --until-frame 14 --peek-at-out ticks.csv --out /dev/null game.sfc
# tick_end: reached 4 time(s) -> ticks.csv
cat ticks.csv
# hit,frame,line,half_a,half_b
# 1,2,260,01,01
# 2,5,260,02,02
# 3,8,260,03,03
# 4,11,260,04,04
```

`--poke-at` writes instead of reading: every `--poke` (`NAME=HEX` or
`BANK:OFFSET=HEX`, the `--assert` grammar — bytes in memory order, so a
16-bit `$0140` is `4001`) is written at the `--poke-hit`-th arrival on
the routine. It is for the branch a game does not reach by itself in a
test — the ball in front of a goal, a counter one step from its limit —
without test code in the ROM and without a save state that breaks at
every rebuild. On the same routine the order is: writes, then
`--peek-at` reads, then the `--until-pc` stop. A `--poke` writes WRAM
only (`$7E`/`$7F`, or `$0000-$1FFF` of banks `$00-$3F`/`$80-$BF`): any
other address (a PPU register, ROM) is refused before the run starts,
with the address and the rule in the message, exit 2, and the "poked N
value(s)" line counts the bytes actually written.

```bash
luna state --poke-at tick --poke-hit 2 --poke half_a=10 \
  --until-pc tick_end --hit 2 --peek half_a:2 --out /dev/null game.sfc
# poked 1 value(s) at tick hit 2 — frame 2, line 260
#   $7E0010  11 02
```

`--poke-at` may be given several times, for a state that takes two
writes at two moments — a flag set when the program starts, a position
set ninety ticks later. Each `--poke-at` takes the `--poke-hit` and the
`--poke`s that follow it, up to the next `--poke-at`:

```bash
luna state --poke-at main --poke skip_intro=01 \
  --poke-at tick --poke-hit 91 --poke ball_x=4001 --poke ball_y=3000 \
  --until-pc tick_end --hit 91 --out /dev/null game.sfc
```

With several `--poke-at`, a `--poke` in front of the first one, a
`--poke-at` with no `--poke` after it and two `--poke-hit` for the same
one are refused (exit 2).

The writes happen in command-line order, one `--poke` after the other
(and one `--poke-at` after the other when they share a routine and an
arrival): where two of them overlap, the last one given wins.

An arrival the run never reaches writes nothing, and that is an error
(exit 1).

Without `--peek-at-out` the rows are printed on stderr, one line per
arrival; either way they are `peek_hits` in the `--out` JSON. The two
options combine (`--peek-at tick_end --until-pc tick_end --hit 120`
samples 120 ticks and stops on the last). Neither can be combined with
a `--cpu-trace-from` / `--mem-trace-from` / `--dma-trace-from` /
`--superfx-trace-from`, which count instructions. In a `luna
test` manifest the same stop is a checkpoint's `at_symbol`
([Checkpoints](homebrew-ci.md#checkpoints--beforeafter-assertions)).

**The count is hex, and can say so.** `--peek pl_x:36` reads `$36` = 54
bytes, as the address beside a count is hex. Where a bare count also
reads as decimal, luna prints a note, since the read succeeds either way:

```bash
luna state --until-frame 60 --peek pl_x:36 game.sfc
# note: --peek pl_x:36 reads 54 bytes: a bare count is hex. Write pl_x:0x36 to say so, or pl_x:#36 for 36 bytes
luna state --until-frame 60 --peek pl_x:#36 game.sfc      # 36 bytes, no note
```

**A C `static` by the name you wrote.** A compiler that lets two source
files each own a `static` of the same name writes the file into the
label: OpenSNES emits `player_x.main` for `static u16 player_x` in
`main.c`. Where a label is accepted (`--peek`, `--assert`, the keys of a
`luna test` manifest, the `symbol` argument of the MCP tools), the bare
name stands for that label when it is the **only** `name.<suffix>` in the
table. A routine's own local labels (`loadBank.sound@loop` beside
`loadBank.sound`) do not count as candidates: `loadBank` is the routine. The
exact name always wins, and two candidates are refused by name rather than
picked:

```bash
# OpenSNES's dsp1_ground: `static … tab_ab` in main.c, `7e:2000 tab_ab.main` in the .sym.
luna state --until-frame 60 --peek tab_ab:8 dsp1_ground.sfc
# peek $7E:2000 +0008:
#   $7E2000  62 00 01 00 00 FE FE 55
# Their static_dup fixture: main.c and other.c each own a `static u16 k`.
luna state --until-frame 5 --peek k:2 static_dup.sfc
# error: --peek `k:2`: ambiguous symbol `k`: `k.main` ($00:00C3), `k.other` ($00:00C9) (write the full name) (and not BANK:OFFSET:COUNT: …)
```

`--srm-out` and `--srm-in` are the two halves of a **power-cycle test**:
run A plays and writes the battery RAM to a file, run B boots a fresh
machine from that file and checks that the save survived.

```bash
# Run A: play (add --input to reach a save), then keep what the battery would keep.
luna state --until-frame 600 --srm-out /tmp/save.srm --out /dev/null "game.sfc"
# wrote 8192 bytes of SRAM to /tmp/save.srm

# Run B: a new machine with that battery RAM; the first save byte is still there.
luna state --until-frame 2 --srm-in /tmp/save.srm --assert 70:0000=5A \
  --out /dev/null "game.sfc"
# loaded 8192 bytes of SRAM from /tmp/save.srm
# PASS $70:0000=5a
```

(`$70:0000` is where a LoROM cartridge maps its SRAM; a HiROM one has it
from `$20:6000`.) In a `luna test` suite the same pair is the manifest keys
`srm_out` / `srm_in`.

### Forcing an interrupt (`--inject-nmi-at`, `--inject-irq-at`)

A race between the main loop and an interrupt — a handler that fires
between two instructions of a routine that is not meant to be
interrupted — is won by luck on a frame and lost on another. These
options force the interrupt at a chosen instruction, so every
instruction of the routine can be tried in turn:

```bash
luna state --inject-nmi-at update_pos:5 --until-pc update_pos --hit 6 \
  --peek pos_x:2 --out /dev/null game.sfc
# injected NMI before update_pos hit 5 — frame 7, line 133
#   $7E0140  ..
```

`SPEC[:N]` is a routine (`.sym` label, `label+N`, `BANK:OFFSET`) and the
arrival counted from power-on, default 1; a bare `BANK:OFFSET` is an
address, so its arrival is written `BANK:OFFSET:N`. The interrupt is taken
**before** the instruction runs: the return address pushed on the stack is
the instruction's own, and the instruction runs after the `RTI` (so the
run reaches the same address once more, one more arrival). `label+N` aims
at the instruction N bytes in, which is how a sweep walks a routine:

```bash
for n in $(seq 0 14); do
  luna state --inject-nmi-at "update_pos+$n" --until-frame 120 \
    --peek pos_x:2 --out - game.sfc | jq -c '.peeks[0].bytes_hex'
done
```

The same injection gives the same machine every time (the whole `--out`
JSON is identical between two runs), so a sweep is reproducible.

This is **a synthetic extra edge, not what a console does.** The hardware
raises the NMI once per VBlank, while `RDNMI` stays set until read, and
never a second edge on the same frame; the VBlank NMI is not suppressed
by an injected one, so a frame can see two. Nothing else changes: `RDNMI`
(`$4210.7`) reads set as it would after a real edge, the `nmis_serviced`
and `last_nmi_frame` counters keep counting the real VBlank edges, and a
save state is unaffected. An IRQ is a single edge too: `TIMEUP` (`$4211`)
is not raised, so nothing holds the line afterwards.

Nothing is injected, and the run goes on (exit 0), when:

- **NMI** — `NMITIMEN.7` (`$4200` bit 7) is clear: `NMI not injected before
  … : NMITIMEN.7 clear, the NMI is disabled`.
- **IRQ** — the `I` flag is set: `… : I flag set, IRQs are masked`. The flag
  is read at the boundary, so an injection at the `CLI` itself is refused
  and one at the next instruction is taken; there is no extra
  one-instruction delay (ares' `irqLock` is not modelled, as for real IRQs).
- either — the CPU executed `STP`. A `WAI` is woken, as by a real interrupt.

An arrival the run never reaches injects nothing, and that is an error
(exit 1), as for `--poke-at`. The JSON gets the same `pokes` entry as a
`--poke-at`, with `inject` (`nmi` / `irq`) and `delivered`. The `luna test`
manifest takes `inject_nmi_at = "SYM:3"` and `inject_irq_at` (a string or a
list), where a refusal fails the test. `luna record`, `luna profile` and
`luna strict` take the same options. Coprocessor IRQs are out of scope.
Over MCP: [`inject_interrupt_at`](mcp.md).

### Where is the CPU, and how did it get there (`--call-stack`)

A snapshot gives a PC; `--call-stack` gives the chain of calls that led to
it. Tracking is off by default (it costs one opcode peek per instruction)
and starts with the run, so the stack holds the calls made since reset.
The array is ordered oldest first, each frame `{pc, from, kind, symbol}`:
the address entered, the address of the call, `jsr` / `jsl`, `interrupt`
(`BRK` / `COP`), `nmi` / `irq` (the instruction the interrupt cut in front
of is `from`), and the nearest label when a symbol file is loaded.

```bash
luna state --until-frame 120 --call-stack --out - "game.sfc" \
  | jq -c '.call_stack[-2:][]'
# {"pc":34316,"from":34228,"kind":"jsl","symbol":null}
# {"pc":34310,"from":34344,"kind":"jsr","symbol":null}   <- the innermost call
```

### What the SA-1 itself did (`--sa1-side-log`)

`--sa1-log` records the S-CPU touching the SA-1's registers.
`--sa1-side-log` records the other half of the conversation: what the SA-1
read and wrote, with the SA-1's own PC. Use both when one CPU is waiting
for a flag the other never sets.

```bash
luna state -n 2000000 --sa1-side-log /tmp/sa1_side.csv --out /dev/null "Kirby Super Star (USA).sfc"
# SA-1-side log written to /tmp/sa1_side.csv (24071 events)
head -2 /tmp/sa1_side.csv
# seq,sa1_pc,kind,reg,value
# 0,$00:8BF9,W,$2230,$00
```

Reads of I-RAM are not logged: an SA-1 spinning on a flag would fill the
file with them.

### Who wrote this register? (`--trace-writes`)

A palette entry comes out wrong and nothing in the game's own code
writes it. Rather than diffing `ppu.cgram` between two builds, record
every write to the CGRAM ports with its author — CPU instruction, DMA
burst or HDMA channel — and where in the frame it landed:

```bash
luna state --until-frame 120 --mem-trace writes.csv --trace-writes 2121,2122 game.sfc
# mclk_total,frame_ntsc,pc,addr,kind,value,line,hclock,blank,force_blank,origin,symbol
# 41822160,117,$00:8A31,$00:2121,W,$02,226,410,1,0,cpu,setPalette+0x11      <- CGADD = 2, in VBlank
# 41822168,117,$00:8A34,$00:2122,W,$1F,226,418,1,0,cpu,setPalette+0x14
# 42127540,117,$00:8C02,$00:2122,W,$00,12,1180,0,0,hdma1,waitVBlank+0x02    <- HDMA channel 1, line 12, mid-frame
```

The last column names the routine when a `.sym` is loaded (the one beside
the ROM, or `--sym`); it is empty without one.

The `hdma1` row at line 12 is the overwrite: an HDMA channel enabled
mid-frame whose table still points at stale data. A trace without
`--trace-writes` also keeps the interrupt markers, to place accesses in
time — `kind` `N` (NMI, at `$4210`) and `I` (IRQ, at `$4211`), which skip
the address filters; `--trace-writes` keeps writes only, markers
included in what it drops. The same stream is
available over MCP (`enable_mem_trace { offsets, writes_only }`), and a
`run_until_mem_write` / `bp_add mem` watchpoint fires on the DMA / HDMA
write too.

### Who wrote this into VRAM? (`--vram-writers`)

A tile sheet loaded a few hundred words too far lands on a tilemap. The
picture is wrong, a frame hash says so and nothing more, and the corrupt
words have to be looked for in the ROM by hand. `--vram-writers` records
every byte sent to `$2118/$2119` during the run and folds them by
**source**:

- for a DMA, the `.sym` label that holds the address the bytes were read
  from (a table in ROM, a buffer in RAM);
- for a CPU write to the port, the label that holds the instruction.

```bash
luna state --until-frame 800 --vram-writers writers.txt \
  --vram-writers-from 314 --out /dev/null game.sfc
# VRAM writers written to writers.txt (3 range(s), 1 overlap(s))
```

```text
# writes from frame 314
words          bytes  source        how  frames
$2000-$460F    19488  pitch_tiles   dma  314
$6800-$6AFF     1536  text_tiles    dma  318
$6800-$6FFF     4096  pitch_map     dma  320-790

overlaps: 1
$6800-$6AFF    768 word(s)  text_tiles (frame 318)  then  pitch_map (frame 320)
```

One line per range of contiguous words and per source, by address, with
the bytes written and the first and last frame. Then `overlaps`: one
line per pair of **different** sources that wrote the same words (here
a tile sheet that ran into the tilemap two frames before it) — the
lowest and highest shared word, how many are shared, and the frame each
source first wrote one. A map rewritten five hundred times by the same
table is no overlap; a tile sheet over that map is one line.

An overlap is not a fault by itself: a change of screen loads new tiles
over the old ones, and a status bar is drawn over its blank background.
The report shows; which pair is wrong is the reader's call.
`--vram-writers-from FRAME` leaves out the writes before a frame, to
keep one screen's loading out of the next one's report.

Without a `.sym` a source is a 256-byte page, `$BB:AA00`. A label is the
nearest one at or below the address: a DMA from a table with no label of
its own carries the name of the one before it. The JSON report carries
the same table under `vram_writers`. The option takes the DMA trace for
itself, so it does not combine with `--dma-trace`.

**What a scene really loads.** The report ends with the totals of the
window and the colours written to CGRAM (`$2122`, by DMA or by the port),
one line per range of entries and source:

```
vram: 3840 word(s) = 7680 byte(s) written, 9216 byte(s) counting rewrites
cgram: 96 colour(s) written, 192 byte(s) counting rewrites
#00-#5F      192  PalettesLoad  dma  312
```

The totals count distinct words and entries, so a ring rewritten ten
times counts once: that is the footprint, the figure for a memory
budget. The bytes "counting rewrites" are the traffic, what the bus
carried; do not read one for the other. Bound
the window with `--vram-writers-from FRAME` and `--until-frame`. In the
JSON: `vram_writers.totals` (`vram_words`, `vram_bytes`, `cgram_entries`,
`cgram_bytes`) and `vram_writers.cgram_rows`.

### Tracing a window of CPU execution

The CPU, memory and DMA traces **stop** once their `-max` cap is reached, so
aim them with `-from` rather than tracing from reset. (The coprocessor
traces — `--spc-trace`, `--sa1-trace`, `--superfx-trace` — are rings
instead: when full they drop their oldest half, so the file ends at the
last instruction executed.) Capture 50 000 CPU instructions starting 12 M
instructions in:

```bash
luna state -n 12050000 --cpu-trace /tmp/cpu.csv \
  --cpu-trace-from 12000000 --cpu-trace-max 50000 "Super Mario World.sfc"
head -3 /tmp/cpu.csv
# mclk_total,frame_ntsc,pc,a,x,y,sp,p,db,dp,e
# 317204990,887,$00:806B,$0100,$0000,$00FE,$01FF,$32,$00,$0000,0
# 317205014,887,$00:806D,$0100,$0000,$00FE,$01FF,$32,$00,$0000,0
```

The same capture is `enable_cpu_trace` / `take_cpu_trace` over MCP.

A trace covers the same span with or without scripted input: `--input`
and its siblings never move a `-from`, even one that falls before the
last press.

The window can also end on a frame: with `--until-frame`, every `-from`
starts where it is asked and the run still stops on that frame (a start
past it records nothing). To aim at frame `F`, read
`stats.instructions_executed` from `luna state --until-frame F --out -`
and pass it as the `-from`:

```bash
from=$(luna state --until-frame 600 --out - game.sfc | jq '.stats.instructions_executed')
luna state --until-frame 610 --cpu-trace /tmp/cpu.csv --cpu-trace-from "$from" game.sfc
# the CPU trace covers frames 600-610
```

### Mesen2's trace logger (`--trace-log`)

`--cpu-trace` writes registers as CSV, for a script. `--trace-log` writes
what Mesen2's Trace Logger writes to its file, for a person and for a diff
against Mesen2: one row per 65C816 instruction, with its disassembly, the
address it reaches and the value there, the registers, the flags, and
where the beam is (`V` the scanline, `H` the dot):

```bash
luna state -n 20000 --trace-log /tmp/trace.txt "Super Mario World.sfc"
head -4 /tmp/trace.txt
# 008000  SEI                            A:0000 X:0000 Y:0000 S:01FF D:0000 DB:00 P:nvMXdIzc V:0   H:48
# 008001  STZ $4200 [NMITIMEN] = $9C     A:0000 X:0000 Y:0000 S:01FF D:0000 DB:00 P:nvMXdIzc V:0   H:52
# 008004  STZ $420C [HDMAEN] = $9C       A:0000 X:0000 Y:0000 S:01FF D:0000 DB:00 P:nvMXdIzc V:0   H:59
# 008007  STZ $420B [MDMAEN] = $9C       A:0000 X:0000 Y:0000 S:01FF D:0000 DB:00 P:nvMXdIzc V:0   H:67
```

A row is what Mesen2 shows at the same moment: the registers before the
instruction, the beam once its opcode has been fetched, the value before
the instruction touches it (`= $9C`: a write-only register reads the data
bus, which carries the opcode just fetched). Labels and loaded symbols
name the addresses; `--trace-no-labels` writes them as numbers.

**`--trace-condition`** keeps only the instructions for which an
expression holds, in the [debugger's language](mcp.md#expressions). It
is checked at the opcode fetch (`address` is the instruction's), and
then on each access the instruction makes: the row is logged at the first
one it holds for, with the beam of that access. Every write to `INIDISP`
in the first 120 frames:

```bash
luna state --until-frame 120 -n 999999999 --trace-log /tmp/inidisp.txt \
  --trace-condition 'iswrite && address == $2100' "Super Mario World.sfc"
head -2 /tmp/inidisp.txt
# 008018  STA $2100 [INIDISP] = $00      A:0080 X:0000 Y:0000 S:01FF D:0000 DB:00 P:NvMXdIzc V:0   H:112
# 009385  STA $2100 [INIDISP] = $00      A:9380 X:00FE Y:007C S:01F9 D:0000 DB:00 P:NvMXdizc V:132 H:171
```

**`--trace-format`** lays the row out with Mesen2's tags. `[Tag]` writes a
value, `[Tag,N]` pads it to `N` characters, `[Tag,h]` writes it in
hexadecimal, `[Tag,Nh]` both:

| Tag | What |
|---|---|
| `Disassembly`, `ByteCode` | the instruction, its bytes (`$78` with `h`) |
| `EffectiveAddress`, `MemoryValue` | ` [$7E0010]` or ` [label]`; `= $12` |
| `A`, `X`, `Y`, `D`, `SP`, `DB`, `P` | the registers; `P` as `nvMXdIzc` with a width of 8, the set flags alone without, the byte with `h` |
| `PC` | the program counter |
| `Scanline`, `Cycle`, `HClock` | the beam: the line, the dot, the master clock in the line |
| `FrameCount`, `CycleCount` | the frame, the CPU cycles since power-on |
| `Align` | spaces up to that column of the line |

The default is Mesen2's:
`[Disassembly][EffectiveAddress] [MemoryValue,h][Align,38] A:[A,4h] X:[X,4h] Y:[Y,4h] S:[SP,4h] D:[D,4h] DB:[DB,2h] P:[P,8] V:[Scanline,3] H:[Cycle,3]`.

```bash
luna state -n 3 --trace-log /tmp/t.txt \
  --trace-format '[ByteCode,h] [Disassembly][Align,40]V:[Scanline] HC:[HClock] Cyc:[CycleCount]' game.sfc
# 008000  $78 SEI                         V:0 HC:194 Cyc:2
# 008001  $9C $00 $42 STZ $4200           V:0 HC:208 Cyc:4
```

The same trace logger answers over MCP (`trace_logger_start`,
`trace_logger_rows`, `trace_logger_stop`, see
[the MCP page](mcp.md#the-trace-logger)). To compare with Mesen2 itself,
`tools/mesen-trace-log.py` writes Mesen2's trace file of a ROM, headless,
and `tools/trace-diff.py` pairs the two files row by row (see
[the differential harness](../method/differential.md)).

### Coprocessor liveness and the DSP-1 handshake

`--superfx-trace` and `--sa1-trace` let a harness prove those chips ran;
`--dsp1-trace` closes the gap for the DSP-1 (µPD77C25). Note the two
distinct flags: `--dsp-trace` is the **audio** S-DSP, `--dsp1-trace` the
**cart coprocessor**.

```bash
# Liveness without any trace: state JSON carries the instruction count.
luna state "Super Mario Kart (USA).sfc" -n 5000000 --out - \
  | jq '.dsp1.instructions_executed'    # assert >= 1
# -> 41780039

# The command handshake. --dsp1-trace-ports is what makes it readable:
# the stock firmware idles in a two-instruction RQM wait loop, so a full
# trace spends its whole budget on idle spin before your command lands.
luna state "Super Mario Kart (USA).sfc" -n 5000000 \
  --dsp1-trace dsp1.csv --dsp1-trace-ports
# seq,kind,pc,opcode,value,a,b,dr,sr,rqm
# 0,W,$0004,$000000,$80,$0000,$00C0,$0080,$0400,0   <- command byte in
# 143,S,$0185,$000000,$00,$7FFF,$0000,$3400,$0000,0 <- poll: RQM clear, busy
# 195,R,$034D,$000000,$00,$003E,$0000,$0000,$9000,1 <- result byte out

# Drop --dsp1-trace-ports to see the microcode between the transactions.
```

On a port row `pc` is *not* a CPU address: it is where the DSP-1 microcode
was sitting when the CPU touched the port. That is the column that turns a
handshake into something readable — group by it and the firmware's structure
falls out. On the run above:

```console
$ awk -F, 'NR>1 {print $2, $3}' dsp1.csv | sort | uniq -c | sort -rn | head -5
  21462 R $038F
  21462 R $038D
  21462 R $038A
  21462 R $0387
  19224 S $0387
```

Four read sites hit an identical number of times is the firmware handing back
a four-word result, one word per site — and the `S` rows at `$0387` are the
CPU polling the same site until `RQM` comes up. An off-by-one in a command's
result length shows up here as a fifth site, or as one count that does not
match the others.

#### Command transactions

`--dsp1-trace-commands` groups that byte stream into one row per command —
the command byte, the input words it consumed, the output words it produced:

```bash
luna state "Super Mario Kart (USA).sfc" -n 5000000 \
  --dsp1-trace-commands dsp1_cmds.csv
# seq,cmd,name,pc,in_words,out_words,expected_in,expected_out,confidence,status,in,out
# 128,$02,Parameter,$0004,7,4,7,4,provisional,ok,$0880|$27A0|…,$0000|$FFB2|…
# 203,$0A,Raster,$0004,5,384,-,-,unbounded,unbounded,$FFB6|$8000|…,$05FF|…
```

Boundaries come from the **protocol** — an 8-bit (`DRC`) write opens a
command, and every word until the next one belongs to it — never from the
word-count table. The table only supplies the `expected_*` columns, so a
stale entry surfaces as `status=mismatch` on that single row, with both
counts side by side, while every other transaction stays correctly grouped.
That is deliberate: a word count is documentation, and documentation must
never be able to make an emulator look broken.

Read the two verdict columns together:

| Column | Meaning |
|---|---|
| `confidence` | `verified` (checked on hardware-grade traces) → `documented` → `provisional`. How much the `expected_*` figures are worth. |
| `status` | `ok`, `mismatch`, `unbounded` (open-ended output — observed length reported, nothing asserted), `truncated` (capture hit its cap mid-transaction), `unknown` (command not in the table). |

A `mismatch` on a `provisional` row is far more likely a stale table entry
than an emulator defect. A `mismatch` on a `verified` row is worth chasing.

### Audio-side visibility

Three views for driver debugging, when a WAV capture alone cannot say
what the SPC actually did:

```bash
# 1. Structured DSP state: per-voice registers + live decode state.
luna state game.sfc -n 3000000 --out - \
  | jq '.apu.dsp | {mvol_l, kon, dir, voices: [.voices[] | select(.keyed_on)
        | {index, srcn, pitch, envx, outx, envelope_phase}]}'

# 2. Peek ARAM directly — verify an uploaded driver image or the
#    $F0-$FF register page (hex offset:count, like a CPU-bus peek).
luna state game.sfc -n 3000000 --peek APU:0200:40 --peek APU:00F0:10

# 3. DSP register-write trace — the sequencing oracle: did the
#    KON/KOFF pulses reach the chip in the intended order?
luna state game.sfc -n 2000000 --dsp-trace dsp.csv
# spc_cycles,reg,name,value
# 159382,$6C,FLG,$20
# 159499,$5D,DIR,$0A      <- sample directory at $0A00
# 162748,$5C,KOFF,$FF     <- driver mutes every voice before setup
#
# spc_cycles is the SPC700 cycle of the write, counted from the start of
# the run: divide by 32 for the sample index in an --audio-out capture.
# The last column, frame, is the PPU frame number of the write.

# 4. Note events — one JSON line per note (a voice bit raised in KON),
#    registers read at the write, frame = PPU frame number:
luna state game.sfc --until-frame 3000 --dsp-events notes.jsonl
# {"frame":212,"spc_cycles":7311204,"voice":3,"srcn":165,"pitch":16161,"vol_l":127,"vol_r":-128}
```

**VRAM by word address.** `--peek VRAM:WORD:COUNT` reads the PPU's VRAM:
`COUNT` bytes starting at the **word** address `WORD` (hex, as `VMADD`
`$2116` takes it), low byte first — two bytes per tilemap entry. With
`--peek-at` it samples what the game shows each time a routine is
reached:

```bash
# Three tilemap entries of a status bar, at every game tick.
luna state game.sfc --until-frame 600 --peek-at tickEnd --peek VRAM:7340:6
```

In the JSON the entry's `space` is `vram` and its `addr` the word
address.

**The palette by colour index.** `--peek CGRAM:COLOR:COUNT` reads the
PPU's palette: `COUNT` bytes starting at the colour `COLOR` (hex, as
`CGADD` `$2121` takes it), two bytes per colour, low byte first. Where
`--assert-cgram` compares, this one shows:

```bash
# The sixteen colours of palette 1 (colours $10-$1F), 32 bytes.
luna state game.sfc --until-frame 600 --peek CGRAM:10:#32
```

The read stops at colour `$FF`. In the JSON the entry's `space` is
`cgram` and its `addr` the colour index.

**The PPU's own OAM.** `--peek OAM:OFFSET:COUNT` reads the 544 bytes the
picture is drawn from (the 512-byte low table, then the 32-byte high
table), `COUNT` bytes from the byte offset `OFFSET` in hex. It is not the
copy a game keeps in WRAM: a game whose OAM DMA failed, or ran outside
VBlank, leaves a sane copy in WRAM and a wrong screen, and only this read
shows the difference.

```bash
# The first four sprites as the PPU holds them, beside the game's copy.
luna state game.sfc --until-frame 600 --peek OAM:0:#16 --peek 7E:0200:#16
```

The read stops at byte `$21F`. In the JSON the entry's `space` is `oam`
and its `addr` the byte offset.

**The write-only PPU registers.** `--peek PPU:REGISTER:COUNT` reads
`COUNT` consecutive registers from the address `REGISTER` in hex, one
byte each, as the PPU holds the value the game wrote (no side effect, no
open bus). `PPU:2101:1` is OBSEL, `PPU:2100:1` INIDISP, `PPU:212C:1` TM.

```bash
luna state game.sfc --until-frame 600 --peek PPU:2101:1 --peek PPU:212C:2
```

Supported: `$2100` INIDISP, `$2101` OBSEL, `$2105` BGMODE, `$2106` MOSAIC,
`$211A` M7SEL, `$2123`-`$212B` (W12SEL, W34SEL, WOBJSEL, WH0-WH3, WBGLOG,
WOBJLOG), `$212C`-`$212F` (TM, TS, TMW, TSW), `$2130` CGWSEL, `$2131`
CGADSUB, `$2133` SETINI. The others are refused with that list, since the
PPU does not keep their byte: the VRAM, OAM and CGRAM ports, the
background bases and scrolls (`$2107`-`$2110`, stored decoded), the Mode-7
pairs, `$2132` COLDATA (kept per channel), and the read-only registers.
The JSON entry's `space` is `ppu` and its `addr` the register address.
All three work in `--peek-at` too.
