# Changelog

All notable user-facing changes to luna. Day-to-day development happens on
`develop`; a release is a tag `vX.Y.Z` on the `develop` commit that `main` is
fast-forwarded to (binaries attached by CI). Format inspired by
[Keep a Changelog](https://keepachangelog.com/).

## [Unreleased]

- fix(test): a checkpoint that only feeds inputs (no `values`, `ppu`, `gsu`, `dsp`, `delta` or `fbhash`) no longer bounds the beginning that manifests share: its inputs are compared as part of the event list. A manifest with any `delta` assert keeps every checkpoint as a read, since a `delta` measures against the previous checkpoint. On a suite whose manifests open with such a checkpoint at frame 35, sharing stopped at frame 34 and replayed 0.3 % less.
- perf(test): `luna test` plays the common beginning of manifests once. Manifests of the same ROM and machine (mapper, region, power-on RAM, firmware, ports) that press the same buttons for a while run as a chain, each resuming from the state the previous one took at the frame where their input parts (and before the first frame the manifest reads), with the `WDM` log, the Nocash text, the DMA tally, the pooled audio, the instruction budget and the input cursor carried with it. The lines, failure messages, hashes, `--report json` and exit code are byte for byte those of a run without it, with any `--jobs`; one stderr line (`prefix sharing: ...`) says what was shared. A manifest with a `[[poke]]`, `inject_*_at`, `input_at`, an `at_symbol` checkpoint, a `steps` bound, `srm_in` / `srm_out`, `[asserts.trace]`, `input2`, `mouse` or `superscope` runs alone, as before.
- feat(test): `luna test --no-share` runs every manifest from power-on on its own, as before.
- feat(ticks): `luna ticks --save-state-at N FILE` writes the machine state (the blob of `luna state --load-state` and the GUI slots) at the N-th tick, at the point of its line, just before the tick routine's first instruction; the record is byte for byte the same with or without it. A tick past the spec's `ticks` is refused (exit 2); a run that ends first writes no file (exit 1). MCP `record_ticks`: `save_state_at` and `save_state_file`.
- feat(ticks): `luna ticks --load-state FILE [--first-tick N]` resumes the record from such a state: the first line is that arrival, numbered N (default 1), the lines after it and the end line are those of the whole run. A state of another ROM or save-state version is refused (exit 2). What a state cannot say about the history before it is refused with the key named: a frame-clocked `input`, an `N+K` entry, an `input` not counting the tick routine's arrivals (or with `tick.if` / `start`), a `poke` on an arrival, `until.hit` above 1, an `every_frame` anchor before the state; `start` counts as reached, `srm_in` is not loaded. `--audio-out` and the pictures resume exactly, except that a picture drawn from the frame in flight when the state was saved is refused as it runs. MCP `record_ticks`: `resume_first_tick`.
- feat(ticks): `luna ticks --save-state-at N FILE` also writes `FILE.arrivals` (JSON, `format = 1`): the raw arrivals since power-on on every routine the spec names (tick, `on` pokes, the input clock, `start`, `until`), the `start` / `until` matches, the last pad masks, the `on` pokes already written and a fingerprint of the `tick` / `start` / `until` / `input.at` fragments, taken at the instant of the state, the saved arrival counted. `--load-state FILE` reads it, so a resumed record honours `[[poke]]` on arrivals, `until.hit` above 1, an `input` clocked by `at` on any routine, `tick.if` and `start`, and writes the lines of the whole run from tick N on; `--first-tick` defaults to the file's tick. A resume that names a routine the saving spec did not, disagrees on a fragment, or has a poke behind the state that the state never had is refused with the routine named. An input counted by frame and `N+K` entries stay refused; a state without the file resumes as before. MCP `record_ticks`: `resume_arrivals_file`. API: `TickResume.arrivals`, `TickArrivals`, `arrivals_path`.
- feat(state): `luna state --save-state FILE` writes the machine state at the end of the run, after the bounds and every other output.
- fix(api): `Emulator::load_state` forgets the routine arrival a watching run last reported, so a loaded state standing on a watched PC reports it.
- perf(test): `luna test` composes the picture only on the frames a manifest reads (a `at_frame` checkpoint's `fbhash`, the final frame), off between them and back on for the frame that ends on each, at frame boundaries only; the report, the failure lines and the measured hashes are unchanged. A manifest with an `at_symbol` checkpoint carrying an `fbhash`, a `steps` bound, or a picture read at frame 0 keeps every frame composed.
- fix(test): a manifest that errors (a `[[poke]]` on an unknown symbol, a missing key) no longer hides the others: every outcome computed is reported (lines, summary, `--report json`), the error is named (`ERROR <path>: ...` on stderr and an `errors` array in the report, with `errored` and `not_run` counts, additive), and the exit code is 2 even if another manifest failed an assert. With `--jobs`, the first error stops the workers from taking new manifests, so a broken suite fails in seconds, not after the whole corpus; `--update` never rewrites an errored manifest.
- feat(test): `luna test --render-all` composes the picture on every frame, as before.
- perf(state): `luna state --until-frame F` composes the picture only on the frames an output reads (the last frame for `--screenshot`, `--layer-shots`, `--print-fbhash`, `--native-res`; the `--screenshot-frames` ones), off between them and back on for the frame that ends on each, at frame boundaries only; the PNGs, the hashes and the `--out` JSON are byte for byte the same. A run bounded by `-n`, or watching a routine (`--until-pc`, `--then-frames`, `--input-at`), keeps every frame composed.
- feat(state): `luna state --render-all` composes the picture on every frame, as before.

## [1.45.1] — 2026-12-09

Hotfix of v1.45.0. `luna profile` named no routine a program links to run from RAM: every PC in RAM
had a `[code in RAM]` page row since e395063, so `--budget routine=N` said "never ran" on a Super FX game's
present routine (reported by OpenSNES, 2026-12-08). Nothing else changes.

- fix(profile): a routine the `.sym` links to run from RAM (a PC and its label in one of the `.sym`'s `[ramsections]`, as a Super FX game's present routine and its interrupt blobs in `$7E:FD00-FFFF`) is named again, with its local labels folding as elsewhere. v1.45.0 (and e395063 before it) gave every RAM PC a `[code in RAM]` page row, so `--budget gsu_present_step=…` said "never ran". Code copied to the stack or to free RAM at run time, in no section, keeps its page row.

## [1.45.0] — 2026-12-08

Accuracy and tooling release. The headline: a palette uploaded by DMA is now judged byte by byte
at its own clock, as ares and Mesen2 do, so `color_hicolor_1792` at HTIME 80 matches Mesen2
(101 910 pixels differ before, 0 after; 100 and 110 stay at 0). Still open, measured on HTIME
variants of the OpenSNES example against Mesen2, 114 688 pixels: 128 (the example's value) 3 438,
150 33 676, 175 25 404; the cause is the start of the DMA and the IRQ entry. The traces now cover
a scripted-input replay, `luna strict` has its R13, the live audio holds up on a saturated
machine, and `--power-on random` draws the PPU registers too.

- **BREAKING (a CLI behaviour that contradicted its documentation):** `--poke` at an address that is
  not WRAM was announced as done and wrote nothing; it is now refused before the run, exit 2.
- **BREAKING for scripts that rely on a `random` start:** `--power-on random[=seed]` draws the PPU
  registers (see below), so a ROM that never initialised them now starts from other values.
  `zero` and `ones` are byte-identical.
- chore(deps): `serde_json` 1.0.157 (RUSTSEC-2026-0649 and -0650, a `RawValue` read from a map and
  a nested one), `pin-project-lite` 0.2.19 (0.2.17 was yanked); `chrono`, reported unmaintained
  (RUSTSEC-2026-0543, no version to move to), is ignored in `deny.toml` with its reason: it is
  transitive (rmcp, schemars) and no luna crate names it.

- A DMA'd CGRAM (`$2122`) byte is gated and flushed at its own master clock, not at the burst's
  start: ares steps 8 clocks per byte and writes at the end of the slot (byte i at P + 8 (i + 1)),
  Mesen2 agrees. A palette upload that runs over the end of a picture line is now cut at the line,
  so the words that land on the next line from dot 22 (H 88) to dot 274 (H 1096) are redirected
  to the PPU's fetch like a CPU write, and the line it started on is drawn whole in the old
  palette. Cost unchanged (same end clock as the lump). Residual: the DRAM refresh is not in the
  fast-path beam (hdma_ares_audit row 20).
- `--power-on random[=seed]` now randomises the picture registers too, as ares does on power: the BG tilemap and character bases and tile sizes, the scrolls and their latches, the window selects, positions and logic, TM/TS/TMW/TSW, CGWSEL, CGADSUB, the fixed colour (COLDATA), MOSAIC, OBSEL and the VRAM/OAM/CGRAM data latches. A ROM that never sets one of them no longer passes by luck of an all-zero PPU. INIDISP stays forced blank, BGMODE's mode stays 0; `zero` and `ones` are byte-identical; a seed still gives the same RAM and earlier registers as before. No new option, no save-state change.
- fix(state): `--poke` (with `--poke-at`, also in `profile`, `record`, `strict`) at an address that is not WRAM (`$7E`/`$7F` or the low-RAM mirror) is refused before the run, with the address and the rule, exit 2; it used to print "poked N value(s)" and write nothing. The line now counts the bytes written. The MCP `poke_memory` and the API doc say that non-WRAM bytes are ignored and `written` counts only those that landed; `luna_api::wram_poke_index` tests an address.
- fix(state): with `--input` (and `--input2` …, `--mouse`, `--superscope`), `--cpu-trace`, `--mem-trace`, `--dma-trace` and `--superfx-trace --superfx-trace-from` covered only what came after the last scripted event: the traces were switched on once the script had been replayed, so the rest was missing, with exit 0, and a `--*-trace-from` inside the replay was pushed to its end. Each trace now starts at its instruction with or without input. The traces no longer disturb each other either, with or without input: a later `--cpu-trace-from` restarted the memory trace at its own start and switched the DMA trace on there. Under `--vram-writers`, a `--*-trace-from` also stepped to its start outside the script and ahead of the writers' capture; it no longer does. API: `Emulator::arm_trace_at`.
- fix(diff): `luna diff --sequence` no longer reports "the machine stopped before frame N" when one instruction (a long DMA) ran past a whole frame, as a boot upload can in PAL from `--from 1`: that frame number is left out and said, and the comparison gives its verdict.
- GUI: the frame-rate counter (*Settings → Video → Show FPS*) turns red and reads `slow` when the emulation runs below 97 % of the console's frame rate.
- fix(gui): live audio holds up when the emulator falls behind (a saturated machine). The sound ring is twice as large (8 192 samples), a dry ring now fades to silence in about 5 ms and waits until it has refilled instead of holding the last sample and resuming on the first one that arrives, and the frame limiter stops sleeping while the ring is nearly dry so the emulator catches up.
- `luna strict` gets **R13**, "a general DMA while HDMA is running": a DMA started by a write to `$420B` that begins while the picture is drawn (not `VBlank`, not forced blank) with at least one HDMA channel enabled (`$420C` non-zero). The snesdev wiki's errata of the 5A22 say that on version 1 of the chip a general DMA that finishes right before an HDMA transfer can crash it. An advisory: the condition is necessary, not sufficient, since luna models neither the chip revision nor the "right before" window (the source gives none). Reported once per (instruction, A-bus address of the first channel); read-only, frames are identical. Rule lists in the CLI, API and MCP now read R1-R6, R8-R13.
- fix(test): `luna test --update` rewrites the frame hashes of checkpoints written as an inline list (`checkpoint = [{ at_frame = 10, fbhash = "…" }]`). It reported them as updated and left the file untouched; a mismatching hash it cannot write is now an error (exit 2).
- fix(profile): code running from RAM (a `MVN` block move written to the stack by a `memcpy`) no longer folds onto the data label nearest to it, which made a 37 000-clock routine vanish under a variable and move to another when RAM grew. Each 256-byte page of RAM code is its own row, `[code in RAM] $7E:0E00`, and the JSON row gains `"wram": true` (CLI, MCP `take_profile`, `luna-api` `ProfileEntry::wram`). The low-RAM mirror counts as bank `$7E`.
- `tools/console-costs.py`: what the console charges, measured on luna with throw-away LoROM probes (no ROM needed): opcode fetch and data reads at each bus speed, `MVN` per byte, general DMA (setup and per byte), the multiplier and divider's wait, the DRAM refresh and the frame length. Every figure is the difference of two `luna state --until-pc` snapshots, so a change in the emulator moves it.
- GUI: second pass on the look. The debugger windows lay their panels out as cards on the window colour, with the accent on the active tab and on hover; section titles are semi-bold, table headings small and dim; the toolbar, status bar, main-window menus (Open ROM, Reload, Quit, Pause, Fullscreen, Step frame, Reset, screenshot) and the debugger's workspace menu carry Lucide icons, and the debugger window's title bar uses them. Register fields size to the font. Same line counts as before.
- GUI: a new look for the debugger windows and menus. Colours, radii, spacing and type sizes come from one set of tokens (`ui/theme.rs`); Inter (text) and JetBrains Mono (addresses, registers) are embedded (SIL OFL 1.1); the toolbar and status bar use Lucide icons (ISC). The release binary grows by about 2.2 MB. Licences in `NOTICE`.

## [1.44.0] — 2026-11-14

Second-opinion pass: the 26 OpenSNES example ROMs, luna `a029ef7` against Mesen2, one screen per
ROM, compared at native resolution. 25 are identical to the pixel. `color_hicolor_1792` differs
by 3 438 pixels (rows 20-211): the known, still open finding listed in the PPU scorecard row.
Not compared against ares in this release (no ares binary was available).

- fix(ppu): the 34-sliver time over drops only the overflowing sprite's rightmost slivers, as on
  hardware. The fetch runs back to front and each sprite left to right on screen, so the sprite
  that crosses the limit keeps its leftmost slivers; luna dropped it whole. A sprite at exactly
  x=256 now charges all its slivers to the budget (ares, Mesen2). Lines with more than 34 slivers
  can render differently.
- fix(profile): a ROM PC folds onto a label only through banks that show the same ROM byte, read
  from the cartridge's mapper. A 4 MB LoROM's code in `$82` was credited to a data table labelled
  in `$C2` (ROM bank 66, not 2), so the same function changed name between two builds depending on
  where the linker put the tables. HiROM, ExHiROM, Super FX and DSP-1 fold by their mapping; SA-1,
  S-DD1 and SPC7110 (banking that moves) and a table with no ROM keep the bank-only rule. Touches
  every symbol fold: `profile`, traces, disassembly, `symbol_for_addr`.
- `profile` frame series: `refresh_in_wai_mclk` (JSON `frame_series`, MCP `take_profile`, last
  column of `--frames-out`), the DRAM refresh that fell while the CPU was parked in `WAI` / `STP`.
  `idle_mclk + refresh_in_wai_mclk` is the time parked; `idle_mclk` keeps its meaning.
- docs: the PPU grade reads B+ (was A) until a hardware reference judges it; "pixel-exact" now says it agrees with the corpus reference PNGs, which are emulator captures of unverified provenance, and the open findings (`color_hicolor_1792` vs Mesen2 and ares, per-byte CGRAM gate, three unexplained PNG exceptions) are listed in the scorecard row.

- `luna race-sweep ROM --from SPEC --to SPEC --until-pc SPEC|--until-frame N --compare SPEC[:COUNT]`
  (`--kind nmi|irq|both`, `--hit`, `--warm-until-pc` / `--warm-hit` / `--warm-frames`, `--until-hit`,
  `--max-steps`, `--jobs`, `--json`, `--out`, `--fail-on-race`), MCP `race_sweep`, `luna-api`
  `Emulator::race_sweep`: forces an NMI or an IRQ before **each** instruction of a routine from one
  snapshot and compares the bytes you name with the run that was not interrupted. A trial is
  identical, DIFFERS (bytes listed), NOT TAKEN (injection refused: never counted as a pass), or END
  NOT REACHED (a hang or lost wake-up). Deterministic for any `--jobs`; exit 1 under `--fail-on-race`;
  the baseline is run twice from its snapshot and refused if it does not reproduce. What a shell
  loop of `--inject-nmi-at` runs did slowly and unreproducibly, from one in-memory snapshot.
  The baseline counts the interrupts the CPU takes in the window (`baseline_interrupts`: kind,
  `at_step`, `returned_at_step`): a window holding a real NMI is **refused** (exit 2), since every
  trial would add a second interrupt the hardware cannot give. `--allow-baseline-interrupt` (MCP
  `allow_baseline_interrupt`) runs it anyway: the addresses the baseline runs inside the real
  handler are NESTED (not run, never racy, do not fail `--fail-on-race`) and the report warns about
  the other trials.
- GUI *Emulation ▸ ● Record input* also writes the core's audio stream: stopping the recording
  saves `<name>.wav` next to the `.input` script (16-bit stereo, 32 040 Hz, the samples the S-DSP
  produced, before the host device and its pacing). Feed it to `luna audio-check`.
- `state --dsp-events` (and `take_dsp_notes`) read a note's `srcn`, `pitch` and volumes when the
  voice really starts (the end of the 5-sample KON delay) instead of at the `KON` write: a driver
  that writes `PITCH` a few cycles after `KON` no longer gives the previous note's pitch. New keys
  at the end of each JSON line: `start_spc_cycles`, `adsr1`, `adsr2`, `gain`; `frame` and
  `spc_cycles` still are the `KON` write's. A `PITCH` written later than the delay is not seen
  (use `--dsp-trace`). Trace only: the audio is unchanged.
- `luna audio-check WAV` (`--voices-dir`, `--region ntsc|pal`, `--json`, `--fail-on`, and every
  threshold by name: `--gap-floor`, `--gap-level`, `--gap-before`, `--gap-min-frames`,
  `--gap-max-frames`, `--gap-edge-ratio`, `--click-ratio`, `--click-floor`, `--sat-run`,
  `--voice-level`, `--voice-cut-samples`, `--voice-decay-ratio`), MCP `audio_check`, `luna-api`
  `audio_check`: an audio fault analyzer for the WAV of `state --audio-out` (and the per-voice
  files of `--voice-wav-dir`). It reports gaps (a hole in a sound that was playing), clicks,
  saturation and voice cuts, each with its nominal frame, time and measured numbers, as text or
  schema-1 JSON; exit 0 clean, 1 faults, 2 usage or I/O. Defaults tuned on the SPC700 corpus
  (clean) and a 41-title census (1 gap, no click, no clipping); the guide lists the census and
  what it cannot see (the host's resampling, a legitimate unlooped-sample cut).

## [1.43.0] — 2026-11-09

The S-DSP now steps once per SPC cycle, as ares and Mesen2 do, which settles
the PitchMod sound (listened to and accepted). `rmcp` moves to 3.9.0 for the
three advisories that had turned `cargo-deny` red. Two new tools for the
people who test on luna: forcing an NMI or an IRQ before a given instruction,
and two more `luna strict` rules. A stopped CPU (`STP`) or SPC700 (`STOP`) no
longer freezes the machine.

**Upgrading from 1.42.0:**

- **Save states of 1.42.0 are refused** (formats 10, 11 and 12 each changed the
  layout: the auto-joypad read, the stopped APU, the DSP phase). A script that
  keeps `luna state` files across versions must save them again; `luna state`
  itself computes its state on the fly and is unaffected.
- **Audio moves slightly**: four audio goldens were re-recorded (at most 99 LSB,
  under 0.03 % RMS), and `spc_pitchmod` plays on past its `STOP` instead of
  cutting out.
- **The SPC700, S-DSP and 65C816 grades read B+** until a hardware reference
  judges them (see the accuracy scorecard).

- **rmcp 3.1.1 → 3.9.0** (security: cargo-deny went red on `main` on three advisories, RUSTSEC-2026-0457 OAuth client SSRF,
  -0461 unbounded tool schema cache, -0462 unbounded response buffering; none is reachable from luna, which serves MCP over stdio
  only, but the audit gate is the contract). `ServerInfo` is deprecated for `ServerConfig` (same type). rmcp 3.9 no longer answers an
  `initialize` that asks for 2026-07-28 (it replies 2025-11-25): that version is stateless, a client states it in the `_meta` of each
  request, and the `ttlMs` / `cacheScope` hints follow from it. The protocol test now speaks it that way.
- **The S-DSP runs one pipeline step per SPC cycle, not 32 at once.** luna ran the 32 steps of a sample as one block when
  the SPC had spent 32 cycles, on the DSP registers as they stand at the end of that window, so a register written in the
  last cycles of a sample (phases 30-31) was seen by the sample being finished. ares (`DSP::tick()` between the 32 groups
  of `main()`, synchronised from `SMP::step`) and Mesen2 (`Dsp::Exec()` once per SPC bus access, before it) step the DSP
  on the cycle; EDL is latched at step 29, so an EDL write at phase 30 or 31 lands one sample later. Found on PitchMod
  (`MOV $F3,#$0F` at phase 30): the echo buffer sat one slot ahead of Mesen2's. New `Dsp::step_one` / `Dsp::step`;
  `Dsp::main()` stays as 32 steps for tests; the wait-state accesses step `SPC_SAMPLE_WAIT[ws]` times as in ares.
  **Audible, listened to by the owner (accepted 2026-11-09):** four of the `snes_test_roms` audio goldens were re-recorded (`spc_axel_f`, `spc_ffvii_prelude`, `spc_speech`, `spc_play_two_song`: at most 99 LSB, under 0.03 % RMS), and each fails on the previous block-stepped DSP (checked). `spc_play_two_song` now spans 7 s instead of 3 (it is mute for its first ~4 s, so the old golden hashed silence, peak 99 LSB), through a new `samples = N` option of `spc_test!`. `spc_pitchmod` is un-ignored with a 6 s golden. Measured on PitchMod (PAL both sides): the echo buffer equals Mesen2's slot for slot (27 253 ARAM bytes differed before). **Save-state format
  v12:** a v11 state is refused (the DSP phase is state; the 32-cycle accumulator is gone). `docs/luna_apu_gaps.md` #10;
  SPC700 and S-DSP grades stay B+.
- **`TnOUT` power on at `$F`, as on Anomie's and Mesen2's SPC700.** The three timer outputs (`$FD-$FF`) held 0 at power-on
  (ares zeroes stage 3 there; the snesdev wiki says 0); Anomie `spc700.txt:241` says "on power on, all three TnOUT have the
  value $F; on reset, they are $0" and Mesen2 `SpcTimer.h` starts `_output = 0x0F`, `Spc::Reset()` zeroing them. luna now
  does the same: `$F` in `Apu::new`, 0 after `Snes::reset`. A deliberate departure from ares, on the strength of Anomie,
  Mesen2 and a measurement: on PitchMod (PAL) the SPC700 instruction stream equals Mesen2's over 61 487 events (the first
  difference was `AND1 C,/$00FE.1`, a T1OUT read with timer 1 never enabled), the audible restart of voice 1 (`KON $02`) at
  1.72 s is gone and the waveform envelope tracks Mesen2's within about 1 %. With the S-DSP stepping above this closes the
  PitchMod sound parting (`docs/luna_spc700_gaps.md` #4). No save-state bump: the outputs were already saved. SPC700 and S-DSP grades stay B+.
- **Forcing an interrupt before an instruction**: `--inject-nmi-at SPEC[:N]` and `--inject-irq-at SPEC[:N]` (`state`,
  `record`, `profile`, `strict`), the `inject_nmi_at` / `inject_irq_at` keys of a `luna test` manifest, the MCP tool
  `inject_interrupt_at` and `luna_api::Emulator::inject_interrupt` / `inject_interrupt_at`. The NMI or IRQ is latched in
  the CPU at the instruction boundary of the N-th arrival, so it is taken before that instruction (the pushed return
  address is its own) and a race can be swept instruction by instruction, reproducibly. A **synthetic extra edge, not
  hardware**: the VBlank NMI still comes (a frame can see two) and `RDNMI` is raised as a real edge raises it. Refused
  with a reason, exit 0, when `NMITIMEN.7` is clear (NMI) or the I flag is set (IRQ); an arrival never reached is an
  error. No save-state change, no cost when unused.
- `luna strict` gets two rules, **R10** and **R11**: the early latch of `$2100` (INIDISP) and `$2133` (SETINI). A CPU
  write to `$2100` with bit 7 on the data bus and bit 7 clear in the value, or to `$2133` over a bus byte that differs in
  bit 1 or 6, while the picture is drawn. The source is the hardware tests of undisbeliever/snes-test-roms, not a
  reference emulator (neither ares nor Mesen2 models it); the SETINI exemption of `VBlank` and forced blank is a
  hypothesis. HDMA-driven writes are out of reach. `tools/fetch-undisbeliever-roms.sh` builds the test ROMs (pinned
  sources, not vendored) and `strict_undis` checks them, in CI; the Peter Lemon corpus (88 ROMs) raises neither rule; of 41 commercial ROMs, two raise R10, a few
  times each, and both are a long-addressed `sta.l $802100` (bank byte `$80` on the bus) in picture time: the very
  pattern the author's test names, so a finding, not a false positive. Rule lists in the CLI, API and MCP now read R1-R6, R8-R11.
- `luna strict` gets **R12**, "brightness 0 is not black on a console": `INIDISP` brightness 0 with the display on, over a
  picture that is not black, held for every picture line of one frame. A console draws such a picture faintly; luna, like
  ares and Mesen2, draws black. An advisory of a fidelity difference, not a hazard. The source is undisbeliever's
  `inidisp_brightness_0` hardware test, which names neither the level nor the console model, so none is claimed; the
  fetch script builds it and `strict_undis` checks that it raises exactly R12. A shorter run is deliberately not
  flagged: measured, a few lines at the top of a frame is what clean commercial ROMs do (22 of 42 files with any lit
  line, 4 with a whole frame: R12 fires on those four, and on none of the 88 Peter Lemon ROMs). Rule lists in the CLI,
  API and MCP now read R1-R6, R8-R12.
- A SPC700 that executes `STOP` no longer freezes the S-DSP and the timers, and the heuristic mailbox stub that took over
  `$2140-$2143` is gone. ares idles the stopped SMP core (`read(PC); idle()`), each idle cycle clocking the timers and
  the DSP, so only the core halts and the ports keep the last value the SPC wrote (the stub echoed the CPU's writes
  back). The `ApuStub` module and `Snes::apu_panicked` / `apu_stub_fallback` are removed. **Save-state format v11:** a
  v10 state is refused (the layout lost two fields). The audio goldens are unchanged (149/149); `spc_pitchmod`, which
  stays `#[ignore]`, now yields all its samples instead of stopping short. `docs/luna_apu_gaps.md` #8 and
  `docs/luna_spc700_gaps.md` #3 closed; the SPC700 and S-DSP grades were restored (A−, A), then held at B+ on 2026-11-09 with the 65C816's (A−), until a hardware reference judges them (the FXPak Pro bench comes first; the audit found no proof against a console). Save-state v11 refuses v10 states by design; checked with the partners: they call `luna state` (computed on the fly) and keep no luna state file.
- A stopped S-CPU (`STP`) no longer freezes the machine. Until now `STP` ended all time: `frame_count`, the PPU, the DRAM
  refresh, HDMA, the auto-joypad read and the APU stood still. ares loops `idle()` on it (each one a full 6-mclk step of
  the machine), so now the frames go on, `$4210` bit 7 rises at every VBlank, the NMI is latched and never serviced (ares' stopped loop is `L idle()`), and
  a frame lasts as long as under `WAI`. Frame-bounded runs (`step_until_frame`, `run --frames`, input scripts, the other
  CLI tools, MCP `step_until_frame`) finish their frame after an `STP`; instruction-bounded ones (`step`, `run_until_pc`,
  breakpoint runs) still end on it, except in the GUI, which now plays on (new `Emulator::set_run_through_stp`). The
  latch the stopped CPU keeps polling into is dropped by a reset. The golden suite is unchanged (CPUMSC keeps its reset). `docs/luna_65c816_gaps.md` row 7.
- The golden ROM suite now reads the reference PNG shipped with each test ROM and compares luna's stable picture with
  it at tolerance 0 (the hashes only said luna agreed with itself). 22 ROMs are pixel-exact, 21 are within one LSB (a
  named class: the reference's colour conversion differs, bounded at 1, provenance unverified), 12 are listed
  exceptions with a pixel ceiling and a reason that stays a hypothesis, and an exception that starts to match fails
  until promoted. The hi-res and interlace references are compared at the native 512x448 (`InterlaceRPG` is exact).
  A coverage test names every ROM of the corpus; the check is shown to go red on a flipped pixel and a faulted render.
  `Perspective.png` turned out to be a BMP under a `.png` name (read by hand). `docs/test_corpora.md` has the table.
- The settle-runner presses reset when a ROM ends on `STP` (CPUMSC: "Please Reset To PASS STP"); its golden changes
  (`5a64e306...` to `8e54d665...`): the old picture lacked the WAI PASS and the STP row, the new one matches the
  reference within 1 LSB. Test harness only, no emulation change.
- `ORACLE.json`: a versioned file (`schema: 1`) that CI writes from the real results of the gates (Tom Harte reports of
  the 65C816 and the SPC700, the golden ROM suite, the doc check), saying which oracles validated a commit, what is
  NOT proven (a fixed list) and the last commit that touched the CPU / APU core code, so a commit without a Tom Harte
  run can be read as inheriting the last run on the same core code. `tools/oracle-json.py` (stdlib only, with a local
  mode on run logs; tests in `tools/test_oracle_json.py`) produces it; the `tom-harte` workflow and `ci.yml` upload it
  as the artifact `oracle-json`. The harnesses are unchanged. See the guide, *Testing & validation*.
- `cargo test -p luna-apu` compiles and passes without `--all-features` (the unit tests need the SPC700 atomic
  oracle: now a dev-dependency). A new S-DSP unit test checks the counter trigger of all 32 envelope rates over a
  full 30720-step cycle against the hardware rule (period and offset rebuilt from ares `sfc/dsp/counter.cpp`), where
  the PCM goldens missed a wrong rarely-used rate: `COUNTER_OFFSET[2]` 1040 -> 1041 passed every gate before.
- Documented: `--until-frame F` stops at the wrap back to line 0, so `--screenshot` shows the picture of the
  previous lines 1-224 while `--peek` of OAM / PPU / VRAM reads the state the V-blank NMI has already written for
  the next picture, one frame ahead. The guide (*A frame boundary is one picture behind the memory*) and the
  `--until-frame` help say so and show how to get a capture and peeks of the same state: `--until-pc` on the NMI
  handler (`--hit K` = the end of frame `K-1`'s picture), measured on a hand-built ROM.
- `luna strict` rule **S1** (sprite tile never written) is judged on "drawn and never written", whatever the tile
  holds. It used to need a non-zero pixel, and the default zero power-on VRAM makes a never-written tile blank, so
  the rule was silent unless `--power-on random` was given. A ROM whose visible sprite draws a tile no write
  ever filled now exits 1 with no option. A tile written with zeros is still clean. S4 still skips a blank tile.

- The auto-joypad read is a sequence on the beam, as on the console and in ares and Mesen2. It begins at the
  first multiple of 256 master clocks at or after H130 of the first V-blank line, lasts 4224 master clocks
  (`$4212` bit 0 is set for that long), and fills `$4218-$421F` progressively: zeroed at the start, then one
  bit shifted in per 256 clocks, MSB first. A read of `$4218` inside the window sees a partial word (a power of
  two for a held button); luna used to copy the final value at V-blank entry and drop the busy flag three
  lines later. The NMI-to-busy phase and the busy duration therefore move. The save-state format is v10
  (the sequence position and the word being shifted in), and `luna-api`'s `joy1` / `joy2` are the live
  registers. `luna strict` has a new rule **R9**: a CPU read of `$4218-$421F` while `$4212` bit 0 is set (the
  value is a partial word; wait for the flag to fall). Known deviation, in `docs/luna_65c816_gaps.md` #6: the
  pad is captured at the first edge, where ares samples the port at every even counter.
- The guide and the reference docs state one Tom Harte figure, the measured one: 65C816 5,079,754 / 5,120,000
  states (40,000 states of the four `MVN`/`MVP` files are not run, 246 contradict the dataset by choice),
  SPC700 256,000 / 256,000. No more "100%" or "hardware truth": the vectors come from a software model, not
  a console. `tools/check-doc-drift.py` has a new `tomharte` check that parses the harness constants and fails
  on any other figure a doc cites.
- Four accuracy grades come down to **B+** (SPC700, S-DSP, DMA / HDMA, SA-1): each still carried an open
  (⚠️) row in its gap document, not yet checked against the references. The `grades` check now refuses an
  **A** or **A−** while a gap document the scorecard row cites has an open row.
- The Event Viewer is withdrawn (GUI panel, overlay, `Emulator::enable_event_capture`, `swap_frame_events`,
  `event_snapshot`, `event_config(_mut)` and the `EventViewerConfig` / `EventViewerEvent` / `EventCategory` /
  `register_name` types of `luna-api`) until it is rewritten clean-room: its source followed a GPL-3.0
  reference too closely. Nothing else depended on it: `--mem-trace`, `--dma-trace`, breakpoints and *mark*
  breakpoints (counted, never halting) are unchanged. Earlier entries below describe what then shipped.
- New top-level `NOTICE`: the ISC licence of ares and the inventory of the files that say they port code
  from ares or Mesen2, with each origin licence.
- A DMA that crosses the end of the `VBlank` loses what the console loses. Each byte of a one-block DMA
  is now written (or lost) on the line of its own slot, as ares and Mesen2 gate every `$2104` / `$2118/9`
  write: a 352-byte VRAM upload started on the last line of the frame keeps the ~140 bytes of that line and
  loses the rest, where luna used to write all 352 (and a burst started on the last picture lines lands
  from line 225, where luna used the last CPU write's stale gate). Bursts that cross no gate edge are
  unchanged. `luna strict` R1 now rises on the lost bytes, at their line. `--dma-trace` (and the MCP
  `take_dma_trace`) gives each byte its own line and dot and two new closing columns, `end_line` and
  `end_hclock`: where the burst ends and the CPU gets the bus back.
- Reading what the PPU holds: `luna state --peek OAM:OFFSET:COUNT` reads the PPU's own 544-byte OAM
  (not the WRAM copy: a missed or out-of-VBlank OAM DMA leaves a sane copy and a wrong screen), and
  `--peek PPU:REGISTER:COUNT` reads write-only registers as the PPU keeps them (INIDISP, OBSEL, BGMODE,
  MOSAIC, M7SEL, `$2123`-`$212F`, CGWSEL, CGADSUB, SETINI; any other is refused with the list). Both
  work in `--peek-at` (and its CSV) and the JSON `peeks`; `PPU:` is also a `luna ticks` / `record_ticks`
  zone (`OAM:` already was). New `Emulator::peek_ppu_register(s)` in `luna-api`.
- Audio rate: the S-DSP produces 32 040 Hz (`SPC_CLOCK_HZ / 32`, as ares and Mesen2), and every
  consumer now says so. One constant, `luna_apu::SAMPLE_RATE_HZ` (re-exported by `luna-api`), feeds the
  WAV header of `--audio-out` / `--voice-wav-dir` (was 32000), the printed durations, the
  `luna diff --audio` window clock, `record`'s ffmpeg `-ar` and the
  test WAV writer. The sample values are unchanged; durations and diff windows change by 0.125 %,
  and a WAV plays about 2 cents higher than before. Partners that calibrated on 32000 (window
  timestamps, durations, a pitch measured on a luna WAV) must recalibrate. The GUI resampler's input rate
  follows once the owner has listened to it (it moves the pitch by 2 cents). `docs/luna_apu_gaps.md` #9 closed.
- `luna strict` and `luna run --strict-hw`: VRAM provenance, two rules on the sprite tiles the picture
  draws. S1: the tile holds a non-zero pixel and no write ever touched it since power-on (its content
  is whatever the VRAM chips held, which a console does not define). S4: the tile was last written
  while `OBSEL` (bits 0-4) addressed the OBJ character data elsewhere than it does now. Each finding
  names the last write (`cpu`, `dma<n>`, `hdma<n>` or `poke`, pc, source, frame). Exit 1 on any
  finding; JSON key `vram_provenance`. MCP `enable_vram_provenance` / `take_vram_provenance`,
  `luna-api` `enable_vram_provenance` / `take_vram_provenance`. Observation only (frame hashes are
  unchanged). Limits: checked once per frame at the end of line 1, sprite visibility approximate,
  S1 per tile; the guide lists them.
- `luna test`: `[checkpoint.dsp]` reads the S-DSP registers at the instant of a checkpoint
  (`at_frame` and `at_symbol`), with the names and the comparators of `[asserts.dsp]` (same code),
  and the checkpoint failure lines (`` checkpoint@8 dsp.V3_SRCN: 0xA5 violates `eq 0x11` ``). The
  guide says how fine the instant can be: a frame boundary or a CPU routine's arrival, no
  millisecond offset in the manifest.
- `luna ticks --intervals RECORD` (+ `--over N`, `--csv FILE`, `--frame-cycles X`, `--cycle-hz HZ`),
  MCP `tick_intervals`, `luna-api` `tick_intervals`: the duration of each tick of a `tick-record`
  file, from one arrival on the tick routine to the next, in frames and milliseconds, with the
  mean, the longest tick and the ticks above N frames. A luna record converts by its header
  (`snes_master`, NTSC or PAL rate); a record in another `clock.cycles` unit (any producer of the
  format) is refused unless `--frame-cycles` gives the frame length, never guessed.
- `luna profile`: the output no longer reads `lag` as a tick duration. `lag` is a full frame (the
  NMI found the CPU running, not parked in `WAI`); the summary prints a `note:` saying so and
  naming `luna ticks --intervals`, and the help of `--frames-out`, `--max-lag-frames`,
  `--max-lag-run`, the `lag` field of the JSON and the guide say the same. No field, column or
  gate is renamed. New section in the guide: "The trap: `lag` is not the duration of a tick".
- `luna state --dsp-events notes.jsonl` (+ `--dsp-events-max`): one JSON line per DSP note,
  i.e. per voice bit a `KON` write raises, with the PPU `frame`, `spc_cycles`, `voice`,
  `srcn`, `pitch` (14 bits), `vol_l` and `vol_r` read from the voice registers at the write.
  The `--dsp-trace` CSV gains a last `frame` column, and the MCP `take_dsp_trace` events a
  `frame` field. `luna-api`: `DspWriteEvent.frame`, `DspNoteEvent`, `take_dsp_notes`.
  No save-state change (the trace is not part of the state).
- `luna cart-check --no-sram` (MCP `cart_check` `no_sram`) refuses any declared save RAM
  (SRAM size byte or a RAM/battery chipset code): `ERROR SRAM_DECLARED`, for cartridges that
  save nothing. Without the flag nothing changes. Every check now also prints
  `INFO REGION_DECLARED`, the video standard the country byte `$FFD9` declares (NTSC 60 Hz
  or PAL 50 Hz).
- `luna strict` takes the scripted input and pokes of `state`: `--input`, `--input2`,
  `--input-at`, `--poke-at` / `--poke-hit` / `--poke`, `--sym`. Menus, matches and
  GAME OVER screens can be played under the strict journal; a poke the run never
  reaches exits 2 instead of reporting a clean run.
- Hardware strict mode: `luna strict [--frames N] [--json] ROM`, `luna run
  --strict-hw` and the MCP tools `enable_hw_strict` / `take_hw_faults` list
  what a real console would have refused or corrupted and an emulator lets
  through. Rules: a VRAM, OAM or CGRAM write and a PPU memory read while the
  picture is drawn (R1-R4; `VBlank` from line 225, 240 with overscan, line 0
  still refused), a DMA or HDMA access in the blocked A-bus zone (R5) or
  between WRAM and `$2180` (R6), a manual `$4016` / `$4017` read during the
  auto-joypad read (R8). One line per distinct (rule, pc, address) with its
  count. The journal only observes: frame hashes are identical with and
  without it. Exit 0 = no fault, 1 = at least one, 2 = unreadable ROM. The
  rules are in `luna_core::hw_strict`; `luna-api` has
  `enable_hw_strict` / `take_hw_faults` / `strict_rules`.
- `luna cart-check [--json] ROM` (MCP `cart_check`): audits a ROM's header
  for a physical cartridge (repro board, flash) without starting the
  emulator. One line per finding, `SEVERITY CODE: message`: a copier header
  still on the file, a complement or checksum that is wrong, a size byte or
  image size a board cannot take (a non-power-of-two image is now a warning that names the power to fill to and asks for the completed image, ABCDEEEE for 2.5 MB in 4 MB; a LoROM above 2 MiB gets a BigLoROM note: banks `$40-$7D` / `$C0-$FF`, bank bit BA6, size byte `$0C` for 4 MB), a map byte
  that contradicts the header position, vectors outside `$8000..$FFFE`, a
  battery with no SRAM (or the converse), an unknown or unemulated chipset,
  a country byte with no video standard, an unprintable title. Exit 0 = no
  Error/Warn, 1 = at least one, 2 = unreadable file. The rules are in
  `luna_cartridge::audit` (re-exported by `luna-api`).
- `(direct,X)` in emulation mode with the low byte of `D` non-zero now wraps
  the pointer's high byte within the low byte's page, as ares, Mesen2 and
  the cputest ROM of gilyon/snes-tests (test 0027, passed on console) do:
  luna passes all 1609 tests of that ROM, where it failed the first one.
  The Tom Harte 65C816 dataset records a linear read on 246 of its
  5,080,000 cases; the gate lists them exactly instead of hiding them.
- `luna state --vram-writers` also records the colours written to CGRAM
  (`$2122`, by DMA or by the port) and ends with the totals of the window:
  distinct VRAM words and CGRAM entries written, and the bytes counting
  rewrites. JSON: `vram_writers.cgram_rows` and `vram_writers.totals`. It
  tells what a scene really loaded, over `--vram-writers-from` to
  `--until-frame`.
- `luna ticks`: `[shots] every_frame = true` with `from_tick` and `count`
  writes one picture per frame (`f000001.png`, ...) instead of one per tick,
  from the frame the anchor tick falls in; `native` gives 512x448 whatever
  the mode. `--audio-out FILE.wav` (MCP `record_ticks`: `audio_out`) writes
  the sound of the same frames, not from power-on, at a rate that makes it
  last `count` / 60.0988 s. Incoherent combinations are refused (exit 2) and
  `[shots]` needs `ticks` or `every_frame`. The end line gains `images`.
- `luna ticks --compare A B` compares two `tick-record` files and reports the
  first tick where a zone differs (zone, byte offset, both bytes), with the
  ticks compared and diverging; ticks are paired by `t`, never by the clock.
  `--csv` lists every differing zone of every tick, `--zone` restricts the
  comparison, a shorter or cut-short record is reported, and the exit code
  is 0 identical, 1 diverging, 2 not comparable. The MCP tool
  `compare_ticks` is the same comparison; `luna-api` has
  `compare_tick_records`.
- `luna record --raw <FILE|->` writes the bare picture — raw RGB, 512 dots
  wide, no strip, timeline or sheets — to a file or to stdout, with the sound
  as PCM in a file of its own (`--raw-audio`) and the size, rate and sound
  rate said as JSON on stderr, for any program that reads raw video.

## [1.42.0] — 2026-11-01

Mesen2's trace logger arrives for the 65C816, and `luna ticks` records
the state of a game at every tick, in a format two emulators can share.
A few CLI traps are closed.

**Upgrading from 1.41.0:**

- **Save states stay at version 9:** a state saved by 1.41.0 loads.
- **`luna state` exits 1 when a `--peek` cannot be read** (an unknown
  symbol, a bad spec), where it exited 0 with `error` in the JSON. The
  JSON is still written; a script that tolerated the old exit code
  should read the `error` field instead, or expect the 1.
- **The 65C816 disassembly is written as Mesen2 writes it** (see
  *Changed* below): a script that compares disassembly text may need
  its expectations updated.

### Added

- **Mesen2's trace logger, for the 65C816** (Mesen2 parity roadmap D4a).
  One text row per instruction, in Mesen2's format and with Mesen2's
  default: the disassembly, the effective address and the value there,
  the registers, the flags, the scanline and the dot. A format of
  Mesen2's tags (`[Disassembly]`, `[A,4h]`, `[Scanline,3]`,
  `[Align,38]`…) lays the row out otherwise; a condition in the
  debugger's language keeps only the instructions it holds for, at their
  opcode fetch or at one of their accesses. Rows are taken where Mesen2
  takes them (once the opcode fetch has ended), and the effective
  address comes from running the instruction on a copy of the CPU, as
  Mesen2 does. Compared with Mesen2's own trace file on 4.5 million rows
  of the PeterLemon CPU tests: the text is the same on every row, and so
  is the beam wherever the two emulators agree.
  - `luna state --trace-log <file>`, with `--trace-format`,
    `--trace-condition` and `--trace-no-labels`, writes Mesen2's trace
    file (the 24-bit PC, two spaces, the row).
  - MCP: `trace_logger_start` (format or Mesen2's format options,
    condition, labels, indentation, file), `trace_logger_rows` (the last
    rows of the 30 000 kept) and `trace_logger_stop`.
  - `tools/mesen-trace-log.py` writes Mesen2's trace file of a ROM
    headless, through Mesen2's native core; `tools/trace-diff.py` pairs
    two trace files row by row and says what differs.

- **`luna ticks`: a record of the game's state at every tick.** A spec
  (TOML) names the routine that starts a tick and the memory zones to
  read; `luna ticks` writes them at every arrival on it, just before its
  first instruction, as JSONL in the `tick-record` format (version 1): a
  header, one line per tick, an end line. Zones are raw bytes in memory
  order with the byte order in the header, so a record from luna and one
  from another emulator in the same format pair tick by tick, whatever
  the speed of each. A start point, conditions in a portable part of the
  debugger's language, pokes at a tick (a random seed) or at an arrival
  on a routine since power-on (past the menus), one or two input scripts
  counted in arrivals and pictures at chosen ticks are optional. Anything
  doubtful in the spec — an unknown key or symbol, a zone on the I/O
  registers or on unmapped memory, a condition outside the portable
  part — refuses it before the run (exit 2). `--schema` prints the
  format's JSON Schema.
  - MCP: `record_ticks` takes the same spec as JSON and returns the
    record, from the current state.
  - Rust API: `Emulator::record_ticks`, `Emulator::resolve_address` (the
    `symbol+N` / `BANK:OFFSET` keys every front-end takes) and
    `Emulator::arrival_holds`.

- **`luna state --then-frames N`**: with `--until-pc`, run `N` more frames
  after the stop, then take the screenshot, the `--layer-shots`, the
  peeks and the JSON as usual. One run per screen instead of two (one to
  find the arrival's frame, one to capture); `until_pc` keeps the frame
  and the line of the arrival.

- **`luna state --voice-wav-dir <DIR>`**: one WAV per S-DSP voice,
  `voice0.wav` to `voice7.wav`, taken apart from the mix — each voice's
  output after its envelope and its left / right volume, before the main
  volume, the echo and the `FLG` mute — and sample for sample aligned with
  `--audio-out`. For following a piece of music voice by voice instead of
  on the mix. `Emulator::set_voice_capture` / `take_voice_samples` in
  luna-api. Sixty seconds are kept unless `--voice-wav-seconds N` (up to
  3600; about a megabyte of memory per second) says more.

- **`luna ticks`: `until` and the battery RAM.** `until = { symbol, hit, if }`
  ends the record on an arrival on another routine and records it as the
  last tick (`end.reason` `until`; `ticks` becomes a maximum), to record a
  whole match up to its result. `srm_in` / `srm_out` load and keep the
  battery RAM around the run, as `luna state --srm-in` / `--srm-out`.
  Also in MCP `record_ticks`.

### Fixed

- **`luna state`: a `--peek` that cannot be read fails the run.** An unknown
  symbol or a bad spec used to print `error` (in the JSON, or as a CSV
  cell with `--peek-at-out`) and still exit 0; the exit is now 1.
- **A PC in ROM folds onto its mirror's label, never onto a RAM label.**
  An SDK that assembles under `.BASE $80` labels its code `80:xxxx`, while
  the vectors run it through bank `$00`: `luna profile` credited
  `jml NmiHandler` at `$00:8248` to the highest RAM label of bank `$00`
  (`oamQueueEntry`, `00:1520`), 28 KB away. The label lookup (`profile`, the
  traces, the listing, `--vram-writers`) now looks, for an address in ROM, in
  the banks that mirror it (`$00-$3F` / `$80-$BF` / `$40-$7D` / `$C0-$FF`) as
  well as its own, and skips RAM labels; with no ROM label before it, the
  address goes to its 256-byte page row.
- **A writes-only memory trace keeps no NMI/IRQ marker.** The markers skip
  the address filters (they are for placing an access in time), and also
  skipped `writes_only`, so they counted against `max_events`: 200 ticks
  of a game gave 11 387 events for about 200 writes. `--trace-writes` and
  MCP `enable_mem_trace { writes_only }` now keep writes only, as their
  documentation said.
- **`[asserts.values]` warns when a bigger symbol is compared by its first
  byte.** A symbol the `.sym` sizes at 3 bytes or more, given no `width`,
  is compared on one byte (or two when the bound needs it), which a test
  of a 16-bit field inside a struct does not mean; luna prints a warning
  once per key. `width = 1` says it is meant and silences it.
- **A bare name for a `static` routine is no longer ambiguous with its own
  local labels.** `--until-pc loadBank` was refused when the `.sym` held
  `loadBank.sound` and `loadBank.sound@loop`, `loadBank.sound@done`…
  (WLA-DX writes a routine's local labels as `routine@label`): the labels
  of a routine that is itself a candidate are not candidates. Two routines
  of that name stay ambiguous, named.
- **A run to a frame boundary ends on the frame that completed, whole.** A
  step that runs past the frame wrap — a general DMA spanning the boundary
  runs its whole length in one step, for instance a 64 KB VRAM clear — left
  the next frame's first rows drawn over the old frame's last ones, so
  `luna state --until-frame N`, `--then-frames` and `--screenshot-frames`
  (and the GUI, for a frame) showed a picture no screen ever showed. The
  completed picture is now kept until the next frame draws over it and
  shown at a frame stop (`Emulator::present_completed_frame`): the readers
  return it, and go back to the live buffers, which the next frame's rows
  were never taken from, as soon as the machine runs on. Found
  by comparing a port with Mesen2 pixel for pixel: one frame of fifty
  differed, and it was this.
- **Two 65C816 edge cases in emulation mode**, found when the
  `SingleStepTests/65816` suite corrected them (2026-10-15/16): `JSR
  (a,x)` pushes its return address without wrapping in page 1 (from
  `S=$0100` the second byte goes to `$00FF`), and a `(d,x)` pointer whose
  low byte sits at `$FF` of a page-aligned direct page reads its high
  byte at the start of that page (both as ares and Mesen2 do).
  The test datasets are pinned to an upstream commit
  (`tools/fetch-tom-harte.sh`, `tools/fetch-tom-harte-spc700.sh`).

### Changed

- **The 65C816 disassembly is written as Mesen2 writes it**, in the
  Debugger window, the MCP `listing` and `disasm_cpu` and the trace: the
  accumulator forms are bare (`ASL`, `INC`, not `ASL A`, `INC A`), `PEA`
  is an immediate (`PEA #$1234`), `PEI` a direct-page operand
  (`PEI $10`), and a block move has no space (`MVN $00,$7E`). The other
  252 opcodes were already written the same.
- **The CPU's registers read their value in Memory Tools and the memory
  tools of the MCP**: `$4210`-`$421F` and the DMA registers as a read
  returns them, without its side effects, and a write-only register the
  data bus, as Mesen2 peeks them (they read 0 before, except the DMA
  registers). The PPU's and the APU's (`$21xx`) still read 0, as in
  Mesen2.

## [1.41.0] — 2026-10-24

The GUI gets Mesen2's Memory Tools and Memory Search windows, which
close the memory lot of the Mesen2 parity roadmap (D3). The guide had a
full pass against the code: the pages that described the SA-1, the
PPU's sprite fetch, the SPC700 clocking or the MCP results as they were
before earlier fixes now say what luna does.

**Upgrading from 1.40.0:**

- **Save states stay at version 9:** a state saved by 1.40.0 loads.
- **Nothing changes on the command line or in MCP:** a script or a
  manifest that ran on 1.40.0 runs unchanged.

### Added

- **GUI: Memory Tools and Memory Search windows, Mesen2's.** *Debug →
  Memory Tools* shows any memory as hex and text, coloured by the
  accesses (with their fade), code / data, labels, frozen bytes and
  breakpoints; edits with undo, freeze, Find (hex with `?`, text through
  a `.tbl`, integers, with code / data / access filters), Navigate to,
  `.dmp` import / export, Add to Watch, Edit Label, View in Debugger.
  *Debug → Memory Search* is the cheat finder on any memory, with a
  sortable table of candidates, their counters and a live Match column.
  API: `memory_view`, `memory_tooltip`, `memory_find`,
  `memory_navigate`, `memory_edit` / `memory_undo`, `memory_import`,
  `memory_dump_name`, `memory_behind`, `bus_address`, `TextTable`.

### Fixed

- **Documentation, checked against the code.** The MCP page gave the
  wrong shape for `run_until_break`, `take_wdm_log` and `memory_kinds`;
  the state JSON page missed `layers`, `labels_loaded`, `cgram` peeks,
  `until_pc.matches` and the `cpu` keys; the `luna test` JSON report has
  five counters, not four; `--dma-trace` has no `hclock` column. The
  subsystem pages (PPU, APU, SA-1, Super FX, S-DD1) and the accuracy and
  determinism pages were brought to the code.
- **`luna test --help`** says what `--update` rewrites (the checkpoints'
  `fbhash` and the memory blocks too), and the `--peek` `space` of
  `luna state --schema` lists `vram` and `cgram`.

## [1.40.0] — 2026-10-21

The GUI gets Mesen2's Debugger window, for the 65C816 and for the
SPC700: the code listing built from a code log, the Status pane,
labels and comments (`.mlb`, ca65 `.dbg`, bass `.sym`), watches, the
call stacks, and a workspace per ROM, all of it reachable through MCP
too. Mesen2's access counters, write freezes and Memory Search come
with it, through the API and MCP. `luna state --layer-shots` shows each layer alone and which
of two overlapping layers is in front; the GUI shows hi-res frames on
their 512 columns. `luna bench` runs in parallel and calls a missing
firmware by its name, and a negative control over commercial ROMs runs
before every release.

**Upgrading from 1.39.0:**

- **Save states stay at version 9:** a state saved by 1.39.0 loads.
- **`luna --version` and the MCP `serverInfo` read `1.40.0+<commit>`**
  (`-dirty` when built from modified code): a script that compares the
  whole string to `1.40.0` should compare the part before `+`.
- **Call stack frames name their interrupt** (`kind`: `nmi`, `irq`,
  `interrupt`), and the IRQs taken now appear in it.
- **`absolute_address` of an I/O register** returns
  `{kind: "SnesRegister", offset}` where it returned `null`.
- **`luna bench`:** a title whose firmware is missing comes out 🔑
  firmware, no longer ❌ bug; `.SFC` / `.SMC` files are now scanned, so a
  corpus may count more titles.

### Added

- **`luna state --layer-shots DIR`: each layer alone.** The compositor
  keeps BG1-BG4 and the sprites apart while it composes the frame, line
  by line, so each `<layer>.png` is the same instant as `--screenshot`,
  HDMA and mid-frame writes included; transparent where the layer shows
  nothing. The run lists every pair of layers that both show a pixel,
  with the count, the box around them and each patch of touching pixels
  on its own, and which of the two is in front there (`a_in_front`,
  `b_in_front`: the PPU's priority order, pixel by pixel). The `--out`
  JSON carries them as `layers.overlaps`. `--layers bg2,bg3,obj` restricts it. API:
  `set_layer_capture`, `render_layer_png`, `layer_overlaps`. Asked for by
  the game, to find two elements biting into each other without looking.
- **Debugger labels and comments, Mesen2's way.** A label names bytes of
  a memory (a ROM offset, work RAM, an I/O register), not a bus address,
  so it shows at every mirror; it may carry a comment, and a comment may
  stand alone. The SNES and SPC700 register names are there by default
  (`INIDISP`, `DMAP0` … `NTLR7`, `CPUIO0`…). A Mesen2 `.mlb` next to the
  ROM (`<rom>.mlb`, else `<rom>.sfc.mlb`) loads with it (`rom.labels_loaded`).
  Disassembly lines carry `label` and `comment`; expressions, breakpoint
  conditions and every tool taking a `symbol` read labels after the
  `.sym`'s own names. MCP: `label_set`, `label_remove`, `label_list`,
  `labels_import`, `labels_export` (the `.mlb` Mesen2 reads back).
- **`SnesRegister`**, the memory of the I/O registers (`$2000-$2FFF`,
  `$4000-$4FFF` of the system banks), as in Mesen2: `memory_kinds` lists
  it and `read_memory` reads it without side effects.

- **A code log for the debugger** (`enable_code_log`, `code_flags`,
  `code_flags_at`, `spc_code_flags_at` in `luna-api`): which bytes the
  65C816 and the SPC700 ran as instructions, with which widths, where
  calls, interrupts and jumps landed, and what was decoded ahead of what
  ran, kept by memory and offset as Mesen2's listing knows code. Off
  unless asked for (about 7 % slower on Super Mario World while on).
- **The debugger's code listing** (`listing`, MCP and `luna-api`), as
  Mesen2's Disassembly pane draws it: the whole address space of the
  65C816 or the SPC700, the logged code disassembled with labels,
  comments, function separators, the address each instruction would reach
  now from the live registers and the value there (`[$7ECBAA] = $2525`),
  what is not code collapsed into `unidentified` / `unmapped` blocks bank
  by bank. Mesen2's options: `data` / `unidentified` shown as `.db` rows,
  memory values, jump labels, lower case. MCP: `enable_code_log`,
  `listing`. The CPU crates gain `effective_address` and a
  `disassemble_named` that writes far targets in full or by name.
- **What the debugger window's panes show**, in `luna-api`, as Mesen2
  lays them out: watch values in its formats (`watch_value`: `, H2`,
  `, S`, `, U`, `, B`, `[addr, count]`, hex / decimal / binary styles, its
  error texts), Go To (`goto_address`: a label, bare hex, an expression),
  Go To All (`goto_all`: terms split at spaces and capitals), Find and
  Find All Occurrences in the listing (`listing_find`,
  `listing_find_all`), the function list from the code log
  (`functions`), the label list per CPU (`label_rows`) and the call stack
  as its pane reads (`call_stack_rows`: `label ($XXXXXX)`, `[nmi]`,
  `[irq]`, `[bottom of stack]`). MCP: `watch`, `goto`, `goto_all`,
  `find`, `find_all`, `functions`, `debugger_status` (the Status pane:
  registers, pending interrupts, PPU position, the stack).

- **The Debugger window** (GUI, *Debug ▸ Debugger*), Mesen2's for the
  65C816, laid out as its default: the code listing with its gutter
  (breakpoints, the PC), margin, optional byte code, tinted blocks,
  scrollbar over the whole space, find box and context menu; the Status
  pane (registers and flags editable while paused, interrupts, stack, PPU
  position); Labels, Functions, Find Results, Controllers tabs; Watch,
  Breakpoints, Call Stack; Go To, Go To All, Break In, Run to Scanline,
  label, comment, breakpoint and Find All dialogs; Mesen2's shortcuts;
  File ▸ Workspace imports and exports. Steps run on the emu thread and
  Break ends a long one.
- **The SPC Debugger window** (GUI, *Debug ▸ SPC Debugger*), Mesen2's
  for the SPC700: its listing, its Status pane (registers, PSW flags, the
  stack), Labels, Find Results, Watch, Breakpoints, its steps. When a CPU
  stops, the window of that CPU comes forward. API: `step_spc` (into, over
  a `CALL` / `PCALL` / `TCALL` / `BRK`, out after a `RET` / `RETI`, a
  `step` hit on the SPC700) and `set_spc_register`; MCP: `step_kind` and
  `set_cpu_register` take `cpu: "spc"`. The SPC700's call stack too
  (`enable_spc_call_stack`, `spc_call_stack`, `spc_call_stack_rows`;
  MCP `enable_call_stack {cpu: "spc"}`, `spc_call_stack`), shown in the
  window's Call Stack pane: `CALL`, `PCALL`, `TCALL`, `BRK` push a
  frame, `RET` / `RETI` pop it.
- **Labels from ca65 / cc65 `.dbg` and bass `.sym` files**, read as
  Mesen2 reads them for a SNES cartridge (from a clean-room description
  measured on Mesen2, its sample files kept as test fixtures): `.dbg`
  symbols placed by their segment (program ROM by output offset, RAM
  through the memory map, an `rw` segment with an output offset as SPC700
  code), with their size and the comments of the source files; bass
  `AAAAAAAA name` lines through the memory map, registers included. Next
  to the ROM they load in Mesen2's order: `.dbg` (which then stands for
  the others), `.sym`, `.mlb`. `load_label_file` (API), `labels_import
  {path}` (MCP) and *File ▸ Workspace ▸ Import labels* (GUI) read a file
  by its extension. SDCC `.cdb` and ELF are not read: Mesen2 has no SNES
  reader for them.
- **A debugger workspace per ROM**, as Mesen2's: the labels set, the
  breakpoints (condition, mark, state), the watches and the Debugger
  window's settings, in `<settings>/debugger/<rom name>.json`, restored at
  the next load of that ROM over its `.mlb`. API: `workspace`,
  `apply_workspace`, `workspace_file`, `rom_file`; MCP: `workspace_save`,
  `workspace_load` (same file as the GUI).

- **A build says what it was made from**: `luna --version` and the
  version the MCP server announces (`serverInfo`) read
  `1.39.0+<commit>`, with `-dirty` when the code differed from that
  commit (`luna_api::VERSION`); the plain version without git. The guide
  says which binary a project's MCP runs (*Which luna a project's MCP
  runs*).

- **Access counters, Mesen2's.** Per byte of every memory: how many
  reads, writes and code reads (opcode and operands), and the master
  clock of the last of each, counted on the byte an access lands on, so
  every mirror shows the same counts. The 65C816, both buses of a DMA,
  the PPU ports (VRAM, OAM, CGRAM) and the SPC700 count; the S-DSP and
  the coprocessors do not. A reset or a state load zeroes them. On Super
  Mario World at frame 120 the counts of touched bytes equal Mesen2's in
  every memory. API: `enable_access_counters`, `access_counters`,
  `reset_access_counters`, `master_clock`; MCP: the same names.
- **Memory Search, Mesen2's.** A cheat finder over any memory: every
  address a candidate, narrowed filter by filter on 1, 2 or 4-byte values
  (signed or not) against the previous search, the previous refresh, a
  value or the value at an address, with six operators and undo. Rows
  carry the value at the previous refresh, a preview of the next filter
  and the access counters. API: `mem_search_start`, `mem_search_filter`,
  `mem_search_undo`, `mem_search_refresh`, `mem_search_rows`,
  `mem_search_count`; MCP: the same names. `search_begin` /
  `search_refine` are unchanged.
- **Write freezes, Mesen2's.** A write through a frozen CPU-bus or SPC700
  address is dropped, so the byte keeps its value: the CPU's and the
  DMA's writes (a register's side effects too), by address, mirrors not
  included; on the SPC700 ARAM is left unchanged. A debugger's write
  still lands. Kept across a reset or a state load. API:
  `set_write_freeze`, `write_freezes`, `write_frozen`; MCP:
  `freeze_writes`, `frozen_writes`. `freeze_add` still writes its value
  back every frame.
- **`luna bench --jobs N`: the corpus in parallel.** Up to N ROMs at once
  (0 = one per CPU), each in its own emulator; the progress lines, the
  report and the bug files are the same, in the same order, as a serial
  run. The 41-title local corpus goes from 85 s to 15 s. Asked for by
  OpenSNES, whose `luna test --jobs 0` already ran the same corpus in 14 s.
- **`tools/commercial-negative-control.sh`, before every release.** Runs
  `luna bench` and the DMA oracle (`[asserts.dma] unsafe_writes = 0`) over
  the local commercial corpus: ROMs written by professionals, so an alarm
  there is almost surely luna's. `profile --budget` is left out on
  purpose, since commercial games really do lag. Proposed by OpenSNES, who
  lean on the same control to tell a luna false positive from an SDK
  defect.

### Changed

- **The GUI shows hi-res frames on their 512 columns.** A frame with a
  row in Mode 5 / 6, pseudo-512 or interlace is shown, filtered and
  captured at 512 × twice its rows, as Mesen2 does, instead of the blend
  of each dot's two halves on 256 columns, which broke the strokes of
  text written in hi-res. API: `render_display_rgba` (`DisplayFrame`).
  A state loaded keeps the native and layer captures and `--no-render`
  the session had asked for. Reported by the game.
- The call stack (`--call-stack`, `call_stack`) records the IRQs taken,
  not only the NMIs, and names them: a frame's `kind` is `nmi` or `irq`
  for an interrupt, `interrupt` for `BRK` / `COP`. A step that took an
  interrupt no longer also counts the instruction it cut in front of.
- `absolute_address` of a register address (`$00:2100`, `$80:4300`…) is
  now `{kind: "SnesRegister", offset}` instead of `null`, so an
  expression's `:` and a watch's `memaddress` give the register.
- **`luna bench`: a missing firmware is the verdict, 🔑, whatever the CPU
  does next.** A DSP-1 title without `dsp1b.rom` used to come out ❌ bug,
  since its inert chip leaves the CPU looping on a black screen; that
  loop is the consequence, not a luna defect, so a gate refusing only ❌
  could not tell "the CI lacks the chip" apart. The firmware line now
  heads the findings. Reported by OpenSNES (their nightly bench, run
  39567752990, `dsp1_ground.sfc`).
- **`luna bench` takes `.SFC` / `.SMC` too**: the extension match ignores
  case, as `luna test` already accepted a manifest naming such a file.

## [1.39.0] — 2026-10-18

The debugger takes Mesen2's: conditions in its expression language,
marks, break sources, step over / out / by scanline or frame, forbid
ranges, and breakpoints and watchpoints on every CPU of the console and
its cartridges — the 65C816, the SPC700, the SA-1, the Super FX and the
DSP-1 — and on VRAM, CGRAM, OAM and ARAM. The GUI gets Mesen2's video
filters, each matching its picture to the pixel. And the 5A22's
multiplier and divider now take their time. This release also carries
the two fixes prepared as 1.38.1, which was never published.

**Upgrading from 1.38.0:**

- **Save states are version 9:** a state saved by 1.38.0 is refused with
  the version mismatch message.
- **A routine that reads `$4214-$4217` too soon after `$4203` / `$4206`**
  now gets the value in progress, as on the console: a test that passed
  with no wait may fail, and the frames of such a ROM can move.
- **DSP-1 LoROM boards** without save RAM, or with more than 1 MB, have
  their chip where the board puts it.
- **A count of arrivals on a routine** (`--hit N`, `--peek-at`,
  `--input-at`, `at_symbol`, `luna profile --until-pc`) that was one
  ahead because an interrupt fell on the watched instruction is now
  exact: such a value recorded with 1.38.0 moves by one.
- Everything else is new: options, MCP tools and parameters, result
  fields.

### Added

- **`--until-if`: stop, check or poke where a condition holds.**
  `luna state --until-pc tick --until-if "[score] != 0"` stops at the first
  arrival on the routine where the expression (Mesen2's debugger language)
  holds; `--hit N` takes the `N`-th such arrival, and the JSON's
  `until_pc.hits_seen` / `matches` give the arrival it stopped on and how
  many held. In a manifest, `until_if` on an `at_symbol` `[[checkpoint]]`
  fires at the first arrival after the checkpoint before it where the
  condition holds (so it can follow numbered checkpoints), on a `[[poke]]`
  at the first since power-on; the report's `symbol_checkpoints[].arrival`
  names the arrival.

- **Step over, step out, by scanline, by frame.** `Emulator::step_kind`
  runs one of Mesen2's steps: into, over (a `JSR` / `JSL` whole, back at
  the same stack depth), out (until the routine returns through `RTS` /
  `RTL` / `RTI`), a scanline, a frame, or N instructions / scanlines /
  frames ("break in N"). A breakpoint or break source met on the way stops
  it first. MCP: `step_kind`.

- **Forbid ranges** (Mesen2's forbid breakpoints).
  `Emulator::bp_add_forbid(cpu, memory, lo, hi)` (MCP: `bp_add {kind:
  "forbid"}`) marks a range of a CPU's code where it does not halt: while
  the instruction running starts there, that CPU's breakpoints,
  watchpoints and BRK / COP / WDM / STP sources let the run go on. A
  condition limits it; marks, steps and the NMI / IRQ / scanline sources
  are not affected. On the 65C816 the range can be in the memory the
  address resolves to (`SnesPrgRom`, `SnesWorkRam`, `SnesSaveRam`).

- **DSP-1 breakpoints.** The NEC uPD7725 takes the same:
  `bp_add_exec_on(BreakCpu::Dsp, byte)` on a program ROM byte (the word
  × 3, as in Mesen2), `bp_add_watch(MemoryKind::DspDataRam, …)` on the
  microcode's data RAM reads and writes, conditions in `ExprCpu::Dsp`
  (`a b tr trb rp dp dr sr k l m n sp pc`, memory operators on the
  program ROM). MCP: `cpu: "dsp"`, `memory: "DspDataRam"`, `eval {cpu:
  "dsp"}`.

- **Super FX breakpoints.** The GSU takes the same: `bp_add_exec_on(
  BreakCpu::Gsu, pc)` at `PBR:R15`, `bp_add_watch(MemoryKind::GsuMemory,
  …)` on its data accesses (ROM buffer, RAM, plot cache), conditions in
  `ExprCpu::Gsu` (`r0`-`r15`, `sfr`, `pbr`, `rombr`, `rambr`, `srcreg`,
  `dstreg`). MCP: `cpu: "gsu"`, `memory: "GsuMemory"`, `eval {cpu:
  "gsu"}`.

- **SA-1 breakpoints.** `Emulator::bp_add_exec_on(BreakCpu::Sa1, pc)` and
  `bp_add_watch(MemoryKind::Sa1Memory, …)` stop a breakpoint run with the
  SA-1 frozen: at the start of the instruction for an exec breakpoint,
  after the accessing instruction for a watchpoint. Conditions are
  evaluated in the SA-1's own context (`ExprCpu::Sa1`: its registers, its
  bus). `Sa1Memory` reads the SA-1's bus in `read_memory`. Every hit now
  carries the `cpu` it fired on, and an SPC700 hit is an `Exec` / `Read` /
  `Write` like the others. MCP: `bp_add {kind: "exec", cpu: "sa1"}`,
  `memory: "Sa1Memory"`, `eval {cpu: "sa1"}`; `run_until_break` reports
  `cpu`.

- **SPC700 watchpoints.** `bp_add_watch` on `SpcMemory` (its bus),
  `SpcRam` (ARAM, the `$F0-$FF` registers left out) or `SpcRom` (the IPL
  ROM, reads) watches the SPC700's data accesses, its code fetches left
  out. The SPC700 stops just after the access, in the middle of its
  instruction if need be, as Mesen2 does; `pc` is the instruction's
  address. MCP: `bp_add {kind:
  "mem", memory: "SpcRam"}`, `symbol` then an ARAM label.

- **VRAM, CGRAM and OAM watchpoints.** `Emulator::bp_add_watch` (MCP:
  `bp_add {kind: "mem", memory: "SnesVideoRam" | "SnesCgRam" |
  "SnesSpriteRam"}`) watches a PPU memory's reads and writes through its
  ports, by the CPU or a DMA, at the address the PPU actually uses
  (VMAIN's remap, the picture-time redirects). A VRAM read is the word the
  read buffer fetches. The hit's `space` names the memory and `dma` says
  whether a DMA made the access; a condition sees that address and byte.

- **SPC700 breakpoints.** `Emulator::bp_add_spc_exec` (MCP:
  `bp_add {kind: "spc_exec"}`) stops a breakpoint run with the SPC700 at
  the start of an instruction, as Mesen2 does. Its condition (Mesen2's
  language, SPC700 registers and bus) is checked inside the APU at that
  instruction start, so one that does not hold leaves the timing
  untouched. `bp_list` gives each breakpoint's `cpu`.

- **Break sources: BRK, COP, WDM, STP, NMI, IRQ, a scanline.** Besides the
  registered breakpoints, a run stops, as chosen, before a `BRK`, `COP`,
  `WDM` or `STP` runs, on the first instruction of the NMI or IRQ handler
  (Mesen2's "run to NMI / IRQ"), or when the PPU reaches a scanline. The
  hit's `kind` names the source and its `id` is `BREAK_SOURCE_ID`. API:
  `set_break_sources` (`BreakSources`); MCP: `set_break_sources`.

- **Conditional breakpoints and marks.** A breakpoint takes a condition in
  Mesen2's expression language and fires only when it holds (`x == 5` on
  an exec breakpoint, `value & $80` on a watchpoint, where `value` and
  `address` are the access). A *mark* breakpoint puts a mark on the Event
  Viewer and lets the run go on. Every watchpoint match of an instruction
  is now checked, not only the first, and a DMA cycle says it is one
  (`isdma`). The hit count counts firings. API: `bp_set_condition`,
  `bp_set_mark`; MCP: `condition` and `mark` on `bp_add`, shown by
  `bp_list`.

- **Debugger expressions in Mesen2's language.** `luna_api::expr` parses
  and evaluates the language of Mesen2's breakpoint conditions, watches
  and trace filters: literals, the registers and flags of the 65C816 or
  the SPC700, `scanline` / `hclock` / `frame` / `nmi` / `irq`, `.sym`
  labels, `[byte]` / `{word}` / `#long` reads and `:` offsets, C
  operators and precedence, Mesen2's 64-bit arithmetic and final clamp.
  It reproduces Mesen2's results on 87 reference cases, quirks included.
  `Emulator::evaluate` (a watch), `compile_expression` +
  `evaluate_expression` (a condition against an access); MCP `eval`.

- **Every memory by one name, as Mesen2 names it.** `luna_api::MemoryKind`
  covers the CPU and SPC buses, ROM, work RAM, save RAM (SA-1 BW-RAM
  included), VRAM, OAM, CGRAM, ARAM, the IPL ROM, the S-DSP registers, the
  SA-1's I-RAM, the Super FX RAM and the DSP-1's program, data ROM and
  data RAM. `Emulator::read_memory` / `write_memory` / `memory_size` /
  `memory_kinds` reach them without side effects (a CPU-bus address goes
  to the memory behind it, never through the bus), and
  `absolute_address` names the memory and offset behind a bus address as
  the mapper's banking selects it. MCP: `memory_kinds`, `read_memory`,
  `write_memory`, `absolute_address`. The first lot of the Mesen2 parity
  roadmap (`docs/mesen2_parity.md`).

- **`--input-at`: an entry `N+K:` presses K frames after the N-th
  arrival.** A screen that opens ignores a button already held, so a
  press on the arrival that opens it is lost; `--input-at screen_open
  --input "3+30:0x8000,3+36:0"` presses 30 frames after the third screen
  opened, however long it took to appear. Each entry fires once, after
  its own arrival. The joypad scripts of `luna state`, `luna profile`,
  `luna record` and a manifest with `input_at` take it; without a
  routine to count on, `N+K` is refused (exit 2).
  `InputScript::extend_after` and `input::parse_pad_script_after` carry
  it in `luna-api`.

- **GUI: Settings → Video → Video Size, Video Filter and Aspect Ratio,
  as in Mesen2.** Video Size (1x … 10x, `Alt+1` … `Alt+0`) sizes the
  window to a whole multiple of the picture; Aspect Ratio offers Mesen2's
  seven choices (square pixels by default, NTSC 8:7, PAL 11:8, Auto by
  region, 4:3, 16:9, a custom ratio); Video Filter offers Prescale 2x …
  10x, Scale 2x … 4x, LCD Grid, NTSC (blargg, at Mesen2's default
  settings), xBRZ 2x … 6x, HQ 2x … 4x, 2xSai, Super2xSai, SuperEagle and
  bilinear interpolation, each giving Mesen2's pictures to the pixel (HQx
  as Mesen2 computes it on 64-bit ARM, the same on every machine in luna).
  The copyleft filters are rewritten from their algorithms, MPL-2.0 luna
  taking in none of their code. NTSC (Bisqwit), NES-only in Mesen2, is
  listed greyed out.
  `luna_api::video` holds the filters and the ratios,
  and `Emulator::region` the cart's region.

- **`luna record`: a run as a small video, a text timeline and contact
  sheets.** `luna record game.sfc --from-frame 300 --count 3600 --out
  demo` writes `demo.mp4` (H.264 + AAC, the picture at twice its size,
  3 to 5 MB a minute), `demo.md` (when the picture moves, holds or goes
  off, when the pad changes, the sound second by second) and
  `demo-1.png` … (one labelled picture per second). The video is for
  eyes and for the models that take one; the text and the sheets are for
  the ones that do not. A strip under each picture of the video carries
  its frame number, the time and the buttons held. The video is encoded
  by the `ffmpeg` of the machine, held to `--video-kbps` (500);
  `--no-video` writes the rest without it. `--sheet-every` spaces the
  pictures of the sheets, `--ffmpeg` names the encoder. It is driven
  like a `state` run: `--input`, `--input2`, `--input-at`, `--poke-at` /
  `--poke-hit` / `--poke`, `--sym`.

- **`fbhash` in a `[[checkpoint]]`.** A frame hash taken at a fixed
  frame shows whichever tick the game has reached by then, so a faster
  compiler moved the hash of a picture that had not changed. On an
  `at_symbol` checkpoint, `fbhash` is the picture of the first frame that
  begins after the arrival — every line of it drawn after the routine
  was reached, wherever in the frame that was. The run is not delayed:
  the hash is read as that frame completes, and `frames` must reach two
  frames past the arrival. On an `at_frame` checkpoint it is the picture
  at that frame. `luna test --update` records these hashes as it does
  `asserts.fbhash`; `--report json` lists them in `checkpoint_fbhashes`.
  A manifest error with `render = false`.
- **`luna state --poke-at` is repeatable.** A state that takes two
  writes at two moments (a flag set at `main`, a position set ninety
  ticks later) needed two runs or test code in the ROM. Each `--poke-at`
  now takes the `--poke-hit` and the `--poke`s that follow it, up to the
  next one: `--poke-at main --poke skip_intro=01 --poke-at tick
  --poke-hit 91 --poke ball_x=4001`. The JSON report gains `pokes`, one
  entry per `--poke-at`; `poke` stays, and is the first of them. A
  command line with one `--poke-at` reads as before, in any order.
- **`luna profile --poke-at`, `--poke-hit`, `--poke`.** A game with a
  menu starts its match only after a choice, and a profile window then
  measured the menu; `luna state` and the manifests could write the
  choice at an arrival on a routine, `luna profile` could not. It takes
  the same three flags, with the same meaning and the same grouping:
  `luna profile game.sfc --poke-at main --poke skip_menu=01 --from-frame
  316 --until-frame 400`. The report carries `pokes`; an arrival the run
  never reaches is an error, exit 1.
- **`--peek CGRAM:COLOR:COUNT`.** `luna state` reads the palette as it
  reads VRAM: `COUNT` bytes from a colour index (as `CGADD` takes it),
  two bytes per colour, low byte first — `--peek CGRAM:10:#32` is
  palette 1. `--assert-cgram` compared; nothing showed. With `--peek-at`
  it samples the palette at every arrival on a routine.
- **`luna state --screenshot-frames A..B[/K] --screenshot-dir DIR`.**
  One PNG per frame of a range, written as the run crosses it, instead
  of one run from power-on per picture (72 runs of several minutes
  became one of five seconds on the case that asked for it). Each file
  is `frame_NNNNNN.png`, byte for byte what `--until-frame N
  --screenshot` writes. Repeatable, with its own step per range; needs
  `--until-frame`.
- **`luna state --vram-writers PATH`, with `--vram-writers-from
  FRAME`.** Who wrote what into VRAM over a run: every byte sent to
  `$2118/$2119` is folded by source — the `.sym` label a DMA read from,
  or the routine that wrote the port — into ranges of words, then one
  line per pair of different sources that wrote the same words. A tile
  sheet loaded over a tilemap is one line there; a frame hash only said
  the picture had changed. The JSON report carries the table as
  `vram_writers`.
- **`--no-render` on `luna state` and `luna profile`.** Composing the
  picture is over half the work of a run (59 % of the instructions
  executed on the case measured), and a run that reads memory never
  opens it. `--no-render` leaves the pixels uncomputed: the same
  cycles, registers, WRAM, VRAM, OAM, CGRAM and `$213E` sprite flags,
  in about half the time (6.1 s to 2.9 s on that case). The report
  carries `ppu.rendering`. An option that reads the screen is refused
  with it, and the API (`Emulator::set_rendering`) returns an error
  from every picture reader rather than a stale frame. In a `luna test`
  manifest the key is `render = false`, an error next to
  `asserts.fbhash` or `screenshot`.
- **`gsu.ms0_at_21mhz` in the state report.** A Super FX program that
  sets the fast multiplier (CFGR bit 5) and 21 MHz (CLSR bit 0) together
  ran without a word, though the manual forbids the pair and the console
  may multiply wrong. The counter is the number of `MULT`, `UMULT`,
  `FMULT` and `LMULT` run that way; products stay exact, since no source
  says which ones the console gets wrong. Usable in `[asserts.gsu]`.
- **`symbol`, last column of the `--mem-trace` CSV.** The nearest label
  at or below the PC of each access when a `.sym` is loaded, empty
  otherwise: `--trace-writes` now names the routine that wrote. A reader
  that takes columns by position is unaffected; one that compares the
  header line is not.
- **`rom.board_note`, and a warning at load.** A DSP-1 LoROM over 1 MB
  without save RAM matches no known board; luna says so and names the
  window it decodes.

### Fixed

- **The 5A22 multiplier and divider take their time.** A product was
  complete in `$4216/$4217` the moment `$4203` was written, and a
  quotient the moment `$4206` was; the console builds the first over
  eight CPU cycles and the second over sixteen, one bit per cycle, and a
  read that comes too early gets the value in progress. luna now does
  the same (ares `aluEdge`, Mesen2 `AluMulDiv`, which agree): 0xFF x
  0xFF read four cycles after the write gives `$0EF1`, six cycles after
  `$3EC1`, eight cycles after `$FE01`. A write to `$4203` or `$4206`
  while the unit is busy starts nothing, and a finished multiplication
  leaves factor B in `$4214`. A routine that waits too little now fails
  in luna as it does on the console (reported by OpenSNES, whose tests
  passed with no wait at all).

- **DSP-1 LoROM boards have their own windows.** Every LoROM DSP-1
  cartridge had its chip at `$20-$3F:8000-FFFF`. As in ares' board table
  and fullsnes: without save RAM (SHVC-1B0N) it is at `$30-$3F`; with
  save RAM and 1 MB or less, at `$20-$3F`; with save RAM and more than
  1 MB (SHVC-2B3B-01), at `$60-$6F:0000-7FFF`, data below `$4000` and
  status above. All mirrored in `$80-$FF`.

- **An arrival on a routine is counted once when an interrupt is taken
  on its first instruction.** When the NMI or an IRQ was latched with
  the program counter standing on the watched instruction, the arrival
  was reported, the interrupt ran, and the same arrival was reported
  again after the `RTI`. Every count of arrivals was then one ahead:
  `--hit N` (`--until-pc`, `--poke-at`, `at_symbol` checkpoints, `luna
  profile`), the rows of `--peek-at`, and the entries of an `--input-at`
  script. An arrival is now the instruction about to run, not the
  interrupt about to be taken in front of it.

### Changed

- **Save states are version 9.** The multiplier's counters and shift
  register are part of the machine. A state saved by an earlier version
  is refused with the version mismatch message.

- **`luna diff --audio --align-onset` marks a shift that is the search
  limit.** On a held sound that starts a frame sooner, the best fit
  within ±64 samples is the edge of the search and the levels still
  agree: the verdict read `max 64 samples (searched ±64): MATCH`, a
  number that is the limit and not the shift. Such a window now prints
  `shift=-64 (limit)`, the verdict line adds `at the search limit —
  widen --max-shift`, and the JSON report carries `shift_at_limit`. The
  verdict itself is unchanged.

## [1.38.0] — 2026-10-10

Two tools asked for by the first game ported with luna: assert what is
on screen where the game writes it, and profile a number of game ticks
instead of a number of frames.

**Upgrading from 1.37.0:** nothing to do. Emulation, frames, audio, save
states and every existing output are unchanged; both additions are new
keys and options.

### Added

- **`vram:WORD` keys in value asserts, and `--peek VRAM:WORD:COUNT`.** A
  manifest can assert what is on screen where the game writes it: in
  `[asserts.values]` and in a checkpoint's `values` and `delta`, a key
  `"vram:7340"` reads the VRAM word at that word address (as `VMADD`
  takes it) and compares it whole. A status bar's digits no longer need
  a frame hash that changes with every compiler. `luna state --peek
  VRAM:7340:6` reads bytes from a word address, and with `--peek-at`
  samples them at every arrival on a routine.
- **`luna profile --until-pc SYMBOL --hit N`.** The profile ends when
  execution reaches a routine at its N-th arrival, where `luna state
  --until-pc` stops. A window of N game ticks instead of N frames: two
  builds are measured over the same work, and the frames it took become
  a result. The report carries the stop as `until_pc`; not reaching it
  is an error, exit 1.

## [1.37.0] — 2026-10-10

A DMA now lasts what it lasts on the console, and three tools grow from
the first game ported with luna: input scripts and memory writes indexed
by arrivals on a routine, and a value assert that compares a 16-bit
variable whole. Two requests from OpenSNES: the audio comparison fits
each window by itself, and `luna test --update` says what it rewrote.

**Upgrading from 1.36.0:** save states are unchanged. Three things can
move a result:

- **Cycle counts around a DMA.** A burst started from a 6-clock access
  ends 2 or 4 master clocks elsewhere; one started while an HDMA channel
  is enabled costs 16 to 24 more per one-channel burst. Pictures are
  unchanged on our references except a Super FX intro, where the same
  pictures come in the same order up to three frames apart (`luna diff
  --sequence` is the comparison for that). A cycle budget or an audio
  hash recorded on 1.36.0 may need recapturing.
- **A manifest that passed on a low byte alone now fails**, when the
  `.sym` gives the variable two bytes.
- **`luna diff --audio --align-onset`** searches a shift per window; its
  verdict line and JSON keys changed (`onset_shift` is gone).

### Added

- **`--input-at SYMBOL`: input scripts indexed by arrivals on a
  routine.** In `luna state`, `luna profile` and a manifest (`input_at`),
  entry `N:` of every input script applies the N-th time execution
  reaches the routine instead of at frame N. A frame number lands in a
  different game tick when the code gets faster or slower; an arrival
  does not, so a scripted run depends on the game's logic alone. The
  press changes the controller; the game sees it at its next read (with
  the auto-read, from arrival N+1).
- **`--poke-at SYMBOL --poke-hit N --poke NAME=HEX`, and `[[poke]]` in a
  manifest: write memory at an arrival on a routine.** Puts a game in a
  state it does not reach by itself in a test, with no test code in the
  ROM. A poke whose arrival is never reached is an error.
- **luna-api:** `InputScript::set_clock_pc`.

### Changed

- **A value assert compares a 16-bit variable whole.** In `[asserts.values]`
  and `[checkpoint.values]`, an expected value that fits in a byte used to
  compare one byte, so `cam_x = 21` passed while the variable held 277.
  When the `.sym` records the symbol as 2 bytes (`_sizeof_<name>`), both
  are now compared; `width = 1` still narrows it. A symbol without a
  recorded size, an array, an address and a `symbol+N` key keep the old
  rule. **A manifest that passed on a low byte alone now fails**, which is
  the point. A failure on fewer bytes than the symbol has says so:
  `values.cam_x (first byte of a 2-byte symbol): …` (#271).
- **`luna diff --audio --align-onset` fits every window by itself.** It
  used to cut both captures at their first sample above the silence
  level: one shift for the whole run, taken from the first sound. Two
  captures of the same sounds, the second one two samples later, read
  `DIFF` at 21.83 % when a window's edge fell in its attack. Each window
  of A is now compared with the stretch of B that fits it best within
  `--max-shift` samples (new, default 64), each line prints the shift
  kept, and the verdict reads `per-window shift, max N samples (searched
  ±64)`. A sound that starts a whole frame sooner is out of the default
  reach and stays a `DIFF` until `--max-shift 534` names it. In the JSON
  report `onset_shift` is replaced by `shift_limit`, `largest_shift` and
  a `shift` per window.
- **luna-api:** `Emulator::symbol_size`, `SymbolTable::size_of`.

### Fixed

- **`luna test --update` no longer reports as failed what it just
  rewrote.** It printed `FAIL`, the mismatch and `0 passed, 1 failed`
  for a manifest it had corrected in the same run. Such a test now reads
  `UPDATED`, with one line per thing rewritten (`updated: fbhash -> …`,
  `updated: blocks.KEY -> …`), and the summary counts it apart: `1
  passed, 1 updated, 0 failed, …`. A failure `--update` cannot rewrite
  is still a `FAIL`. The first line says how many files were really
  rewritten (`rewrote N manifest(s), M block(s)`; it used to count every
  manifest run). `--report json` gains `updated`.
- **A DMA lasts a whole number of CPU clocks since the pause.** The step
  that puts the CPU back on its clock after a DMA was computed from the
  first clocks of the burst instead of all of it, so a transfer started
  from a 6-clock access ended 2 or 4 master clocks off, depending on its
  length. And a DMA started while an HDMA channel was enabled was charged
  a flat cost: no alignment, no 8 clocks per channel. Both now follow
  ares, Mesen2 and anomie's timing document. A routine timed to the
  master clock around a DMA moves by those few clocks. Of our reference
  pictures only Star Fox's intro moves: the same pictures in the same
  order, each up to three frames apart.

## [1.36.0] — 2026-10-10

Two requests from a game port (issues #269 and #270): read and assert
state where the program is rather than where the frame ends, and see the
cost of each frame instead of a mean and a maximum.

**Upgrading from 1.35.0:** frames, audio and save states are unchanged.
`stats.last_frame` in the state JSON now splits a time charge that
crosses the frame boundary, where it used to count it whole in the frame
it started in: its `total` is the frame's length exactly, and a DMA
burst that crosses the boundary is shared between the two frames. A
`--peek NAME:COUNT` whose bare count also reads as decimal prints a note
on stderr; what it reads has not changed.

### Added

- **`luna state --until-pc SYMBOL [--hit N]`: stop on a routine.** The
  run ends just before the first instruction of a label (`label+N` and
  `BANK:OFFSET` too), the N-th time execution reaches it, with `--input`
  still indexed by frame. A game whose tick spans several frames is in
  the middle of one at almost every frame boundary; the end of the tick
  is a consistent state. The frame and scanline of the stop are printed
  and are `until_pc` in the JSON; not reaching it is exit 1 (#269).
- **`luna state --peek-at SYMBOL`: every arrival, in one run.** Each
  `--peek` is read each time execution reaches the routine: one line per
  arrival with its frame and scanline, `--peek-at-out` for CSV,
  `peek_hits` in the JSON. Replaces a debug build of the ROM that copies
  its state into trace arrays (#269).
- **`[[checkpoint]] at_symbol` / `hit` in a `luna test` manifest.** A
  checkpoint fires on a routine instead of a frame; its asserts read the
  machine there. `--report json` lists where each fired, as
  `symbol_checkpoints` (#269).
- **`luna profile` frame by frame.** `--frames-out` writes one CSV row
  per completed frame (active, idle, CPU, DMA, HDMA, refresh, and `lag`:
  the NMI found the CPU still executing); `--worst N` prints the
  per-symbol table of the N heaviest frames; `--max-frame-mclk`,
  `--max-lag-frames` and `--max-lag-run` gate on the series. The JSON
  gains `frame_series`, `worst_frames` and `frame_summary`, whose `lag_runs`
  lists every run of two or more lag frames (#270).
- **`--peek` counts that say their base:** `NAME:0x24` (hex) and
  `NAME:#36` (decimal). A bare count stays hex (#269).
- **luna-api:** `Emulator::run_script_watching`, `run_to_pc_or_frame`,
  `beam`, `enable_profile_worst`; `ProfileReport.frame_series` and
  `.worst_frames`.

### Fixed

- **A DMA burst that crosses the frame boundary is no longer counted
  whole in the frame it started in** by `stats.last_frame`. Accounting
  only: the machine runs the same clocks (#270).

## [1.35.0] — 2026-10-08

Four asks from OpenSNES's report on 1.34.0, all on `luna diff`, `luna
test` and `luna assets-dump`: comparing what two builds show when their
timing moved, and recapturing a memory block in one run. The GUI gains a
frame-rate counter, and the SA-1's timer counts a PAL frame.

**Upgrading from 1.34.0:** frames, audio and save states are unchanged on
an NTSC machine. `luna diff --audio` no longer compares a last window that
is partial: a run that ended on one reports a window fewer, and can turn
from `DIFF` to `MATCH`. An SA-1 cartridge on a PAL machine (or under
`--force-region pal`) now has a 312-line timer.

### Added

- **`luna diff --sequence`: the same pictures at another cadence.** Every
  frame of `--from`..`--to` is hashed on both ROMs, each run of identical
  frames counts as one picture, and the longest run of pictures both show
  in the same order is measured: `SAME-SEQUENCE` above `--min-common N` or
  `--min-common-pct P` (90 by default), `DIFF` otherwise. For a boot that
  moved by more than `--tolerance`, and for a free-running loop that
  changed pace, where no single frame offset lines the two builds up.
  Specified by OpenSNES's prototype, which it replaces.
- **`luna diff --audio --align-onset`.** The windows start at each ROM's
  first sample above the silence level, and the verdict names the shift
  (`onset shift -536 samples`): a `MATCH` when the same sound starts a
  frame earlier or later.
- **`luna test --update` recaptures blocks.** The hex of every
  `[asserts.blocks]` entry that did not match is rewritten with the bytes
  the machine held, in the layout and case the manifest used. The JSON
  report gains `block_mismatches`, each with `expected_hex` and
  `actual_hex`.
- **`luna assets-dump --until-frame`**, as `run`, `state`, `profile` and
  `diff` already had.
- **GUI: an on-screen frame-rate counter.** *Settings → Video → Show
  FPS* draws the emulated frame rate in the top-right corner of the
  picture (`60.1 fps`), refreshed once a second. Off by default; the
  choice is kept in `video.json` next to the other settings.

### Changed

- **`luna diff --audio` compares only windows complete on both sides.**
  Two captures to the same frame end a few samples apart; the last
  window, partial on one side and empty on the other, read 100 % and
  turned a `MATCH` into a `DIFF`. In exchange, a capture a whole window
  shorter than the other is now a `DIFF` by itself. A run that used to
  end on a partial window reports one window fewer.

### Fixed

- **The SA-1's HV timer counts 312 lines on a PAL console.** It wrapped
  its V counter at 262 lines whatever the region, so on a PAL SA-1
  cartridge (or under `--force-region pal`) a timer interrupt set on
  line 262 or later never fired, and `$2304` never read past 261. It now
  follows the console, as ares does and as the SA-1 manual specifies
  (0 to 311 on PAL). NTSC is unchanged. A save state loaded on a PAL
  machine takes that machine's frame height.

## [1.34.0] — 2026-10-06

Two asks from OpenSNES's report on 1.33.1: a C `static` is named as it
is written in the C, and `--power-on` now reaches the cartridge's own
RAM. The release page carries four zips, named like OpenSNES's, and the
guide is reorganised by reader.

**Upgrading from 1.33.1:** a run with the default power-on state gives
the same frames. Under `--power-on random` or `ones`, a ROM that reads
unbacked cartridge RAM before writing it now reads the fill instead of
zero. After a reset, an SA-1 cartridge's I-RAM keeps its content. A
download names its version: `releases/latest/download/…` is gone.

### Added

- **A C `static` resolves by the name written in the C.** OpenSNES names
  a file-level `static` after its source file in the `.sym`
  (`player_x.main`), so two files can each own one. Wherever luna takes a
  label (`--peek`, `--assert`, the keys of a `luna test` manifest, the MCP
  `symbol` arguments and `resolve_symbol`), a bare name now stands for the
  only label spelled `name.<suffix>`. The exact name still wins; two
  candidates are refused, both named with their addresses
  (``ambiguous symbol `k`: `k.main` ($00:00C3), `k.other` ($00:00C9)``).
- **`--power-on` reaches the cartridge RAM.** `random` and `ones` filled
  the console's RAM and left the cartridge's at zero, so a read of a
  Super FX framebuffer or of an SA-1 I-RAM byte nobody had written could
  not show. The same seed now also fills the RAM no battery keeps: Game
  Pak RAM, BW-RAM, I-RAM, the save RAM of a `ROM+RAM` header.
  Battery-backed RAM is untouched (zero, or the `.srm`). The cartridge is
  drawn last: a seed gives the same WRAM, VRAM, CGRAM, OAM and APU RAM as
  before, and a ROM without volatile cartridge RAM the same frames.

### Fixed

- **A reset no longer clears the SA-1's I-RAM.** luna zeroed it on every
  reset, as ares does at power-on. It is RAM (the SA-1 manual offers a
  battery for it; Mesen2 never clears it), and the reset line does not
  touch RAM. Nothing changes at power-on with the default `zero` state.

### Changed

- **One zip per platform on the release page, named like OpenSNES's.**
  A release attached sixteen files: each archive twice (`luna-linux-x86_64.tar.gz`
  and `luna-v1.33.1-linux-x86_64.tar.gz`, same bytes) with a `.sha256`
  beside each. It now attaches four: `luna_vX.Y.Z_linux_x86_64.zip`,
  `luna_vX.Y.Z_linux_arm64.zip`, `luna_vX.Y.Z_windows_x86_64.zip`,
  `luna_vX.Y.Z_darwin_arm64.zip` (the OpenSNES layout,
  `opensnes_<tag>_<os>_<arch>.zip`), each holding `luna`, `luna-gui`,
  `LICENSE` and `README.md`; GitHub shows the SHA-256 digest of each file
  on the page. The `releases/latest/download/luna-<os>-<arch>` URL no
  longer exists: a download names its version, as
  `releases/download/vX.Y.Z/luna_vX.Y.Z_<os>_<arch>.zip` — the guide's
  install page and its CI recipe are updated. The five releases that keep
  binaries (v1.30.4 to v1.33.1) were republished in this layout on
  2026-10-05, built from their tags: their old file names are gone too.

- **The guide is reorganised; some of its pages moved.** The introduction
  opens with four paths, one per reader (plays, writes homebrew, runs an
  agent, works on luna), and a new page, *I want to…*, lists tasks with
  the command, the MCP tool and the section that shows each one. The CLI
  reference, one 78 KB page, is now an overview and six pages (`luna run`
  and `luna state`; compare, measure, export; the state JSON; scripted
  input; the MCP server; the Rust API): `using/cli-api-mcp.html` still
  exists, but a link to one of its sections must now point at the page
  that holds it. The architecture page describes the current workspace;
  the May 2026 design paper it used to be is at
  `internals/founding-design.html`. Every subsystem page opens with the
  same status block (source, proof, grade, open gaps), and the guide
  carries pictures, each one rendered by luna from the open test corpus.

## [1.33.1] — 2026-10-05

One fix, for Windows: the GUI now keeps its settings and writes its
files under `%APPDATA%\luna\`. It has not been run on a Windows machine
by the maintainers — the folder rules are covered by tests only — so a
report from a Windows user, either way, is welcome. Linux and macOS are
unchanged; the emulator is unchanged.

**Upgrading from 1.33.0:** nothing to do on Linux and macOS. On Windows,
files an earlier build wrote next to its start directory are not moved:
copy `states\` into `%APPDATA%\luna\` to keep the slots.

### Fixed

- **GUI on Windows: bindings, hotkeys, volume and the last ROM folder are
  kept between sessions.** The GUI looked for its settings folder through
  `HOME` / `XDG_CONFIG_HOME` only, which Windows does not set, so nothing
  was saved, and screenshots, save states and recordings went to whatever
  directory luna was started from. On Windows everything now lives under
  `%APPDATA%\luna\` — the settings files, and `screenshots\`, `states\`,
  `recordings\` beside the `firmware\` folder already there. Files written
  by an earlier Windows build are not moved: copy `states\` from the old
  start directory to keep the slots. Linux and macOS are unchanged
  (`~/.config/luna/`, or `$XDG_CONFIG_HOME/luna/`, and `~/.local/luna/`);
  the folders are listed in the guide under *Saves & save states*.

## [1.33.0] — 2026-10-05

One emulation fix, found while cleaning the repository: mosaic blocks
started one line too high in every mode and were striped in the hi-res
modes; both are now pixel-exact against the references. For scripts, the
state gains `rom.checksum_computed`, `luna run` / `state` / `profile`
exit 1 on a core panic, the exported DMAP byte and the `--dsp-trace`
timestamps are right, and `luna test` no longer aborts on a non-ASCII
hex block. The save-state format moves to v8.

**Upgrading from 1.32.0:** save states written by 1.32.0 and earlier are
refused (`format version mismatch`); reach the scene again and save it.
A script that relied on exit code `0` after `Stopped on CPU panic:`, or
compared `dma.channels[n].params` against `207` (`$CF`), must be
updated. Battery saves, manifests, hashes and every other output are
unchanged. With this release `v1.30.2` leaves the five releases that
keep binaries: a download pinned to it needs a newer pin or a build from
the tag.

### Added

- **`rom.checksum_computed`: the checksum of the ROM as loaded.** The
  state's `rom.checksum_valid` only says the header's checksum and its
  complement agree with each other; a ROM with one byte changed after the
  header was written still reads `true`. The new field sums the image
  (the tail of a size that is not a power of two mirrored, as the header
  convention has it), so `checksum == checksum_computed` is the test that
  the header matches the bytes. The header summary `luna run` prints
  shows it too (`… / computed $AF40`).
  `checksum_valid` keeps its meaning: it is the signal header detection
  uses, and commercial ROMs are judged on it.

  ```bash
  luna state game.sfc --until-frame 0 --out - \
    | jq '.rom | .checksum == .checksum_computed'
  ```

- **`[asserts.dsp]` takes the register names the `--dsp-trace` CSV
  prints.** A pitch register copied out of a trace (`V3_PL`, `V3_PH`) was
  an unknown register in a `luna test` manifest, which only knew
  `V3_PITCHL` / `V3_PITCHH`. Both spellings now name the same register;
  every name accepted before still is, and the CSV is unchanged.

### Changed

- **A core panic makes `luna run`, `luna state` and `luna profile -n`
  exit 1.** They exited 0: the panic was only a line of text
  (`Stopped on CPU panic:`, `step warning: emulator panicked: …`), which a
  CI job reading the exit code never saw. The state, screenshot, traces
  and report of where the machine stopped are still written; the exit
  code is then `1`, the one already used for "the ROM regressed". A
  script that relied on `0` there must now read the message. Nothing
  changes for a run that does not panic.
- **GUI: the S-DSP register viewer uses the names of the CLI.** The
  panel (*Debug ▸ Registers*, "S-DSP registers") had its own spellings:
  `V0 PITCHL`, `KOF`, `COEF0`. It now shows the names `--dsp-trace` and
  `[asserts.dsp]` use (`V0_PL`, `KOFF`, `FIR0`, and `V0_VOLL` with an
  underscore), so a register found in the viewer can be pasted into a
  manifest. Same registers, same order, same values.
- **Only the five most recent versions keep a GitHub release with
  binaries.** Older releases were removed on 2026-10-03 (`v1.0.0` to
  `v1.30.1`) and the rule now applies after every release. Every git tag
  is kept: build an older version from its tag
  (`git checkout vX.Y.Z && cargo build --release -p luna-cli`). If a
  script downloads a pinned release older than the five listed on the
  releases page, move the pin or build from the tag.
- **`--help` says what the binary does.** `--force-mapper` listed five
  mappers on eight subcommands where eight names parse; every subcommand
  now lists the same ones, from the parser's own table: `lorom`, `hirom`,
  `exhirom`, `sa1`, `superfx`, `dsp1`, `sdd1`, and `spc7110` set apart as
  recognised but refused at load. An unknown `--force-mapper` (or MCP
  `force_mapper`) error lists them too. Also corrected: the CSV columns of
  `--mem-trace` (`hclock`, `origin`), `--superfx-trace` (`mclk`, `go`,
  `stop`), `--spc-trace` (`spc_cycle`, `t2_int`, `t2_out`) and `--apu-log`
  (`frame_ntsc`); the sizes `run --screenshot` writes (256×239 in
  overscan, 512×448 with `--native-res`); `--peek` reading the DMA
  registers `$4300-$437F`; `--stack-floor` taking `$`-hex; the devices of
  the MCP `set_port_device` (`pad`, `mouse`, `superscope`, `multitap`,
  `none`) and which MCP traces are rings. Issue numbers are gone from the
  help texts. No option, key or tool was added, removed or renamed.
- **Save states written by 1.32.0 and earlier are refused.** The
  save-state format moves to version 8: two fields that nothing ever read
  (an SPC700 scratch latch and a raw copy of the SA-1 `$2231` register)
  are no longer stored, and the PPU's vertical mosaic counter (see
  *Fixed*) is. Emulation is otherwise unchanged, but the format is
  positional, so an older state cannot be read back. Loading one fails
  cleanly with `save state: format version mismatch: state is v7, this
  build expects v8` — `luna state --load-state` exits 1 with that error,
  the MCP `load_state` returns it, and a GUI slot shows `Load failed:`
  followed by it — and the running game is left untouched. There is no
  conversion: reach the scene again and save it with this version.
  Battery saves (`.srm`) are a separate file with a different format and
  are **not** affected.

### Fixed

- **Mosaic blocks start on the right line, and are solid in Mode 5/6.**
  Two divergences from ares and Mesen2, found on the corpus' MosaicMode5
  demo. In every mode, luna's blocks started on the first line of the
  picture rounded down from the scanline number; the hardware runs a
  counter that starts the grid on line 1 and restarts it on the next
  line when `$2106` turns mosaic on in mid-frame (the Final Fantasy VI
  transitions rely on that). Every mosaic block was therefore one line
  off, and a mid-frame enable did not restart the grid. In Modes 5 and 6
  the two hi-res half-pixels of a dot were sampled separately inside a
  block, which drew vertical stripes where the hardware latches one pixel
  for both halves. Verified pixel-for-pixel: MosaicMode3 at size 16
  against the corpus' reference PNG, MosaicMode5 at size 14 against a
  Mesen2 capture. Both `ppu_mosaic_*` goldens are re-baselined, and the
  Mode 5 one is no longer ignored.
- **The state's `dma.channels[n].params` is the DMAP register, not a
  rebuilt copy.** The field (in `luna state --out`, the MCP `state` tool
  and the GUI's register viewer) was re-encoded from the decoded transfer
  settings, which loses bit 5 and one of the two address-step bits: at
  power-on it read `$CF` (207) where the register, and `--peek 00:4300:1`,
  read `$FF` (255); a game writing `$20` showed `$00`, `$18` or `$38`
  showed `$08`. It now holds the byte a read of `$43x0` returns. Any script
  comparing `params` against one of the old values — 207 before the game
  sets a channel up is the likely one — must take the register value
  instead. Emulation is unchanged: the bus always read the right byte.
- **`--dsp-trace` timestamps are no longer all 0.** The `spc_cycles`
  column (and the `spc_cycles` field of the MCP `take_dsp_trace`) read 0
  on every row: the counter was only advanced by a stepping path the
  emulator no longer runs. It now holds the SPC700 cycle of each write,
  counted from the moment the trace is enabled — the start of the run for
  `luna state`, the `enable_dsp_trace` call over MCP — at 1 024 000 cycles
  per second, 32 per output sample, so two writes can be placed against
  each other and against an `--audio-out` capture. The `reg`, `name` and
  `value` columns are unchanged, and so is emulation.
- **`luna test`: a non-ASCII character in a hex block no longer aborts
  the run.** `"7E:0000" = "aéb"` under `[asserts.blocks]` crashed `luna
  test` with a Rust panic (exit 101), and the verdict of every other
  manifest in the run was lost with it. The block is now reported like
  any other malformed one: `FAIL`, ``blocks.7E:0000: expected ASCII hex
  digits, got `aéb` ``, exit 1, and the remaining manifests run. A block
  with a digit that is not hex now quotes it (``bad hex `zz`: …``).
- **A corrupted or hostile save state can no longer crash or freeze a
  coprocessor game after it loaded.** A state is checked for sizes, but
  a few restored numbers were trusted: on a Super FX game a register
  selector past the sixteen registers or a colour mode wider than its two
  bits killed the emulation on the next GSU instruction, and a forged
  clock debt kept the GSU running inside a single step — a frozen GUI, an
  MCP call that never returns. S-DD1 games (Star Ocean, Street Fighter
  Alpha 2) had the same crash through the decompressor's bitplane and
  context indices, SA-1 games through the character-conversion format, the
  bit cursor and the timer counters, DSP-1 games through the chip's
  pointers and its cycle counter. Such a state is now refused when it is
  loaded (`save state: mapper: Super FX source register is 16 in the
  state, at most 15`) and the running game is left as it was. A `$2115`
  remap mode outside its two bits, which stopped the emulation on the next
  VRAM access, is now read as its two low bits. States saved by luna are
  not affected by these checks.

## [1.32.0] — 2026-10-03

One new command for projects that keep an audio baseline:
`luna diff --audio` says whether two builds sound the same when their
audio hashes differ. Two `luna test` error messages are clearer.

**Upgrading from 1.31.0:** nothing to do. If a script compares the text
of the two `region` errors below, update it; their exit codes are
unchanged. The emulator itself is unchanged.

### Added

- **`luna diff --audio A.sfc B.sfc --until-frame N`** compares the sound
  of two builds instead of their frames. Both run to the same PPU frame,
  the output is cut into windows (`--window-ms`, default 500) and each
  window's RMS level is compared: `MATCH` when every window is within
  `--tolerance-pct` (default 2), `DIFF` otherwise, with the exit codes
  of the frame `luna diff`. An audio hash flips when the code that talks
  to the SPC700 moves by a few cycles and the same sound comes out a few
  samples later; this says whether that is all that happened. It also
  prints each build's first non-silent sample. It compares loudness, not
  pitch, so it backs up a hash rather than replacing it.

### Changed

- **`luna test`: two manifest errors about `region` now say what to fix.**
  An unknown value reads ``unknown `region` 'secam' (ntsc, pal)`` instead
  of naming the `--force-region` flag, which a manifest author never
  typed. A manifest holding both `region` and `force_region` still fails
  as a duplicate field, and the message now adds that the two are the
  same key. Exit codes are unchanged (2 in both cases).

## [1.31.0] — 2026-10-03

One addition, for `luna test`: a manifest can say which console the ROM
runs on, under a name the guide documents.

**Upgrading from 1.30.4:** nothing to do. Manifests that use
`force_region` keep working; `--report json` gains one field, `"region"`.
The emulator itself is unchanged.

### Added

- **`luna test`: `region = "pal"` (or `"ntsc"`) in a manifest**, and
  `"region"` in `--report json`. The key runs the ROM on the other video
  standard whatever its header says, as `--force-region` does, so a PAL
  pass no longer needs a second build. The manifest already accepted it
  as `force_region`, but neither the guide nor `--help` said so; that
  spelling keeps working. The report echoes the value (`null` when the
  header decided), next to `power_on` and `seed`.

## [1.30.4] — 2026-10-02

One fix: `luna mcp` works again with MCP clients that speak protocol
2026-07-28, Claude Code 2.1.287 among them.

**Upgrading from 1.30.3:** nothing to do. If your client showed
"fetching tools failed: Invalid result for tools/list … ttlMs", luna's
tools come back once you point it at this build. The emulator itself is
unchanged.

### Fixed

- **`luna mcp` works with clients speaking MCP 2026-07-28.** Under that
  protocol version, a `tools/list` result must carry `ttlMs` and
  `cacheScope`. rmcp 3.1.0 left them out, so a client that negotiates it
  (Claude Code 2.1.287) rejected the whole tool catalogue and luna's tools
  disappeared. rmcp 3.1.1 fills them in; clients on older versions see no
  change. A protocol test now checks both versions on the raw wire.

## [1.30.3] — 2026-10-02

One fix: Super FX cartridges with a battery keep their save.

**Upgrading from 1.30.2:** nothing to do. Yoshi's Island, Stunt Race FX and
Star Fox 2 now get a `.srm` beside the ROM in the GUI (the whole GSU work
RAM, 32 or 64 KB), and `luna test`'s `srm_out` / `srm_in` work for them.

### Fixed

- **Super FX cartridges with a battery have a save.** The save of a Super
  FX board is its whole GSU work RAM, kept when the header's chipset byte
  says the board has a battery (`$15`, `$1A`, …): Yoshi's Island (32 KB),
  Stunt Race FX and Star Fox 2 (64 KB). luna gave every Super FX cart an
  empty save, so `srm_out` wrote nothing and the GUI kept no `.srm`. Boards
  without a battery (Star Fox, Doom) still have none, as on hardware. As in
  ares and Mesen2; the header gains `has_battery`.

## [1.30.2] — 2026-09-29

Two fixes from the OpenSNES team's 2026-09-29 report: trace windows aimed
at a frame, and `[asserts.dma]` on long runs.

**Upgrading from 1.30.1:** nothing to do. A DMA or Super FX trace taken
with `--*-trace-from` under `--until-frame` on 1.30.1 started at instruction
~1000 whatever was asked; re-take it if its start mattered.

### Fixed

- **`--*-trace-from` works under `--until-frame`.** The bridge to a trace's
  start instruction spent from `-n`, which keeps its default of 1000 when
  the run is bounded by a frame: a CPU or memory trace starting after
  instruction ~1000 recorded nothing, and a DMA or Super FX trace started
  at ~1000 whatever was asked. The bridge now runs to the start or to the
  end of the frame, and the run still stops on that frame. The documented
  recipe (take `stats.instructions_executed` at frame N, pass it as
  `-from`) works (reported by the OpenSNES team).
- **`[asserts.dma]` has no event cap any more.** It stored the whole DMA
  trace and refused past one million events (a 200-frame Super FX run hit
  it); it now counts frame by frame, so a run of any length fits, with the
  same verdicts.

### Changed

- `--trace-writes`: the help and the guide say that the interrupt markers
  (`kind` `N` / `I`) stay in the CSV next to the writes (`W`).

## [1.30.1] — 2026-09-29

One fix, reported by the OpenSNES team: `luna test --jobs` and manifests
that hand a battery file to each other.

**Upgrading from 1.30.0:** nothing to do. Manifests chained through a
`.srm` can go back into the same directory as the rest.

### Fixed

- **`luna test --jobs` keeps power-cycle pairs in order.** A manifest
  reading a `.srm` (`srm_in`) could start before the one writing it
  (`srm_out`), read a stale file or none, and fail — every time, in a quick
  test. Manifests chained through a battery file now run one after another,
  in path order, in parallel with the rest; `--help` and the guide say
  that nothing else is ordered (reported by the OpenSNES team).

## [1.30.0] — 2026-09-27

The SA-1, checked against a real console: the SNES-SA1 Speed Test v5.1
run on luna and compared with the photos of a 1L8B-10 console, with Mesen2
as second source. Three timing mechanisms ported from ares, and one
invented guard removed.

**Upgrading from 1.29:** nothing to do. Save-states still load and no flag
changed meaning. SA-1 games run at their real speed now, which is lower for
code that jumps around in ROM and higher around HDMA; Super Mario RPG and
Kirby Super Star render the same scenes a few frames of SA-1 work apart.
`luna profile`'s SA-1 MHz figure follows.

### Fixed

- **SA-1: a jump, call or return into ROM costs its extra cycle.** ares
  charges the SA-1 one more step after `JMP` / `JML` / `JSR` / `JSL` /
  `RTS` / `RTL` / `RTI` / interrupt entry when the target is in ROM, and
  after a taken branch or `BRL` to an odd address (`idleJump` /
  `idleBranch`); luna did not. On the SNES-SA1 Speed Test the rows without
  a bus conflict now match a console's photos to the digit (WRAM|ROM
  10.06766 MHz, `JML` 8.94803, `RTI` 15.58648 — all were 10.74-16.11), and
  luna agrees with Mesen2 on the jump page. `luna profile`'s SA-1 speed is
  lower for ROM-resident code accordingly. Super Mario RPG and Kirby Super
  Star goldens re-recorded (same scenes, a few frames of SA-1 work later).
- **SA-1: it keeps its time during HDMA, and sees the DMA's address.** The
  SA-1 received a scanline's HDMA time in one lump and clamped it at 120
  master clocks, dropping most of it; and during a DMA its bus-conflict
  check saw address `0` instead of the address the DMA was reading (ares
  sets `cpu.r.mar` on every A-bus access). On the Speed Test: HDMA WRAM|ROM
  10.067 MHz (console 10.054; was 8.40), DMA ROM|ROM 5.059 (5.075; was
  10.46), DMA to BW-RAM 2.699 (2.708; was 5.23). Super Mario RPG and Kirby
  Super Star goldens re-recorded again.
- **SA-1: no I-RAM conflict during the S-CPU's DRAM refresh.** ares checks
  `cpu.refresh()` in the SA-1's I-RAM `conflict()`, and runs the refresh as
  five 6-clock active / 2-clock idle pairs; luna charged the conflict
  throughout. Speed Test I-RAM|I-RAM: 3.679 MHz (console 3.722, Mesen2
  3.591; was 3.590). No golden moved.

## [1.29.0] — 2026-09-27

Four items from the OpenSNES team's 2026-09-27 reply: two fixes, a field
and a flag.

**Upgrading from 1.28:** nothing to do. Save-states still load and no flag
changed meaning. Two things may look different: SA-1 and DSP-1 games now
get a `.srm` in the GUI, as LoROM games always did; and a WAV recorded by
`luna state --audio-out` together with `--input` or a `--*-trace-from` flag
is now the whole run — a baseline recorded that way on 1.28 came from a
spliced file and needs re-recording.

### Added

- **`scheduler.last_nmi_frame`** — the frame of the latest delivered NMI
  (`null` until one since power-on, reset or a state load). `nmis_serviced >
  0` also passes a ROM whose NMI died after boot; `frame_count -
  last_nmi_frame <= 1` answers "is it still alive" from one run (asked by
  the OpenSNES team, whose liveness gate ran every example twice). Not
  serialized: save-states are unchanged.
- **`luna test --jobs N`** — run up to N manifests at once (`0` = one per
  CPU). Same report, same order, same exit code as a serial run; 121
  manifests went from 73 s to 16 s on six cores (asked by the OpenSNES
  team, for whom one serial `luna test` had become the longest CI step).

### Fixed

- **`luna state --audio-out` keeps the whole run under `--input` and the
  `--*-trace-from` flags.** The APU queue holds about half a second and
  drops new samples once full. The input-script pre-roll and the bridges to
  a trace's start stepped without draining it, so the WAV kept the first
  16 384 samples, then jumped to the last input checkpoint (or the trace
  start): 95 819 samples instead of 159 936 for 300 frames with
  `--input 150:0`. Both paths now drain as they go, and the WAV is the same
  whatever the script or trace flags (reported by the OpenSNES team). API:
  `Emulator::run_input_script_with_audio`. `luna test` was not affected.
- **SA-1 and DSP-1 cartridges have a save file again.** Their mappers never
  exposed the battery RAM, so `luna test`'s `srm_out` wrote 0 bytes, `srm_in`
  loaded nothing, and the GUI kept no `.srm` for Super Mario RPG, Kirby Super
  Star or Super Mario Kart. An SA-1 save is the part of BW-RAM the header
  declares (a cart that declares none still has BW-RAM, and no save); a DSP-1
  save is its base board's SRAM (reported by the OpenSNES team). Super FX
  save RAM is not modelled separately yet and still has no `.srm`.

## [1.28.1] — 2026-09-27

One fix, reported by the OpenSNES team: the last RAM write of a Super FX job
run from the code cache.

**Upgrading from 1.28.0:** nothing to do. Save-states still load. Super FX
titles may render a few pixels differently, because a byte that used to land
late now lands on time.

### Fixed

- **The last Game Pak RAM write of a Super FX job is no longer lost.** A
  `STW` writes through the GSU's RAM buffer, one byte at a time, 5-6 clocks
  each. luna stopped clocking the GSU at `STOP`, so a byte still in the
  buffer stayed there — until the next job's first RAM access, or for ever.
  From ROM the last ops are slow enough to drain it first; from the code
  cache they cost 1-2 clocks, and the high byte of the final `STW` went
  missing (reported by the OpenSNES team). A stopped GSU now keeps clocking
  its buffers as in ares, and the write waits for `RAN` if the CPU has taken
  the RAM back. Commercial titles see the byte land before the CPU copies
  the framebuffer: Star Fox and Stunt Race FX render the same, a few pixels
  apart, and their goldens were re-recorded.

## [1.28.0] — 2026-09-26

Three asks from the OpenSNES team's 2026-09-26 reply, and one flag they
had noted in passing.

**Upgrading from 1.27:** nothing to do. Save-states still load and no flag
changed meaning. Existing manifests keep their behaviour: an unset
`port1` / `port2` infers the device exactly as before.

### Added
- **How fast the SA-1 actually runs.** `luna profile` reports SA-1
  instructions, clocks, the clocks lost to bus contention with the S-CPU
  (split by ROM / BW-RAM / I-RAM), the access split by region, and the
  resulting speed while running — the check for a "3x the S-CPU" claim,
  which holds for I-RAM code and can halve for ROM against ROM. Clocks
  parked in `WAI` are reported separately so an idle SA-1 is not mistaken
  for a fast one. `luna state` gains `sa1.instructions_executed`.
- **Manifest keys relative to a symbol**: `"results+16"` is sixteen bytes
  into `results`, in `values`, checkpoint `values` and `blocks`. An array
  element named this way survives the array moving in RAM. `N` is decimal
  unless prefixed `0x` / `$`, as an offset reads in assembly.
- **`port1` / `port2` keys in `luna test` manifests**, with the `--port1`
  vocabulary. Unset, a port keeps the old inference (a `mouse` script plugs
  a mouse into port 1, a `superscope` script a scope into port 2); set, it
  wins — the only way a manifest can unplug a port. A script whose device
  no port carries is a manifest error rather than a silent pass.
- **`--superfx-trace-from <N>`** starts the Super FX trace at instruction
  `N`, like `--dma-trace-from` — an instruction count, as every
  `*-trace-from` is. The trace is a ring that keeps the most recent events,
  so the end of the run picks the window and this trims its head. When
  both `--dma-trace-from` and `--superfx-trace-from` are given, luna
  bridges to the earlier start first, so neither trace is switched on late
  and loses its beginning.

### Fixed

- **A forged save-state can no longer kill the process.** A length prefix
  in the blob was trusted, so a 27-byte state claiming exabytes made the
  decoder ask the allocator for them — an abort, not a panic, so the GUI or
  an MCP server died instead of reporting an error. Every save-state decode
  (the container, the core, each mapper and the uPD96050) is now capped at
  64 MiB, over a hundred times the largest real state, and a forged length
  is an ordinary `load_state` error. Found by the `load_state` fuzz target
  in CI.

## [1.27.0] — 2026-09-25

The Super FX becomes something a test can assert on, not only something
that renders. Four capability requests from the OpenSNES SDK team
(2026-09-24), sized for a runtime that keeps the CPU running while the GSU
draws every frame.

**Upgrading from 1.26:** nothing to do. Save-states still load (the new
counters and job records are measurements of a run, deliberately kept out
of the serialized machine), and no flag changed meaning.

### Added
- **A `gsu` block in `luna state --out -`**, beside `sa1` and `dsp1`:
  R0-R15, SFR, PBR, ROMBR, RAMBR, CBR, SCBR, SCMR, COLR, POR, BRAMR, CFGR,
  CLSR, whether a job is running, and a cumulative instruction count.
  `SCMR` is reported **decoded as well as raw** — its wire layout is
  scrambled and its `RON` / `RAN` bits decide who owns the cartridge bus,
  so a caller re-deriving them from the byte is a bug waiting to happen.
- **`[asserts.gsu]` / `[checkpoint.gsu]`** in `luna test` manifests, keyed
  by those same names with dotted paths into arrays (`r.15` is the GSU
  program counter). A cartridge with no GSU **fails** the table rather
  than passing it vacuously.
- **Who owns the cartridge.** While `SCMR`'s `RON` / `RAN` grant it to the
  GSU, a 65816 read of Game Pak ROM returns a dummy byte and a read of
  Game Pak RAM returns open bus — silently, on hardware as here.
  `gsu.bus_violations` counts those, and `--gsu-bus-trace` names the
  instruction (`seq,frame,line,mclk,pc,addr,kind`).

  Vector-page fetches are counted **separately** as
  `gsu.bus_vector_fetches` and are not faults: the busy vector is shaped
  so they resolve to `$0108` (NMI) and `$010C` (IRQ), which is exactly why
  Super FX titles keep their handlers in WRAM at those addresses. Star Fox
  does it once a frame. Gate on `bus_violations`.
- **Per-job Super FX accounting in `luna profile`** — a job being
  everything between a GO and the STOP that ends it, because a frame runs
  several and a renderer's budget is set per job. Reports GSU clocks,
  instructions, cache hits and misses, and `stall_cycles`: the clocks the
  GSU was running but parked waiting for the CPU to release ROM or RAM,
  which is the difference between a job that was slow and one that was
  blocked.
- **`--gsu-pc-set`** writes the distinct GSU PCs, same encoding as
  `--pc-set`, to a separate file — a GSU PC and a 65816 PC can be the same
  24-bit number and mean different code, so a coverage tool must not union
  them blindly.
- **`run_until_gsu_stop` / `run_until_gsu_go`** over MCP, so stepping a GSU
  job no longer means diffing a 200 000-line trace for its edges. The
  transition is watched, not the level; a cartridge with no Super FX is an
  error rather than a silent miss.

## [1.26.0] — 2026-09-22

The interrupt poll moves to where the references take it, and the four
capability requests from the OpenSNES SDK team.

**Upgrading from 1.25:** save-states from earlier versions are refused
(format v7), and `--dsp1-rom` now refuses a source file that is not a
firmware image instead of installing it (marked **BREAKING** below — it
used to succeed, destructively). See *Versioning* in
[CONTRIBUTING.md](CONTRIBUTING.md) for what the version number promises.

### Added
- **`luna profile` takes the same controller flags as `luna state`**
  (`--input2` … `--input5`, `--port1`, `--port2`, `--mouse`,
  `--superscope`), same grammars. A coverage run replaying a manifest that
  plugs a mouse or a Super Scope was silently running it with an empty
  port, so the peripheral's code counted as executed without ever being
  driven. Both verbs now share one implementation of the flags, which is
  what stops them drifting again (`OpenSNES` R2).
- **How deep the stack actually went.** Every run reports the deepest the
  stack reached, the instruction that took it there, the frame, and the
  `.sym` label covering it — `cpu.sp_min` in `luna state`'s JSON, a
  `stack` block in `luna profile`'s, and `--stack-floor <ADDR>` gates it
  in CI (exit 1 if the stack ever reached below the address). A link-time
  RAM budget can only guess this; a stack sized at 512 bytes that really
  reaches 989 overwrites the globals under it silently. Only a push moves
  the mark, and only in native mode — emulation mode pins `S` to page 1,
  and every ROM carries `$01FF` out of reset until it installs its real
  stack (`OpenSNES` R3).
- **`$4016` / `$4017` reads carry open bus in the bits the port does not
  drive, and `$4017` ties bits 2-4 high** (ares `cpu/io.cpp:15-22`, Mesen2
  `SnesControlManager::Read`). luna returned a bare `0` / `1` byte, which
  neither reference produces, so a game reading the whole byte instead of
  masking bit 0 saw a value that exists on no hardware. Asked for by the
  OpenSNES team, who are about to read `$4017` right after the auto-read.
- **An empty controller port** — `--port1 none` / `--port2 none`, or
  **Devices → Nothing (unplugged)** in the GUI — so a "is a controller
  connected?" routine can be exercised at all. Note what it can tell you:
  auto-read gives `$0000` for an empty port, which is also what an idle
  pad gives, so `$4218`/`$4219` cannot distinguish them. The difference is
  past bit 15 of a manual serial read, where a pad's line idles high and
  an empty port keeps reading 0. Both references agree on that value
  (ares `ControllerPort::data()`, Mesen2 `SnesControlManager::Read`); it
  is a modelled convention they share, not a measurement of real silicon
  (`OpenSNES` R4).

### Fixed
- **BREAKING** — **an invalid coprocessor firmware can no longer destroy a working one.**
  `--dsp1-rom` copied whatever it was handed: a shell variable that
  expanded to an existing but empty file replaced a valid 8 KB `dsp1b.rom`
  with 0 bytes, reported success, and left every DSP-1 game running with
  an inert chip. The source is now vetted before the destination is
  touched at all, and the install goes through a rename so an interrupted
  write cannot truncate what was already there. A dump that is present but
  unusable is also no longer mistaken for firmware — it is reported as
  missing, which restores the warning that was already there to be printed
  (`OpenSNES` R1).
- **NMI and IRQ are sampled at the instruction's last cycle.** Both 65C816s
  — the main CPU and the SA-1 — now take the interrupt decision one cycle
  before the running instruction's final bus access, where ares
  (`lastCycle()`, marked `L` in its instruction tables) and Mesen2 (which
  recomputes the flags every cycle and reads them back) take it. Neither
  reference interrupts mid-instruction, so what moved is the sampling
  point, not the service point — but it means an interrupt arriving during
  an instruction's final access is no longer taken a whole instruction
  early, and `CLI` / `SEI` / `PLP` / `REP` / `SEP` get their
  one-instruction recognition delay, which neither reference implements
  with a counter. The two-cycle implied opcodes also spend a dummy read of
  `PB:PC` instead of an internal cycle when an interrupt is already
  pending (ares `idleIRQ()`). Closes the last two named 65C816 gaps.
- **The interrupt sequence raises `I` before its vector fetch**, as both
  references do, instead of at the end of the frame. Latent until the
  above landed: the vector's high byte is where the poll now sits, so a
  still-asserted level — an H/V IRQ the handler had yet to acknowledge —
  re-latched inside the entry sequence and re-entered the handler
  forever.

### Changed
- **Save states are format v7.** `Cpu::irq_line` is gone: the coprocessor
  and H/V levels belong to the device, and the poll reads them where they
  live. States from 1.25 and earlier are refused.
- Star Fox's golden framebuffer was re-recorded: it holds a coprocessor
  IRQ level, so the implied-opcode dummy read shifts its 3D intro by one
  animation step. Every other golden — all 91, including the 16
  pixel-exact hardware references — is byte-identical.

### Verified
- **HiColor128 is pixel-exact — gap #7b is closed.** Peter Lemon's
  HiColor128PerTileRow chart now matches its hardware reference pixel for
  pixel (was 11 % exact, "91 %" by the tolerant metric). Nothing shipped
  here to make that happen: the cause was the 65C816 interrupt-entry
  correction **already released in 1.25.0**. The chart drives its palette
  DMA from an H-IRQ, so entering every hardware interrupt two cycles
  (14 master clocks) early shifted alternate 8-line bands' bursts by a
  line — the PPU and the DMA controller were never at fault. Only the
  proof came afterwards: bisection pinned that single commit as the whole
  residual, so the chart's tripwire is promoted from `#[ignore]` to a
  regular golden (checked at frames 60, 120 and 300).

## [1.25.0] — 2026-09-19

Follow-ups to the 2026-09-18 full project review: silent failures made
loud, one implementation of the input and stepping policy in `luna-api`,
the Super Multitap, and the one active CPU-timing divergence found.

**Upgrading from 1.24:** save-states from earlier versions are refused
(format v6), and three CLI behaviours change (marked **BREAKING** below).
See *Versioning* in [CONTRIBUTING.md](CONTRIBUTING.md) for what the
version number promises.

### Fixed
- **Hardware NMI / IRQ entry takes 8 cycles, not 6.** The 65C816's
  interrupt sequence (ares `WDC65816::interrupt()`, Mesen2
  `ProcessInterrupt`) spends a discarded `PB:PC` read and an idle cycle
  before its stack frame; BRK/COP do not. luna shared BRK's sequence, so
  every NMI/IRQ handler started 14 master clocks early — measured against
  Mesen2 with a probe ROM, now on the reference. Timing-sensitive titles
  shift by an animation phase (the SMRPG and Star Fox goldens were
  re-recorded).
- **Games that need an unemulated coprocessor are refused by name** instead
  of booting on a bare LoROM/HiROM board and hanging without a diagnostic.
  The header now identifies OBC1, S-RTC, Super Game Boy, ST-010/011,
  ST-018, Cx4 and SPC7110 (ares `board()`: chipset `$FFD6` + sub-type
  `$FFBF`), and tells the NEC DSP revisions apart by title as ares
  `firmwareNEC()` does — **DSP-2/3/4 games were previously misdetected as
  DSP-1** and handed `dsp1b.rom`. The error names the chip;
  `--force-mapper lorom|hirom` still loads the ROM without it.
- **The homebrew-CI recipe and the install page download assets that
  exist.** Releases now also publish an unversioned
  `luna-<os>-<arch>.tar.gz|zip` alias of every archive, so
  `releases/latest/download/…` is a stable URL (the recipe pointed at a
  name no release ever produced).
- The install page named the wrong DSP-1 firmware folder
  (`~/.config/luna/firmware/`, not `~/.config/luna/`); README and the book
  no longer promise a "spectator" mode that was never built.

- **`load_state` can no longer return `Ok` on a half-restored machine.**
  A mapper blob that failed to decode was silently ignored, and one that
  decoded to the wrong shape was accepted — a Super FX work RAM shorter
  than its address mask, or an empty SA-1 BW-RAM, then panicked later, in
  the emulation loop (and, over MCP, in an unguarded `peek`). Mappers now
  validate the whole blob before touching anything
  (`Mapper::load_state -> Result`), the framebuffers are size-checked, and
  a refused state leaves the running machine exactly as it was.
- **Every stepping entry point is the same loop.** `run_until_pc` did not
  count its instructions and ignored freezes, the call stack and the
  profile; `loop_probe` and `run_until_break` never folded the profile.
  They are now one internal driver with different stop conditions.
- **DMA reaches the APU mailbox.** `$2140-$217F` were dropped on the DMA
  B-bus (a DMA write never reached the SPC700, a read returned `$FF`); DMA
  and HDMA reads now also latch the CPU open-bus MDR, and unmapped reads
  return it, as ares does (`dma.cpp:63-83`).
- **A mid-line OBJ-interlace toggle can no longer corrupt (or, in a debug
  build, panic) the sprite row maths** — the cached line evaluation keeps
  the SETINI bit it was computed with.
- **MCP parity with the CLI:** `load_rom` / `load_rom_bytes` take
  `power_on` (the `--power-on` grammar; a random load returns its seed),
  and two new tools, `peek_coproc_ram` and `dsp_registers`, expose what
  only `--dump-coproc-ram` and `[asserts.dsp]` could read.
- **A `<rom>.sym` next to the ROM loads in every front-end** — it was a
  CLI-only nicety, so the GUI debugger never showed labels and MCP
  `load_rom` ignored it. `RomInfo` now reports `symbols_loaded` /
  `symbols_error`. The CLI `--force-mapper` load also searches the firmware
  folder now, like the auto-detected one.
- **MCP: `pause` reaches every run tool**, not just `run` and `step` —
  `step_until_frame`, `run_until_pc`, `run_until_break` and
  `run_until_mem_read/write` took an unbounded `max_steps` and held the
  emulator lock to the end.

### Added
- **Super Multitap — 3 to 5 players.** A faithful port of ares
  `controller/super-multitap`: the tap answers its detection signature,
  WRIO's iobit selects which pad pair drives the two data lines, and
  `$421C-$421F` now carry the d1 lines instead of a hard `0`. CLI
  `--port1/--port2 multitap` with `--input3` … `--input5`; MCP
  `set_port_device {device: "multitap"}` and `set_joypad {port: 2..4}`.
  In the GUI: Settings → Devices → Port 2 → Super Multitap, host gamepads 3-5.

### Changed
- **Scripted input is defined once, in `luna-api`** (`InputScript`,
  `InputEvent`, `ScriptBound`, `Emulator::run_input_script` /
  `step_to_frame_bounded`, `FRAME_STEP_BUDGET`). The `frame:mask` grammar,
  the event order and the budget rule had been re-implemented in seven CLI
  subcommands. Behaviour changes that fall out of it:
  - **BREAKING** — `luna frames --input`: checkpoints inside the warm-up now spend from
    `-n` as in `state` (issue #126) instead of being pre-rolled on top of
    it, and a checkpoint later than the warm-up fires during the capture on
    its own frame instead of before it.
  - **BREAKING** — `luna bench`: each iteration is one real PPU frame (the per-frame cap
    was 30 000 instructions, so a slow frame spanned several iterations),
    and `--input` is keyed by the PPU frame, not by the iteration.
  - **BREAKING** — `luna test`: an input event the step budget never reaches no longer
    fires.
- **BREAKING — save-state format v6.** `Snes::mclk_acc` (v1.18.0) and
  `Apu::master_hz` had been added under v5 behind `#[serde(default)]`,
  which bincode — a positional format — cannot honour, so genuine v5
  states already mis-decoded. States from earlier builds are refused with
  a version error instead. A new test pins the serialized shape to the
  version, so the next field added without a bump fails CI.

### CI
- A `load_state` fuzz target joins the three cartridge ones (the ROM is
  not the only door for outside bytes).
- The test-ROM corpus cache is actually saved (an absolute path —
  `actions/cache` rejects `../`), the corpus is pinned to an upstream
  commit, and `LUNA_SNES_TEST_REQUIRE=1` makes a missing golden ROM a
  failure instead of a silent skip (`LUNA_GAME_TEST_REQUIRE=1` for the
  local commercial-ROM goldens).

## [1.24.0] — 2026-09-17

Three asks from the OpenSNES report of 2026-09-17, written while their
example corpus went from 35 to 84 of 85 examples covered by `luna test`.

### Added
- **`[asserts.ppu]` in `luna test` manifests** — assert the PPU
  registers, keyed by the field names `luna state --out -` already
  prints under `ppu` (`inidisp`, `bgmode`, `tm`, `setini`, `m7a`, …),
  with the `[asserts.values]` comparator grammar and per-`[[checkpoint]]`
  tables too. A `.` steps into the arrays and tables the same JSON
  prints: `windows.0` is WH0, `bgs.1.h_scroll` BG2's scroll, `cgram.16`
  palette 1's colour 0. The vocabulary *is* the state JSON, so it cannot
  drift from what the runner observes, and values may be signed
  (`m7a = -256`). This is the only handle for an example whose sole
  frame-boundary observable is a register — an HDMA gradient rewriting
  INIDISP per scanline, a Mode-7 matrix with no RAM shadow, windows
  programmed as raw `$2123` writes — where the alternative was asserting
  a library shadow (your own bookkeeping, not the PPU) or a whole-frame
  `fbhash`.
- **`[asserts.dsp]` names the per-voice read-back registers**:
  `V0_ENVX`…`V7_ENVX` (`$x8`) and `V0_OUTX`…`V7_OUTX` (`$x9`) — the pair
  a test reaches for to ask "is this voice actually sounding?". The name
  table covered the configuration registers only; the raw hex index
  (`"08"`) still works and agrees.

### Fixed
- **`luna run --native-res` now writes the native frame it hashes.**
  `--print-fbhash` honoured the flag but `--screenshot` did not, so a
  human diffing the saved PNG saw the averaged 256×224 view of a frame
  the harness gated on at 512×448. `luna state` and `luna diff` were
  already consistent. `--bg N` is a single-layer debug render with no
  native form and stays 256 wide.

## [1.23.0] — 2026-09-14

The last rows of the 2026-09-11 audit: the SA-1's register, memory and
DMA model, and the two PPU items left open — each read line for line in
ares and Mesen2 before the code moved.

### Fixed (PPU)
- **CGRAM accesses during the picture land where the PPU is looking.**
  While the picture is being drawn (display on, a picture line, H-clocks
  88..1096) the PPU owns CGRAM: a `$2122` write or `$213B` read hits the
  entry the PPU last fetched for the pixel under the beam, not CGADD —
  which still advances (ares `io.cpp:47-61`, `dac.cpp:158`; Mesen2
  `InternalCgramAddress`). luna used the CPU's address. The bus brings
  the line up to the access dot first, so the entry is the current
  pixel's; a palette DMA fired with the screen blanked or in HBlank is
  untouched, as before.
- **Overscan pictures are displayed.** A frame that starts with SETINI
  bit 2 set is 239 rows tall (PPU lines 1..=239), as ares and Mesen2
  output it; luna timed those 15 lines since v1.20.0 but never showed
  them. `luna state --screenshot`, `render_frame_rgba`, fbhash, the
  native capture (512×478) and the GUI follow the frame's height —
  `Emulator::frame_height` says which. A game without overscan is
  byte-identical to before (41-title A/B).

### Fixed (SA-1)
- **SA-1 registers are split by CPU side.** The S-CPU could read and
  write every SA-1 register; on hardware it reads only SFR (`$2300`) —
  everything else in `$2200-$23FF` is open bus (Kirby Super Star polls
  `$2301` 2.9 million times and must not see the SA-1's own flags) — and
  writes only its own control, vectors, super-MMC banks and protection;
  the SA-1 owns its enables, the timer, DMA, the bitmap file, the math
  unit and the VLBP; `$2231-$2237` is shared. A write to the other side's
  register is dropped. HCR / VCR are latched together by the `$2302` read.
- **SA-1 normal DMA** decoded its source through the S-CPU's bus map
  and ignored the DCNT device fields. It now moves bytes between the
  devices DCNT names (ROM through the SA-1's map, BW-RAM and I-RAM by
  raw offset), charges the SA-1 its per-byte steps — the SA-1 stalls for
  the transfer, as it does inside ares' `dmaNormal` — and leaves DMA
  enable set at completion, as both references do.
- **SA-1 BW-RAM bitmap view.** The SA-1 sees BW-RAM as a bitmap through
  `$60-$6F` (one pixel per address, 4 or 2 bpp per BBF `$223F`) and
  through the `$6000-$7FFF` window when CBM bit 7 is set; its linear
  view spans `$40-$5F`. None of the three existed.
- **SA-1 VLBP** advanced on the `$230C` read and masked its data. It
  advances on the `$2258` write in fixed mode and on the `$230D` read in
  auto-increment mode, returns the unmasked window, and reads its data
  on its own bus (never a register), as ares does.
- **SA-1 BW-RAM protection powers up armed:** both write enables clear
  and BWPA `$0F`, so BW-RAM refuses writes until a game enables one side
  — luna powered up with everything writable.

## [1.22.0] — 2026-09-14

### Added
- **`luna profile` measures per frame.** Every row now carries
  `per_frame: {max, max_frame, mean, frames}` — its master cycles in the
  worst completed PPU frame (and which frame), the mean over every
  completed frame of the window, and the frames it ran in; the report's
  `frames` is the denominator, and the table gains a `max/frame` column.
  `--budget SYMBOL=MCLK` (repeatable) gates on that maximum: exit 1 with
  the frame named when a routine overran its VBlank budget, exit 2 for a
  symbol the `.sym` does not know. The MCP `take_profile` result carries
  the same `frames` / `per_frame` fields. (`OpenSNES` R-B.)

## [1.21.0] — 2026-09-12

The OpenSNES exchange of 2026-09-12: the fbhash switch we asked to ship
on its own, and the five small asks that pair with it so one pin and one
re-baseline cover them together.

### Changed
- **fbhash v2.** `fbhash` — `luna run` / `luna state --print-fbhash`,
  the `luna test` manifest key, and the MCP `frame_hash` tool — is now
  FNV-1a 64 over the raw RGBA bytes of the displayed frame (offset basis
  `0xcbf29ce484222325`, prime `0x100000001b3`), a pinned function that is
  stable across toolchains and architectures by construction. v1 used
  the standard library's `DefaultHasher`, whose algorithm is not
  guaranteed to stay the same between Rust releases — yet the guide told
  you to commit those values. **Every existing `fbhash` changes.** Run
  `luna test --update` once per corpus to regenerate the manifests in
  place (formatting and comments preserved); the golden suite's SHA-256
  is untouched.

### Added
- **`luna test --report json` echoes the power-on pair.** Each test now
  carries `"power_on": "random", "seed": 12345` (deterministic runs:
  `"zero"` / `"ones"` with `"seed": null`), so a red `random` run is
  reproducible from the report alone.
- **`luna profile --pc-set <PATH>`** writes every distinct 24-bit PC
  executed in the profiled window, sorted, one little-endian `u32` each
  — the raw input of a code-coverage tool.
- **Joypad 2 scripting.** `luna state --input2` and the `luna test`
  manifest key `input2` (top-level and per `[[checkpoint]]` leg) drive
  the second pad with the `--input` grammar; an MCP capture's
  `script_p2` replays headless.
- **`--peek` reads the DMA channel registers.** `$4300-$437F` returns
  the channel file (`$FF` at power-on) instead of the register band's
  `0` — reading them has no side effect on hardware either. The probe
  for a crt0 that clears them: `--power-on random --peek 00:4300:10`.

## [1.20.0] — 2026-09-12

The faithful-port release: five lots from the 2026-09-11 subsystem audit,
each read line for line in ares and Mesen2 before the code moved — the
hardware VBlank line, what happens when the CPU touches the PPU while it
is drawing, the SA-1's character conversion, the power-on machine, and a
round of tooling robustness.

### Fixed
- **VBlank starts on the hardware line in both regions.** It followed the
  console region — 225 on NTSC, 240 on PAL — and the overscan bit of
  SETINI (`$2133` bit 2) was read nowhere. Both references derive it from
  overscan alone (ares `ppu/io.cpp:641`, Mesen2 `SnesPpu.cpp:559`), so
  every PAL title without overscan was getting its NMI 15 lines late, 15
  extra HDMA lines on dead table entries, and its VRAM and OAM writes
  refused on lines 225 to 239; an NTSC title that enabled overscan lost
  the same 15 lines the other way. `vdisp` is now recomputed on the
  `$2133` write, as ares does (Mesen2 latches it once per frame).
  Residual: the framebuffer still stores 224 rows, so a 239-line overscan
  picture is timed correctly but its last lines are not displayed.

- **Accesses during the active display follow hardware.** `$2104` writes
  and `$2138` reads are no longer dropped: they land at the sprite
  evaluation is looking at, as on hardware (ares `io.cpp:31-45`; Mesen2
  names Uniracers as the title that depends on it). VRAM reads, and the
  read buffer behind them, return 0 while the PPU owns the bus instead of
  handing out real data. Residual: CGRAM accesses during the picture still
  use the CPU's address rather than the PPU's internal one.

- **Clip-to-black runs before the colour math**, not after it. The CGWSEL
  7:6 region zeroes the main colour and turns halving off, then the blend
  runs (ares `dac.cpp:121-133`; anomie: "clip … to black (before math …
  the only difference is that half math will not occur)"). luna clipped
  afterwards, which turned every clipped pixel solid black and hid the sub
  screen or the fixed colour an addition should still show.
- **SA-1 character conversion is a faithful port.** Type-1 decoded the
  CDMA register with its colour-depth and width fields swapped, read 4bpp
  pixels MSB-first, and converted the whole transfer in one pass when the
  DMA was triggered. Hardware converts one character at a time, on the
  S-CPU's own BW-RAM reads, and answers out of I-RAM (ares `dmaCC1` /
  `dmaCC1Read`). Type-2 ignored the `$2240-$224F` register file entirely;
  it now converts one tile row per BRF half, with the 4-bit line counter
  ares keeps.
- **The SA-1 honours the CCNT wait bit.** Bit 6 (RDYB) parks the chip; its
  timer keeps running. luna ran straight through it.
- **SA-1 ROM is mirrored** for carts smaller than the 4 MB the super-MMC
  addresses, instead of reading open bus past the end.
- **The GUI stops freezing the picture at a scene cut.** It held the last
  frame across up to 8 consecutive forced-blank frames before showing
  black; Kirby Super Star blanks for 31 frames before its intro's star
  transition, so the display sat on a stale picture for ~130 ms and only
  then went black — read as a stutter. The hold is 2 frames now (~33 ms),
  which still absorbs the isolated blank frame it exists for.
- **Two MCP tool arguments no longer kill the request.** `render_palette`
  with a large `cell` overflowed its byte count to zero and then indexed
  an empty buffer; the swatch size is now clamped to 256 px. A
  `search_memory` pattern longer than WRAM indexed past the end of the
  slice; it now matches nothing, as it must.
- **`pause` is no longer lost.** The flag was cleared after the emulator
  lock was acquired, so a pause sent while another tool still held the
  emulator was thrown away and the run went the whole way with
  `interrupted: false`. The flag is cleared when the request starts,
  before queueing for the lock, and `step` is interruptible too — a long
  `step` used to hold the lock to the end, so nothing else could even be
  served.
- **Debug peeks and pokes walk the 24-bit address**, so a range that runs
  off the end of a bank continues into the next one. Two bytes poked at
  `$7E:FFFF` landed at `$7E:FFFF` and `$7E:0000`, clobbering the direct
  page instead of writing `$7F:0000`.
- **The CLI hex parser rejects non-ASCII input** instead of panicking on a
  character boundary. `--assert '7E:0000=aéb'` aborted the process; it now
  reports a parse error. Same parser behind `--assert-aram`,
  `--assert-vram`, `--assert-cgram` and the `luna test` manifests.
- **The diagnostic logs stop at a cap** (about one million events for the
  mailbox, SA-1 and WDM logs, matching the Nocash log's existing limit).
  A log the caller forgets to drain used to grow until the process died —
  the MCP server is long-running, and a game polling `$2140` produces
  millions of events per second. Draining re-opens capture.
- **Panic output is silenced per thread, not process-wide.** The hook was
  swapped around every stepping call — about 1700 times a second from the
  GUI — which muted panics on the UI, audio and windowing threads almost
  all of the time, and could leave the silent hook installed for good if
  two threads stepped at once.
- **`--power-on random` now randomises the PPU's registers, latches and
  both chip MDRs**, not only RAM — the second half of issue #224, ported
  from ares `PPU::power`. Overscan, interlace and BGMODE still come up
  clear, as ares sets them explicitly, and a seed still reproduces the
  exact machine. `zero` and `ones` leave the registers deterministic.
- **DMA channel registers power up at `$FF`** in every mode, and a reset
  restores them, as both references do (ares `cpu.hpp:217-251`, Mesen2's
  constructor); `$420B` / `$420C` still come up clear. A game reading
  `$43xx` before writing it saw zero. Note for ROM authors: a transfer
  count must now be written in full — leaving the high byte of `$43x5`
  alone asks for `$FFxx` bytes, exactly as on hardware.

### Changed
- Three regression baselines re-recorded: two PeterLemon PPU demos and one
  SPC700 audio ROM, all three run as PAL by the harness, whose animation
  phase moves with the corrected VBlank line. Street Fighter II Turbo (E)
  renders identically before and after, with the same NMI count.

## [1.19.0] — 2026-09-12

The audit release: the 2026-09-11 review of every subsystem against ares
and Mesen2 turned into eleven faithful-port fixes, each with a regression
test — including the one a player sees, a strip of stray pixels along the
bottom edge of the picture.

### Fixed
- **Cartridge detection**: the map mode byte counts only when it is one of
  the exact documented values; otherwise the layout comes from where the
  header was found (ares `board()`). Contra III (`$53`) was being loaded
  as an SA-1 cartridge.
- **`$420D` MEMSEL**: writes now persist (they were applied to a
  per-instruction copy and lost), and MEMSEL powers up and resets to
  SlowROM whatever the header says. Games whose header disagrees with
  what they write now run at the right speed (Super Bomberman enables
  FastROM; Mortal Kombat II never does).
- **PAL audio**: the SPC700 clock ratio now uses the console's master
  clock. PAL consoles ran the SPC against the NTSC clock, about 0.9 %
  slow (flat music, GUI audio underruns).
- **SA-1**: the SA-1 CPU now takes its IRQ (through CIV) and NMI (through
  CNV). Timer, DMA and S-CPU interrupt sources were modelled but never
  delivered, so a SA-1 `WAI` could not be woken by an interrupt.
- **PPU**: Mode 5 uses the Mode 2 priority order and Mode 6 its own ares
  order (both used Mode 1 minus BG3). OAM priority rotation starts at
  sprite `byte address >> 2` and follows the live address (it started at
  half the right sprite).
- **HDMA** honours the `$43x0` direction bit (B→A channels wrote the
  table into the PPU instead of reading it).
- **Reset** keeps the Mouse / Super Scope on their ports, and clears
  `$420B` / `$420C` (HDMA kept running from stale tables after a reset).
- **APU ports**: `$2140-$2143` are mirrored across `$2140-$217F`; a `$F3`
  write through a `$F2` index of `$80` or more is dropped (read-only
  mirror).
- **Sprites** are fetched one line ahead of the row they appear on, as on
  hardware. Every sprite was drawn one row too high since the framebuffer
  line origin landed, and a sprite parked just below the picture leaked
  its top row onto the last visible row — visible as a strip of stray
  pixels along the bottom edge (reported on Kirby's Dream Land 3's
  level-select map; present since v1.12.0).
- `state --until-frame F --input …` now applies its checkpoints. The
  checkpoint chase spent from the `-n` budget (issue #126), whose `state`
  default is 1000 instructions — exhausted before the first checkpoint —
  so every scripted press was silently dropped while the frame-bounded run
  went on without it. Under `--until-frame` the chase is bounded by frames
  instead, and only checkpoints past the target frame are dropped; `-n`
  runs keep the #126 semantics. Reported by OpenSNES (2026-09-11).

### Changed
- Regression baselines re-recorded: the 3 smoke screenshots and 14 golden
  ROM hashes (12 commercial titles + InterlaceRPG + StarWars) for the
  sprite line fix, the Super Bomberman smoke + audio goldens (FastROM now
  enabled) and the 8 PeterLemon SPC700 PCM hashes (their harness boots as
  PAL). A new test proves one emulated second yields 32 040 samples in
  both regions.

## [1.18.0] — 2026-09-09

The OpenSNES report release: the six lots of the 2026-09-08 compiler-work
report (#222–#227) — frame-indexed capture everywhere and `luna diff`,
master cycles split by consumer, `--power-on random`, memory-trace
origins with `--trace-writes`, and `luna profile` — so the last three
OpenSNES prototypes (`frame_compare.py`, `steps_to_frame.py`,
`cyclecount.py`) can retire.

### Added
- `luna profile rom.sfc [-n N | --until-frame F] [--from-frame F]` (#227):
  real master cycles per symbol. Every step credits its cycles — bus +
  internal cycles plus the DMA / HDMA / refresh stalls charged during
  it — to the instruction's address; the report folds those onto the
  nearest `.sym` label (FastROM-mirror aware, HiROM `c0:` labels) or a
  256-byte page, heaviest first, with `idle_mclk` (parked `WAI`/`STP`)
  and `pct`. Text table + `--out` JSON. API `enable_profile` /
  `take_profile` (folded) / `take_profile_raw`; MCP `enable_profile` /
  `take_profile`. Replaces static per-instruction weight estimates.
- Memory trace `origin` (#226): every event says who performed the
  access — `cpu`, `dma<n>` or `hdma<n>` — and DMA / HDMA writes to the
  B-bus (`$21xx`) and the A-bus now land in the same stream as CPU
  accesses (they were invisible to `--mem-trace` before; only the VRAM
  ports reached `--dma-trace`). New CSV column `origin` (appended),
  MCP `take_mem_trace` field `origin`, `Emulator::enable_mem_trace_filtered`
  with an explicit offset list + writes-only, and the CLI sugar
  `--trace-writes 2121,2122,420C` (with `--mem-trace`). Memory
  watchpoints (`run_until_mem_write`, `bp_add mem`) fire on DMA / HDMA
  writes too. The Event Viewer keeps plotting DMA writes from the DMA
  trace only (no duplicates).
- `luna diff a.sfc b.sfc --frames 200,400 [--tolerance N]` (#225): two
  ROMs run side by side in one process, the displayed frame hashed at
  every PPU frame, `MATCH` / `DIFF` per requested frame (a match may sit
  up to `tolerance` frames away — the boot-length offset a codegen
  change introduces — and reports the offset). `--screenshot-dir` writes
  both pictures of every `DIFF` frame, `--out` a JSON report; exit
  0 / 1 / 2 like `luna test`. The "compare at equal frame" protocol
  OpenSNES ran as a script over ~20 `luna` invocations per frame.
- `--power-on zero|ones|random[=<seed>]` on `luna run` / `state` /
  `frames`, `power_on` + `seed` manifest fields in `luna test`, and
  `Emulator::set_power_on` (#224): what WRAM, VRAM, CGRAM (15-bit), OAM
  and APU RAM hold before the ROM boots. `random` is what ares does on
  power and Mesen2's `Random` RAM state; a seed reproduces the exact
  machine (an unseeded `random` derives one and prints it). Catches the
  boot bugs an all-zero machine hides (a missing forced-blank renders
  black from zero VRAM/CGRAM and passes). Default stays `zero`.
- `stats.mclk` / `stats.last_frame` (#223): every master cycle split by
  who consumed it — `cpu_active`, `cpu_wai`, `cpu_stp`, `dma`, `hdma`,
  `refresh` (+ `total`) — cumulative since reset and for the last
  completed PPU frame, an exact partition of `total_mclk`. CPU headroom
  per frame is now `last_frame.cpu_wai / last_frame.total`, and a boot
  zero-fill's cost is `mclk.dma`. `stats.instructions_active` counts the
  steps that executed an instruction (a parked `WAI` / `STP` tick is not
  one), the count that tracks code size — `instructions_executed` grows
  *faster* on an idle ROM that does *less*. `luna_core::mclk` /
  `Snes::mclk_acc` carry the accounting; save-states without it load
  with zeroed buckets.
- `luna run --until-frame F` and `luna frames --from-frame F` (#222):
  frame-indexed capture on every capture command, so a visual baseline
  is pinned to a PPU frame and survives codegen changes that shift the
  instruction count (`state --until-frame` already had it; the guide now
  documents all three with the baseline recipe).
- `luna state --schema` (#222): prints the JSON Schema of the `--out`
  payload (`EmulatorState` flattened + `peeks`), generated from the
  serialising types — no ROM needed.
- `--peek` reports **unmapped** bytes (#222): a range nothing maps still
  reads `$FF` like the open bus, but the stderr dump now says so and the
  JSON entry carries `unmapped = N`. New
  `Emulator::peek_memory_checked` / `luna_api::state_json_schema`.

### Fixed
- A soft reset now keeps APU RAM, as WRAM/VRAM already were (#224):
  ares `dsp.cpp:199` randomises it on power only and Mesen2's
  `Spc::Reset` never touches it; luna rebuilt the APU with zeroed ARAM.
  The SPC700 / DSP / mailbox state still returns to power-on.
- Guide: the state-JSON table placed `nmis_serviced` / the frame count
  under `stats`; they live in `scheduler` (#222). `--peek` help now says
  COUNT is hex.

## [1.17.0] — 2026-08-09

The zero-probe release: `[asserts.dma]` buckets exactly like the
validated probe (#217) and `[asserts.oam]` asserts decoded sprite
structure (#218) — every one of the 19 OpenSNES Python probes now has
a manifest shape, so the Python harness can retire.

### Added
- `luna test`: `[asserts.oam]` — decoded sprite asserts over the same
  OAM decode the sprite viewer uses (#218): `visible = N` counts
  on-screen sprites (`0 <= y < 224`, `-32 < x < 256`) and
  `[asserts.oam.sprites.N]` asserts per-sprite `x`/`y`/`tile`/
  `palette`/`priority`/`w`/`h` (comparator grammar) plus
  `hflip`/`vflip` booleans — retiring the last raw-OAM golden
  workaround.

### Fixed
- `luna test`: `[asserts.dma]` now buckets exactly like the probes'
  `--dma-trace` CSV parse (#217). Both ceilings count only the VRAM
  data ports (`$2118`/`$2119`) — OAM/CGRAM/scroll-register (H)DMA
  writes no longer inflate `unsafe_writes` — and forced-blank bytes
  are excluded from `max_vblank_bytes` (no VBlank deadline under
  forced blank). A failing `unsafe_writes` now names the first
  offending write (frame, line, channel, VRAM word, source).

## [1.16.0] — 2026-08-09

The adoption-feedback release, same-day: the audio-RMS oracle reads the
real stream (#211), block asserts get free labels (#210), the six final
manifest capabilities land (#212) — every remaining OpenSNES Python
probe now has its manifest shape — and STAT78 reports PPU2 revision 3
like both references (#207).

### Added
- `luna test`: the final manifest capabilities (#212) — per-leg
  `mouse`/`superscope` scripts (the `--mouse`/`--superscope` grammars,
  ports 1/2), `[asserts.dsp]` on the S-DSP register file (names or hex
  indices; new `Emulator::dsp_registers()`), `[asserts.footprint]`
  non-zero-byte floors per space, `[asserts.dma]` discipline ceilings
  (`unsafe_writes`, `max_vblank_bytes` — classified from the DMA
  trace), `srm_in`/`srm_out` for battery power-cycle tests, and a
  `firmware = "dsp1b.rom"` gate that SKIPs (never fails) when the blob
  is absent — with `SKIP` lines, a skipped count, and JSON `skipped`
  fields.
- `luna test`: `[asserts.blocks]` entries accept an explicit `offset`
  field, turning the TOML key into a free label — two spaces at the
  same offset (e.g. VRAM[0] and CGRAM[0] after a double DMA) can now
  share one manifest (#210). The key-as-offset form is unchanged.

### Fixed
- `luna test`: `audio_rms_min` no longer reads a silent ring for a ROM
  that is audibly playing (#211). The APU sample ring holds 512 ms and
  drops **new** samples when full, so the runner's single end-of-run
  drain only ever saw the boot silence; it now drains during the run
  (frame-at-a-time under a `frames` bound, chunked under `steps`) and
  computes the RMS over the whole pooled stream — the same audio
  `luna run --audio-out` captures.
- STAT78 (`$213F`) bits 0-3 report PPU2 (5C78) revision **3**, matching
  both references (ares defaults `versionPPU2` to 3; Mesen2 reports 3).
  luna reported 2 through v1.15.0 — an unintentional off-by-one from
  the original diagnostic-registers commit, spotted by OpenSNES's
  open-bus sweep (#207). A game branching on the PPU version bits now
  takes the same path as under the references.

## [1.15.0] — 2026-08-09

`luna test` asserts v2 — the direct answer to OpenSNES's v1.14.0
adoption feedback (#205): the five assert kinds needed for their
remaining ~13 Python probes to become manifests, completing the
harness-retirement arc #181 started.

### Added
- `luna test` asserts v2 (#205, from OpenSNES's v1.14.0 adoption): the
  five assert kinds needed to retire their remaining Python probes —
  `[[checkpoint]]` tables with `delta` directions
  (`increased`/`decreased`/`changed`/`unchanged` vs the previous
  checkpoint) and per-checkpoint values; `{eq|ne|ge|gt|le|lt, width?}`
  comparator tables in `[asserts.values]` (bare ints stay `eq`);
  `[asserts.blocks]` byte-range equality in any space
  (`wram`/`vram`/`cgram`/`oam`/`aram`); `[asserts.trace]` minimum event
  counts (coprocessor liveness); and `audio_rms_min` (the "music is
  playing" oracle).

## [1.14.0] — 2026-08-08

The OpenSNES DX release: everything the SDK team asked for in issues
#168–#181, in one coherent drop. Full CLI↔MCP parity (an agent over MCP
now sees every trace, oracle and channel the CLI does), a much richer
debugging API (symbols v2 with an SPC address space, breakpoints v2,
narrowing search sessions, pokes for every memory space, per-frame
freezes, a tracked call stack), and `luna test` — the manifest-driven
test runner that finally gives homebrew a real CI story.

### Added
- `luna test` (#181) — the manifest-driven homebrew test runner: one
  TOML per test (`rom`, optional `sym`/`input`/`screenshot`, a
  `frames`/`steps` bound, and asserts on `wdm_empty`,
  `nocash_contains`, `fbhash` and symbol values), run in-process
  through `luna-api` with the CI exit-code contract (0 pass / 1 fail /
  2 usage). `--update` regenerates `fbhash` goldens preserving manifest
  comments; `--only` filters; `--report json` emits a machine-readable
  summary. New book chapter "Developing homebrew with luna" with a
  copyable GitHub Actions recipe.
- Tracked 65C816 call stack (#180) — opt-in `enable_call_stack` +
  `call_stack()` on `luna_api::Emulator` (JSR/JSL/RTS/RTL, BRK/COP and
  NMI entries; bounded at 256 frames; RTS-without-JSR tolerant),
  symbol-annotated, exposed as MCP tools, embedded in the state JSON
  while tracking (`call_stack`), and on the CLI as `luna state
  --call-stack`. Maintained API-side by the run loops — the CPU core
  is untouched.
- Pokes beyond WRAM + per-frame freezes (#178) — `poke_vram` /
  `poke_cgram` / `poke_oam` / `poke_aram` on `luna_api::Emulator` and
  as MCP tools (previously `poke_memory` silently skipped everything
  but WRAM), plus `freeze_add` / `freeze_remove` / `freeze_list`:
  cheat-style WRAM pinning re-applied at every frame boundary in every
  run path — including the GUI's interruptible run loop, so the three
  front-ends can never disagree about a frozen value.
- Narrowing memory-search sessions (#177) — `search_begin(width)` /
  `search_refine(op, value?)` / `search_results(limit)` on
  `luna_api::Emulator` and as MCP tools: the classic "find my variable"
  loop (`eq`/`ne`/`lt`/`gt` against a value, `changed`/`unchanged`
  against the previous snapshot).
- Breakpoints v2 (#176) — `bp_set_enabled` (disable without losing id /
  name / hit count), per-breakpoint hit counts (mem watches count at
  most one hit per instruction, matching the first-hit rule), an
  exposed `mirror` flag on watch creation (previously hardcoded on),
  and display names defaulting to the creating symbol. `bp_list`
  reports it all. API note: `Emulator::bp_add_exec` / `bp_add_mem`
  signatures grew `name` (and `mirror`) parameters.
- Symbols v2 (#179, closing the ARAM half of #171): the symbol table
  carries two address spaces (24-bit CPU bus + SPC700 ARAM) — load a
  wla-spc700 driver's `.sym` with `space: "aram"` (API:
  `load_symbols_spc(_str)`) without clobbering the game's CPU symbols;
  `disasm_spc` is now annotated and, with `peek_aram`, accepts ARAM
  `symbol` names. WLA-DX `[definitions]` constants resolve by name (and
  never annotate addresses). Name resolution is a binary search and
  parse dedup is sort-based — the old linear/quadratic scans are gone,
  so large `.sym` files stay fast.
- `luna state`: `--peek` results are mirrored into the `--out` JSON as a
  `peeks` array (`{spec, space, addr, bytes_hex, error?}`) so harnesses
  read peeks from the same machine-readable channel as the state instead
  of regex-parsing the stderr hexdump (#175). Existing top-level JSON
  keys are unchanged; failed peeks keep their slot with an `error`
  string. The stderr hexdump stays for humans.
- `luna mcp` preload flags (#174) — `--rom` (with beside-ROM `.sym`
  auto-detection), `--sym`, `--force-mapper`, `--force-region`: the
  session starts with the ROM loaded, so an MCP client's first `state`
  works without a `load_rom` round-trip. The MCP handshake now
  identifies the server as `luna` with luna's real version (previously
  rmcp's) and carries workflow instructions.
- MCP: persistence + media parity (#173) — `sram_get` / `sram_set`
  (base64 `.srm`, the `--srm-out` / `--srm-in` pair), `export_spc`
  (standard `.spc` v0.30 snapshot), `decode_sprites` (structured OAM
  list), and `screenshot` gained `native` (512×448) and `bg` (single
  layer 1..=4) modes. `Emulator::peek_vram` / `peek_aram` `count` is
  now `u32` (capped at `0x10000`) so a full 64 KB dump is one call —
  the CLI `--peek APU:0:10000` form works too.
- MCP: symbol parity (#171, CPU-space half) — new `load_symbols_str`
  (load `.sym` text with no host file), `clear_symbols`, and
  `symbol_for_addr` (reverse lookup) tools; `disasm_cpu` and
  `enable_mem_trace` now accept a `symbol` argument, and `bp_add` gained
  `hi_symbol` for symbol-bounded watch ranges. The ARAM-space tools
  (`disasm_spc`, `peek_aram`) stay numeric until symbols v2 adds an SPC
  address space (#179).
- MCP: full trace parity with the CLI (#172) — mechanical `enable_*` /
  `take_*` tool pairs for the dma, dsp (S-DSP writes), mailbox
  (`$2140-43`), `sa1_log`, `sa1_side_log`, `sa1_trace`, superfx, dsp1,
  and spc700 traces. PC-carrying events are symbolised like the CPU/mem
  traces; `take_dsp1_trace {decode_commands}` additionally returns the
  decoded DSP-1 command transactions (the `--dsp1-trace-commands` view).
- MCP: the CI determinism oracles are now reachable over MCP (#170) —
  `frame_hash {force_display, native}` (the CLI `fbhash=` value, 16 hex
  chars), `set_native_capture`, `wram_page_hashes {page_size}`,
  `wram_snapshot {include_data}` (stable FNV-1a-64 + optional base64
  image), and `loop_probe {max_steps}`. Hashes travel as hex strings
  because JSON numbers can't carry a full u64.
- MCP: headerless / checksum-invalid homebrew is now loadable over pure MCP
  (#169) — `load_rom` gained optional `force_mapper` / `force_region`
  params (the CLI `--force-mapper` / `--force-region` vocabulary), a new
  `load_rom_bytes` tool loads a base64 image with no host file (note: no
  firmware-folder lookup — check `missing_firmware`), and a new
  `set_port_device` tool plugs `joypad` / `mouse` / `superscope` into a
  port without touching the GUI or CLI (the `set_mouse` /
  `set_superscope` descriptions now point at it).
- MCP: the two SDK assert/log channels are now reachable over MCP (#168) —
  `enable_nocash_log` / `take_nocash_log` (the `$21FC` Nocash TTY, drained
  as `{text, base64}`) and `enable_wdm_log` / `take_wdm_log` (the `WDM`
  assert channel, drained as `[{pc, operand, symbol}]`). Parity with the
  CLI's `--nocash-out` / `--wdm-out`.

### Changed
- **BREAKING — save-state format v5** (#167): the ROM-identity hash binding
  a state to its ROM is now an explicit FNV-1a-64 over the raw ROM bytes
  (previously `std`'s `DefaultHasher`, unspecified across toolchains — a
  Rust upgrade could silently orphan every saved state), and the container
  plus all mapper/coprocessor blobs moved from bincode 1.x (EOL) to
  bincode 2. Both breaks share the one version bump: v4 and older `.luna`
  blobs are rejected with a clean version error — re-save from a live run.
  States are now portable across luna builds and toolchains
  (`docs/trace_determinism.md` gained a save-state section).

### Fixed
- `search_memory` hits in the WRAM high half are reported as `$7F:xxxx`
  — previously they leaked as impossible `$7E:1xxxx` addresses (#177).
- `wram_page_hashes` no longer panics the transport on an invalid
  `page_size` — it returns a typed `BadArg` error (#167, #182).
- `run_until_pc` catches core panics like every other run path — a
  crashing ROM surfaces as an error instead of aborting the CLI/MCP/GUI
  (#167, #183).
- `run_until_mem_read`/`run_until_mem_write` no longer clobber a
  caller-enabled memory trace: they ride the breakpoint registry (and are
  panic-safe by construction) instead of hijacking the mem-trace buffer
  (#167, #184).
- "Native capture is not enabled" is a typed usage error (`BadArg`), not
  a fake I/O error; fixed the stale `set_port2_mouse` rustdoc link
  (#167, #185).

## [1.13.0] — 2026-08-03

DSP-1 visibility, end to end. The cart coprocessor was the last one with
no trace surface: Super FX and SA-1 could both be proven to have
executed, the DSP-1 could not, so a divergence there had no
confound-free oracle to bisect against. It now has one, and it goes
further than a raw instruction dump — the byte stream can be read back
as command transactions, checked against the OpenSNES command table
without ever letting that table decide what it is looking at.

### Added
- **`--dsp1-trace` for DSP-1 (µPD77C25) visibility**
  ([#158](https://github.com/k0b3n4irb/luna/issues/158)) — parity with
  `--superfx-trace` / `--sa1-trace`, so a headless harness can prove the
  DSP-1 executed the same way it already can for the other two
  coprocessors. Three parts:
  - `dsp1.instructions_executed` in the `state` JSON: the
    coproc-liveness counter, readable **without** enabling any trace.
  - `--dsp1-trace` (+ `--dsp1-trace-max`): microcode execution **and**
    the CPU-side DR/SR port traffic in ONE interleaved stream
    (`seq,kind,pc,opcode,value,a,b,dr,sr,rqm`, `kind` = E/W/R/S) —
    because the question a driver author asks is "did my command byte
    land before or after the chip cleared RQM?", which two separate logs
    cannot answer.
  - `--dsp1-trace-ports`: restrict to the DR/SR transactions. The stock
    firmware idles in a two-instruction RQM wait loop, so a full trace
    spends its entire budget on idle spin before the interesting command
    lands (observed on Super Mario Kart: 200 000 events, all idle).
  On a port row `pc` is the **microcode** PC at the moment the CPU
  touched the port, not a CPU address — grouping by it is what makes a
  handshake legible (Super Mario Kart: four `R` sites hit 21 462 times
  each, i.e. a four-word result handed back one word per site, with the
  `S` polls clustered on the first of them).
  - `--dsp1-trace-commands`: the same capture grouped into **command
    transactions** — one row per command byte with the input words it
    consumed and the output words it produced, against the `OpenSNES`
    command table. Transaction boundaries come from the protocol (an
    8-bit `DRC` write opens a command), **never** from the table, so a
    stale word count surfaces as `status=mismatch` on that one row
    instead of silently mis-grouping the rest of the capture — a word
    count is documentation, and documentation must not be able to make
    the emulator look broken. Each row carries a `confidence`
    (`verified` / `documented` / `provisional`) so a disagreement can be
    weighed rather than taken as a verdict; open-ended operations
    (Raster, ROM dump) report their observed length and assert nothing.
    Two rows were settled by measuring rather than by reading a doc:
    `$02` Parameter is 7-in/4-out (stable over 112 consecutive Super
    Mario Kart transactions, promoted upstream on that evidence), and
    `$80` is Sync/Reset — 0/0, hammered 128x at boot to force the chip
    into command-wait. Only `$80` is named: an unrecognised byte
    behaves identically in the reference HLE dispatch, but identical
    behaviour is not identical meaning, so it stays `unknown`.
  Note the neighbouring flag names: `--dsp-trace` is the **audio**
  S-DSP, `--dsp1-trace` the **cart coprocessor**.

## [1.12.0] — 2026-08-01

Player comfort and debugging reach. The GUI gains the three things
anyone actually reaches for (fullscreen, gamepads, volume); the
audio-driver blind spot two downstream reports pointed at is now
instrumented; and the untrusted-input surface, the MCP wire contract
and the H/V-counter latch each gained the evidence they were missing.

### Changed
- **rmcp 0.8 → 3.1** (MCP 2026-07-28 support). Taken with evidence, not
  on a green compile: the new protocol contract tests exercise the
  catalogue, an argument/result round trip, the JSON-RPC error path,
  unknown-tool rejection and a full `load_rom` → `screenshot` → `state`
  agent loop — all pass unchanged against 3.1, so luna's observable MCP
  behaviour is preserved. The client-side `CallToolRequestParams` is now
  non-exhaustive and built through `::new(..).with_arguments(..)` (test
  code only; the server's tool definitions are untouched thanks to the
  macros). Bonus: this retires the `RUSTSEC-2026-0189` ignore in
  `deny.toml` — the DNS-rebinding advisory against rmcp 0.8's HTTP
  transport is fixed upstream, so the exception is gone rather than
  merely justified.

### Added
- **DSP / APU visibility for audio-driver debugging**
  ([#122](https://github.com/k0b3n4irb/luna/issues/122), asked for by
  OpenSNES while debugging its SPC700 arc through WAV captures alone):
  1. `state` JSON gains **`apu.dsp`** — the eight voices as objects
     (`keyed_on`, VOL L/R, pitch, SRCN, ADSR1/2, GAIN, ENVX, OUTX, live
     envelope + phase, BRR address, pitch accumulator) plus master
     state (MVOL/EVOL, EFB, KON/KOFF, FLG, ENDX, PMON/NON/EON, DIR,
     ESA, EDL), instead of eight parallel arrays. The flat `voice_*`
     arrays stay for existing consumers.
  2. **`--peek APU:OFFSET:COUNT`** reads ARAM instead of the CPU bus —
     verify an uploaded driver image or the `$F0-$FF` register page.
  3. **`--dsp-trace <PATH>`** (+ `--dsp-trace-max`) captures every DSP
     register write with an SPC-cycle timestamp as CSV
     `spc_cycles,reg,name,value`, `name` decoded (`V0_ADSR1`, `KON`,
     `FLG`, …) — the sequencing oracle for "did my KON/KOFF pulses
     reach the chip in the order I intended?", which is invisible in a
     WAV.
- **Fuzzing for the ROM-parsing surface** (`fuzz/`, cargo-fuzz): three
  targets covering `Cartridge::from_bytes` (auto-detect, header scoring,
  SMC/firmware stripping), the checksum-skipping `from_bytes_forced`
  path across all 8 mapper kinds, and the full parse → `Snes` →
  `reset` → step chain where an accepted-but-malformed cart reaches the
  mapper shims. First campaign: **~67 million executions, zero crashes**
  — the parser's clamps and mirrored indexing hold under adversarial
  input. Weekly in CI (+ on any PR touching `luna-cartridge` or
  `fuzz/`), with crash reproducers uploaded as artifacts and a minimized
  seed corpus committed so a fresh clone starts from real coverage.
- **MCP protocol contract tests** — the audit's "only front-end without
  a contract test" is closed. `luna-mcp-server/tests/protocol.rs` runs
  the real server against a real rmcp client over an in-memory
  `tokio::io::duplex` pair (no process, no ports, deterministic) and
  locks the wire behaviour: the discovered tool catalogue (plus every
  tool having a description and an input schema), an argument/result
  round trip, errors surfacing as JSON-RPC errors carrying luna's
  message, unknown-tool rejection, and a full `load_rom` → `screenshot`
  → `state` agent loop on a synthetic ROM. This is the evidence the
  pending rmcp 3.0 (MCP 2026-07-28) bump was waiting on.

### Fixed
- **`--input` checkpoints no longer overrun the `-n` budget**
  ([#126](https://github.com/k0b3n4irb/luna/issues/126), reported
  downstream by OpenSNES). Chasing a checkpoint's frame stepped the
  emulator *unbounded* and only then spent `-n`, so
  `luna state -n 100000 --input "900:0x8000"` ran to frame **910**
  instead of frame 12 — a run 75x longer than requested, in which a
  press scheduled far beyond the requested window still reached the
  ROM (the reported "first checkpoint latched at boot"). Checkpoint
  chasing now spends from the same budget as the run: `-n` is the total
  length with or without `--input`, and a checkpoint the run never
  reaches simply never fires. Fixed identically in `state`, `spc-dump`
  and `assets-dump` (`wram-trace` and `bench` already applied
  checkpoints inside their frame loops). CLI-level regression tests
  included.

- **The H/V-counter latch subsystem is now faithful end-to-end** (ares
  `cpu/io.cpp` + Mesen2 agree on all four): the WRIO (`$4201`) latch
  fires on the **falling** edge of bit 7 (luna had the polarity
  inverted), WRIO powers up high (`$FF`), SLHV (`$2137`) only latches
  while the line is high, and STAT78 bit 6 reads forced-1 without
  clearing the latch flag while the line is held low — closing the last
  named residual of the scorecard's PPU row.

### Added
- **GUI comfort trio** — the three most-visible player features:
  **fullscreen** (`F11` remappable hotkey + Emulation menu, borderless),
  **gamepad support** (up to two pads via gilrs, SDL-style mappings,
  fixed Mesen2-like layout, first pad = Player 1, merged with the
  keyboard), and a **volume slider + mute** (Settings → Audio, applied
  live in the audio callback, persisted to `~/.config/luna/audio.json`).
  The *Step frame* debugger hotkey moved from `F11` to `F6`.

## [1.11.0] — 2026-08-01

The audit release: an eight-PR sweep out of a full-project review — one
foundational rendering discovery (the hardware framebuffer line origin,
dormant under every frame since the project began), three accuracy
chantiers, a GUI-robustness batch, and the supply-chain/ops layer. The
accuracy scorecard now has no row below A−, with the PPU at **A**.

### Fixed
- **The framebuffer line origin is now the hardware's** — the root cause
  of PPU gap #7, found by pinning luna's HiColor chart against the
  hardware reference and a Mesen2 capture (luna's frame was pixel-perfect
  but one scanline late; the luna↔Mesen2 CGRAM write timeline was
  byte-identical, 3597/3598 events). Hardware displays PPU lines 1..=224:
  framebuffer row r is scanned during line r+1, and line 0 is the
  pre-render line (why real games set BGVOFS = -1). Three coordinated
  changes: `Ppu` renders line V into row V-1; a DMA B-bus write landing
  mid-line now partial-flushes the in-progress row with the pre-write
  state (the CPU-path flush, mirrored on the DMA path); and each line's
  HDMA transfer fires at the END of its line (ares `hcounter() >= 1104` —
  after the visible pixels of the row being scanned), lifting the
  2026-06-17 dot-276 deferral. Result: **16 PeterLemon corpus tests are
  now pixel-exact against their hardware reference PNGs** (WindowHDMA
  30938→0, Mode7HDMA, Perspective, Rings, HiColor64/3840/575Myst, the
  BGMap family, …; 36/42 improved, 3 within animation-phase noise), the
  HiColor64 tripwire is un-ignored as an active golden, and the whole
  golden suite re-anchored (verified against references + the commercial
  HDMA corpus: F-Zero, SCV4, Yoshi's Island, FF6, SMRPG, RPM Racing).
- **`$4211` TIMEUP is now the faithful ares model** — the last three
  deferred interrupt micro-timing terms are ported (ares `irq.cpp`):
  the H/V-IRQ assert point sits 10 clocks after the counters match
  (the detect→assert pipeline, including its wrap into the next line
  for `htime` near the line end), IRQs cannot trigger across a field
  boundary, a `$4211` read landing within 4 clocks of the raise sees
  the flag without acknowledging it (the RDNMI-hold mirror), and
  disabling both IRQ sources in NMITIMEN drops a held flag at once.
  Also found by measurement vs Mesen2: `$4210`/`$4211`/`$4212` now
  pass the CPU open-bus (MDR) bits through their undriven bit
  positions (bits 4-6 / 0-6 / 1-5) instead of returning zeros.- **PPU open bus is now the real two-chip MDR model** (ares
  `ppu1.mdr`/`ppu2.mdr`, Mesen2 agrees). Reads of the PPU1 write-only
  family (`$2104-06/08-0A/14-16/18-1A/24-26/28-2A`) return PPU1's
  data-bus latch; every other write-only `$21xx` register and SLHV
  return the **CPU** MDR (previously a single PPU-side latch answered
  for everything, updated even by writes); CGDATAREAD, OPHCT/OPVCT and
  STAT77/STAT78 now perform their partial updates, leaving the
  documented stale bits (CGRAM high-read bit 7, counter high-read bits
  1-7, STAT77 bit 4, STAT78 bit 5). Games that read write-only `$21xx`
  registers and depend on 65c816 open-bus behaviour now see the right
  byte. Save-state format bumped to v4 (PPU field layout changed).

- **GUI: emulation no longer depends on the audio stack** (#130). With
  no output device the ROM used to look loaded but nothing ever stepped
  the core (permanent black screen); the emu thread now always spawns
  (video-as-clock pacing, "running silent" menu notice), a dead cpal
  stream is rebuilt automatically every ~3 s and hot-swapped into the
  running thread (sound drops and comes back on its own when the device
  returns), a panicked emu thread no longer disables audio for every
  later ROM, keys no longer stay pressed after Alt-Tab, and hotkeys no
  longer fire while typing in a modal.

### Added
- **DSP-1 differential oracle** — the scorecard's last "grade capped by
  missing evidence" item is closed. New harness
  (`tests/dsp1_port_differential.rs` + `tools/mesen-dsp1-port-trace.lua`)
  compares the DSP-1's complete observable behaviour — the DR-port
  command/result byte stream — against a Mesen2 reference capture:
  **byte-identical over 380 783 events** across Super Mario Kart's
  title + demo race (60 s, no input). DSP-1 grade: B+ → A−.
- **Supply-chain & repo hardening** (#127-#129): cargo-deny (advisories
  / licenses / sources) in CI + weekly, SECURITY.md, issue
  and PR templates, a CI badge, and the Tom Harte suites now gate every
  PR that touches a CPU core. The declared MSRV is now the tested
  toolchain (1.95 — the old 1.85 claim never compiled), stale founding
  docs are bannered as historical, and closed investigations are
  archived.

### Changed
- **Save states**: format v4 (the PPU layout changed with the two-chip
  MDR model and the line-origin work). Older `.luna` states are
  rejected with a clear error — re-create them from the current build.

## [1.10.1] — 2026-07-18

Hotfix for a GUI display regression: the game frame sat under the menu bar,
leaving a black letterbox bar at the bottom of the window on every ROM.

### Fixed
- **GUI: the game no longer hides under the menu bar / bottom letterbox** (#123).
  The frame was centered in the *whole* window by the `pixels` scaling
  renderer, which knows nothing about the 28-px egui menu bar — so the top
  of the picture sat under the menu and a matching black bar appeared at the
  bottom (visible on every ROM next to Mesen2). The game is now drawn by
  egui itself: the emulator texture is registered with the egui renderer and
  painted aspect-correct in the area *below* the menu bar, so letterboxing
  is symmetric and resize-safe. Two follow-on fixes landed with it: the
  frame texture is created as `Rgba8Unorm` (non-sRGB) because egui-wgpu's
  `register_native_texture` contract expects gamma-space samples — the
  sRGB default double-converted and darkened every color — and the
  mouse→SNES-pixel mapping (Mouse / Super Scope) now derives from the
  actual on-screen game rect instead of the old `pixels` surface transform.

## [1.10.0] — 2026-07-15

The accuracy release. The CPU↔scanline phase work (#107 → #109) lands end to
end: on krom's `CPUBRA`, luna and Mesen2 now execute a **cycle-identical
instruction stream over 841 386 instructions** — and the `$4210` deviation
that opened the chain is retired for the faithful hardware rule. Around it:
`--force-region`, native 512×448 output for the OpenSNES interlace port, and
a golden-test net re-anchored on frames so it survives accuracy work instead
of penalising it.

### Fixed
- **CPU↔scanline phase locked — ares' two remaining timing terms** (#109,
  closing the chain opened by #107):
  - **read sample point**: the bus is now sampled four master clocks before
    the access ends (`step(cost−4); read; step(4)`, ares `cpu/memory.cpp`,
    Mesen2 `SnesMemoryManager::Read`) instead of at the end — every H-clock-
    dependent register read (`$4210`, `$4212`, `$2137`) observes the bus where
    hardware does, and traces/watchpoints timestamp at that point;
  - **deferred `dmaEdge`**: a `$420B` write only *arms* the transfer (ares
    `dmaPending`); the burst executes at the next bus access and is charged to
    the next instruction, where Mesen2's per-instruction trace places it. The
    DMA/HDMA realignment step now also uses the true in-flight access cost.
  Result: on `CPUBRA`, luna and Mesen2 are **cycle-identical over 841 386
  instructions — not a single per-instruction delta differs**. The phase is
  locked, so the faithful RDNMI rule (raise at H=2, readable-set hold in
  [2,6)) replaces #107's conservative masking: `WaveHDMA` polls exactly once
  on 139/139 frames while keeping the Terranigma / Chrono Trigger protection,
  and its HDMA table advances +3/frame on 446/449. Save-state version bumped
  (a pending-DMA field is serialized). Nine goldens re-baselined (eyeballed;
  the two moved PCM goldens have identical loudness/attack stats — LSB-level
  differences only).
- **CPU↔scanline phase: five faithful timing fixes** (#109), each read out of
  ares and verified by a per-instruction master-clock differential against
  Mesen2 — on krom's `CPUBRA` the two emulators now execute an **identical PC
  stream over 841 386 instructions with a total drift of −8 master clocks**:
  - the CPU's **reset sequence** (132 clocks + vector fetch, ares' `//H=186`)
    was never charged, so luna's entire CPU-vs-scanline phase ran 186 clocks
    early;
  - the once-per-scanline **DRAM refresh was not charged during DMA** — a
    64 KiB VRAM clear finished 15 840 clocks early;
  - the **refresh position** was pinned at 538 instead of ares'
    `530 + 8 − dmaCounter()` (531..538, aligned to the DMA clock), and fired
    one chunk late;
  - `STZ $420B` (no channels) paid an 8-clock DMA overhead hardware doesn't,
    and a real burst was missing ares' alignment + per-channel steps;
  - the **HDMA per-line cost** (scorecard/audit item #11) is now ares' model —
    8 clocks per A-bus read including the every-line table read, replacing the
    flat `18 + 8×bytes` — closing ~1 000 clocks of phase error per frame on
    HDMA-heavy scenes.
  The NTSC **short scanline** (line 240 of odd fields = 1360 clocks) is now
  representable: (H, V) derive from incremental counters instead of dividing
  the master clock. Audio validated by ear in the GUI; 18 goldens
  re-baselined (one-frame shifts, each eyeballed); the full HDMA commercial
  corpus swept clean.
- **Golden harness: the `CPUTest` family now runs as NTSC.** The old PAL
  forcing was calibrated against luna's too-fast boot: with cycle-exact
  timing (and per Mesen2, pixel-for-pixel), the ROMs' single-burst result
  table genuinely overruns PAL's VBlank and truncates mid-row. In NTSC both
  emulators render the full all-PASS table — and all 23 goldens pass with
  their existing hashes, now timing-invariant.

### Added
- **CLI: `--force-region <ntsc|pal>`** on every ROM-loading subcommand (`run`,
  `state`, `frames`, `wram-trace`, the dump commands), backed by
  `Emulator::set_forced_region` in `luna-api`. Overrides the cartridge header's
  country byte, changing the scanline count (262/312) and frame rate. Exists
  because the golden harness runs the homebrew corpus as PAL to match krom's
  reference captures, and a timing investigation (#109) must be able to
  reproduce that exact configuration — with `--mem-trace`, `--cpu-trace` and
  the Mesen2 differential attached — from the command line.

### Fixed
- **CPU: `$4210` (RDNMI) was readable too early, so `WaitNMI` poll loops ran
  the game twice per frame** (#107). The classic no-NMI idiom — `WaitNMI: BIT
  $4210 / BPL WaitNMI` — passed **twice** in one VBlank whenever its read
  landed in the first clocks of the VBlank scanline: luna handed the flag back
  *set* there but, being inside the window where the S-CPU forbids clearing it,
  could not clear it, so the very next poll passed again. Every demo in the
  PeterLemon corpus idles on that macro, so they all animated ~4/3x too fast
  (krom's `WaveHDMA` advanced its HDMA table +4 bytes/frame instead of +3),
  which made luna useless as a behavioural reference for porting them.
  luna now masks the flag below H-clock 6 of the VBlank scanline: a `$4210`
  read there sees it **clear** and still cannot clear it, which keeps the
  protection that an NMI handler acknowledging `$4210` must not starve a
  mainline poll of the same flag (Terranigma, Chrono Trigger). Verified
  against a Mesen2 headless trace of `WaveHDMA`: exactly one pass per frame,
  HDMA table pointer +3/frame. Note this masking is a **deliberate deviation**
  from ares and Mesen2, which both hand the flag back *set* in that window: the
  outcome actually hinges on where the poll loop lands relative to the
  scanline, and luna's lands inside the window where hardware's does not. The
  faithful rule needs cycle-exact CPU-vs-scanline timing first (#109); the
  masking is conservative — it can only make a poll retry, never double-fire.
  Three PeterLemon goldens were re-baselined (same clean picture, correct
  animation phase); no commercial-title golden moved.

## [1.9.0] — 2026-07-12

Debugger + toolchain polish from a joint review with Cooper (the OpenSNES
IDE): a leaner MCP debug surface (raw OAM, capabilities, interruptible run +
pause, mirror-folded watchpoints), a friendlier GUI (force-mapper, in-place
reload), and CLI flag parity for the PeterLemon reference-port workflow.

### Added
- **luna-gui: force the cartridge mapper** (#88). A ROM whose internal
  checksum is blank/invalid (much of the PeterLemon homebrew test corpus)
  used to load as a black screen, because layout auto-detection refuses to
  guess LoROM vs HiROM without a valid checksum and the GUI had no override.
  Now, on a detection failure an inline **"couldn't detect the mapper — load
  as LoROM / HiROM / ExHiROM / SA-1?"** prompt appears and loads the ROM in
  one click (no re-open); a **File ▸ Force mapper** submenu also pre-sets a
  sticky default for opening a whole test corpus. Auto-detect stays the
  default. New API `Emulator::load_rom_forced(path, mapper)` (the path-based
  sibling of `load_rom_bytes_forced`) backs it.
- **MCP `peek_oam`** (#89): read all 544 OAM bytes (512-byte low table +
  32-byte high table) directly, instead of pulling the whole `state()`
  snapshot for a sprite/OAM viewer. New `Emulator::peek_oam()` API + MCP tool,
  mirroring `peek_cgram`.
- **MCP `capabilities`** (#90): reports the luna release `version` and the
  live tool catalogue, so a client can feature-detect. (The handshake's
  `serverInfo.version` reports the rmcp library version, not luna's — this
  tool gives the real one.)
- **Interruptible run + `pause`** (#92): the MCP surface gains a `run` tool
  (no mandatory step budget — runs until a breakpoint, a `STOP`, or a
  `pause`) and a `pause` tool that stops an in-flight run. `pause` raises a
  shared flag *without* taking the emulator lock, so it lands while `run`
  holds it (rmcp dispatches each request on its own task); the run then
  returns with `interrupted: true`. Backed by
  `Emulator::run_until_break_interruptible(max_steps, &AtomicBool)` and a new
  `RunOutcome::interrupted`.
- **luna-gui: reload the ROM in place** (#93). *File ▸ Reload ROM* reboots the
  current ROM from disk, and *File ▸ Auto-reload on file change* watches the
  loaded ROM file and reboots when it changes — the watch-mode loop for an
  external SDK build (rebuild the `.sfc`, the running game restarts, no
  reopen). Off by default; the mtime poll is throttled and debounced one cycle
  so a mid-rebuild write isn't read half-written.
- **CLI flag parity** (#95, #85): `luna run` now accepts `--force-mapper`
  (like `state`/`frames`), so a checksum-invalid reference ROM can reach
  `--print-fbhash`; and `luna state` now accepts `--print-fbhash` and
  `--wdm-out`, so an input-driven (`--input`) test can also emit the
  cross-arch visual baseline and keep the WDM/`SNES_ASSERT` oracle. `run` and
  `state` produce the same `fbhash` for the same displayed frame.

### Fixed
- **Memory watchpoints now fold address mirrors** (#91). A watchpoint on a
  WRAM or MMIO address used to fire only on the exact 24-bit bank, so a game
  touching the same byte through a mirror (`$00:0500` vs `$7E:0500`, or
  `$00:2100` vs FastROM `$80:2100`) slipped past silently. Watches set through
  the API/MCP now match every mirror of the WRAM low 8 KB and the MMIO windows
  by default; bank-exact matching is still available at the registry level.

## [1.8.0] — 2026-07-07

Input recording — the record half of luna's input replay, requested and
validated by Cooper (the OpenSNES IDE) for one-click bug repros and
gameplay regression tests.

### Added
- **Input recording** (#83): capture what you actually play and export it
  as the existing `frame:mask` `--input` script — the record half to match
  luna's replay half. In the GUI, *Emulation → ● Record input* toggles
  capture (with a red **⏺ REC** badge) and writes a replayable `.input`
  file to `~/.local/luna/recordings/` on stop. New `luna-api` surface
  (`start_input_capture` / `take_input_capture` / `is_capturing_input`,
  `input_capture_to_script`) records only per-port mask *changes*, so files
  stay tiny; also exposed as the MCP `start_input_capture` /
  `take_input_capture` tools. Only Player 1 changes are recorded (Player 2
  is captured but written commented-out, since `--input` is single-port).
- `--input` now also accepts `@<file>` to read a script from a file, and
  the script grammar allows `#` comments and newlines — so an exported
  recording replays directly with `luna state --input @recording.input`
  (pair a save state via `--load-state` for a mid-game capture).

## [1.7.0] — 2026-07-06

The GUI interactive debugger — breakpoints, watchpoints, and stepping
(epic #63 P4, closing the interactive-debugger epic on the luna side) —
plus CLI symbol-name assertions.

### Added
- **GUI breakpoints & stepping** (#68 — epic #63 P4, completing the
  interactive-debugger parity): click a CPU-disassembly row to toggle an
  exec breakpoint (red gutter dot); a Breakpoints panel lists/removes them
  and adds memory watchpoints; on a hit the emulation auto-pauses with a
  halt banner, the disassembly jumps to the PC, and the Event Viewer's
  *Breakpoint* category shows the hit at its exact position. `F10` steps
  one instruction, `F11` one frame. The no-debugger hot path is unchanged;
  `run_until_break` now counts instructions and catches core panics like
  `step`.
- CLI `--assert` / `--peek` accept WLA-DX label names (`--assert
  r_done=EFBE`, `--peek monster_x:2`) resolved through the loaded `.sym`
  table — parity with the MCP `symbol:` args; the numeric forms are
  unchanged (#77). Frees the last downstream `.sym` parser.

## [1.6.0] — 2026-07-05

Interactive-debugger parity (epic #63, P1–P3) — the MCP surface now covers
the OpenSNES snesdbg workflows end-to-end.

### Added
- **WLA-DX `.sym` symbol support** (#67): `<rom>.sym` auto-detected next
  to the ROM (CLI `--sym` overrides); `disassemble_cpu` lines and the MCP
  cpu/mem traces annotate with the nearest label (`name+0xNN`); the
  address-taking MCP tools accept a `symbol` name; new
  `load_symbols` / `resolve_symbol` API + MCP surface — the two symbol
  parsers duplicated in the OpenSNES tooling become deletable
  (epic #63, phase P3).
- **First-class breakpoint/watchpoint registry** (#66): exec breakpoints
  and read/write memory watchpoints halt at full emulation speed via the
  existing trace hook points (zero overhead when unused). New API
  (`bp_add_exec/mem`, `bp_remove/clear/list`, `run_until_break` →
  `RunOutcome`) and MCP tools (`bp_add`, `bp_remove`, `bp_clear_all`,
  `bp_list`, `run_until_break`). Exec bps halt before their instruction
  (resume-friendly); watchpoints report the exact accessing PC, address
  and value (epic #63, phase P2).
- **15 new MCP tools** (#65): CPU/SPC700 disassembly with live-PC/M/X
  defaults, save/load state over the wire, CGRAM peek, the four debug
  renders (tilemap / VRAM tiles / palette / sprite sheet) as base64 PNGs,
  CPU + memory trace enable/drain with filters, and Mouse / Super Scope
  input — the MCP surface now covers the interactive-debugger workflows
  (epic #63, phase P1).

## [1.5.0] — 2026-07-05

The HDMA pillar closure + the 2026-07-05 project-review remediation.

### Fixed
- HDMA mid-frame enable is now a faithful port: a channel enabled after
  frame start runs from its stale table pointer (ares/Mesen2 semantics), not
  a re-read of the source address — closes audit row #9 (#58).
- HDMA indirect "last active channel" 1-byte reload quirk — closes audit
  row #10 (#57). **The HDMA/DMA pillar audit is now faithful on every
  visual/behavioral row**; the scorecard row moves B− → A−.

### Changed
- `luna-cli` internals split into focused modules with the crate's first
  unit tests — 19 tests pin every flag-parser (`--input`, `--mouse`,
  `--peek`, `--assert*`, `--mem-trace-*`). No behavior change (proven:
  `--help` and framebuffer hashes byte-identical) (#62).

### CI / docs / project
- CI clippy now runs `--all-features`, matching the local gate; Tom Harte
  CPU suites run weekly on a cron; new weekly headless-throughput perf
  guard (#59, #64).
- README homebrew demo grid (Mode 7 / HDMA wave / windows / gradient) — no
  commercial-game imagery (#60); repo description + topics set.
- Living accuracy scorecard: one current-truth table, Super FX / DSP-1 /
  S-DD1 graded for the first time, May/June review archived; accuracy
  fixes must now update their row in the same PR (#61).
- This CHANGELOG and CONTRIBUTING.md (#61); `.mailmap`; internal
  version-pin cleanup (#64).

## [1.4.0] — 2026-06-28

### Added
- **Windows x86_64 and macOS Apple-Silicon (arm64) binaries** — the release
  matrix now builds four native targets (zip on Windows, tar.gz elsewhere,
  SHA-256 sidecars) (#54, #56).
- Install docs for all four platforms, incl. the macOS Gatekeeper
  quarantine step (#55).

## [1.3.0] — 2026-06-26

### Added
- **Faithful Mesen2 Event Viewer** in the GUI debugger: register-access
  events plotted as coloured dots over the live frame at `(scanline,
  H-clock)`, 25-checkbox filter panel, decoded event list; captures PPU/CPU
  register writes, DMA and HDMA per-channel, with exact H-clock timestamps
  (#49, #51).

## [1.2.0] — 2026-06-24

### Fixed
- SA-1 HV-mode timer (faithful `SA1::step` port), faithful `nmiLine`
  ($4210 clear at VBlank end), and late-NMITIMEN.7 NMI delivery (#37, #39,
  #40).

### Added
- Self-contained Mesen interrupt-timing differential — confirms luna's
  observable NMI/IRQ cadence matches the reference (#41).

## [1.1.0] — 2026-06-22

### Added
- **SNES Mouse and Super Scope**, faithful ares ports: GUI device picker
  (Settings → Devices) with live pointer capture, plus headless scripting
  (`--port1/2`, `--mouse`, `--superscope`) (#27–#30).
- OpenSNES follow-up RFEs: `force_blank` trace column, `--until-frame`,
  `--assert-cgram`, trace-determinism guarantees doc (#31–#33).

## [1.0.0] — 2026-06-22

First stable release.

### Added
- Battery SRAM persistence (sidecar `.srm`) with periodic auto-flush;
  versioned, ROM-hash-guarded save states.
- Video-as-clock frame limiter — kills motion judder in the GUI.
- Commercial-title regression net (15 hardware-coverage goldens) and the
  SPC700 memory-result oracle.

## [0.3.x] — 2026-06-21 … 2026-06-22

- **0.3.3** — SPC700 audio accuracy finished (`$F0` wait-state dividers);
  reproducible accuracy corpus.
- **0.3.2** — frame/line/blank trace columns + mem-trace address filter
  (OpenSNES SDK RFEs).
- **0.3.1** — Star Ocean (S-DD1) plays past the intro.
- **0.3.0** — OpenSNES SDK harness: native asserts, SRAM persistence,
  memory breakpoints, poke/search/run-until/set-register, MCP tool
  promotion; **S-DD1 coprocessor**.

## [0.2.0] — 2026-06-20

### Added
- **First binary release**: Linux x86_64 + aarch64 tarballs with SHA-256
  sidecars, built natively by CI on `v*` tags.
- SA-1 bus-conflict contention; PPU OBJ-cache rendering performance.

## [0.1.0] — 2026-06-19

### Added
- Cycle-stepped SPC700 core (mid-instruction resumable) on a 2× SPC clock
  domain; SA-1 `$2225` per-side BW-RAM banking (fixes the Super Mario RPG
  attract demo).

## [0.0.1 – 0.0.4] — 2026-06-15 … 2026-06-17

(Of these early tags only `v0.0.2`, `v0.0.3` and `v0.0.4` were kept; there
is no `v0.0.1` tag.)

Early development: first public tags while the emulator grew from a booting
core to a playable machine — 65c816/SPC700/PPU/APU cores, LoROM/HiROM/ExHiROM
+ SA-1/Super FX/DSP-1 mappers, the `luna-api` introspection surface, GUI
debugger, MCP server, golden ROM suite and the differential-harness method.
