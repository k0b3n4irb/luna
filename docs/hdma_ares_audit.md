# HDMA / DMA — faithful-port audit vs ares (living document)

**Status: rows #1-#12 and #14 ✅/🔧 (2026-07-01, refreshed 2026-09-18).** The
HDMA table walk / transfer rows are a faithful port of ares + Mesen2. Open:
the 🔬 edge interactions (#13), one dead-read micro-divergence (#10 residual),
and the ⚠️ rows #16-#17 the 2026-09-11 audit found (DMA start edge,
same-channel HDMA abort — its #15 segmented-path cost is fixed 2026-10-10,
its #18 APU ports on the DMA B-bus fixed 2026-09-18) — none with known
game impact. The 2026-10-04 repository audit added ⚠️ row #19 (the DMA
B-bus decode is a second copy of the CPU's and has drifted from it) — not
yet checked against ares / Mesen2. (`HDMA_OVERHEAD_MCLK` no longer exists — retired
2026-07-15 by row #11's per-read `hdma_cost`.)
Reference: ares `ares/sfc/cpu/dma.cpp` + `timing.cpp` and Mesen2
`Core/SNES/SnesDmaController.cpp`. Governed by
`.claude/rules/hdma-dma-faithful-audit.md`. luna impl:
`crates/luna-core/src/dma/{controller,channel,bus}.rs`.

Legend: ✅ faithful · 🔧 was wrong, now fixed · ⚠️ known divergence (open) ·
🔬 unaudited.

## Why this exists

Two distinct latent HDMA edge-case bugs surfaced within days (2026-06), each
from one commercial title, each passing all 59 golden ROM tests. HDMA is a
pillar subsystem; until every row below is ✅, treat it as an approximation.

## Per-behavior comparison

| # | ares behavior (`dma.cpp` / `timing.cpp`) | luna | Status |
|---|---|---|---|
| 1 | **Transfer-mode patterns** `transfer()` offsets (mode 1/5→bit0, 3/7→bit1, 4→index) + lengths `{1,2,2,4,4,4,2,4}` | `TransferMode::pattern()` | ✅ match |
| 2 | **`validA` masks** — A-bus blocks `$2100-21FF`, `$4000-41FF`, `$4200-421F`, `$4300-437F` | `valid_a()` | ✅ identical masks |
| 3 | **Direction** 0=A→B (readA/writeB), 1=B→A — for general DMA **and HDMA** (`hdmaTransfer` → `transfer`, `dma.cpp:97-105,180`; anomie-regs: "this bit DOES affect HDMA") | shared `transfer_byte()` for both paths | 🔧 fixed (2026-09-11 audit) — this row claimed ✅ but only general DMA honoured the bit; HDMA always read A and wrote B. Test `hdma_b_to_a_direction_reads_the_port_into_the_table`. |
| 4 | **WRAM→WRAM suppression** — `addressB==$80` + A in WRAM ⇒ invalid (no write) | `b_offset==0x80 && is_wram_a()` | ✅ match (the Kirby $2180 path) |
| 5 | **Line-counter model** — full 8-bit `lineCounter--`, reload when `(lineCounter & 0x7F)==0`; a `$80`/low-7-zero header = 128-line entry | full-byte decrement, reload on `& 0x7F == 0` | 🔧 fixed (PR #6 — was `(ntlr&0x7F).saturating_sub(1)` → 1-line; Contra III logo) |
| 6 | **`hdmaActive() = hdmaEnable && !hdmaCompleted`** — per-line gate on the *live* HDMAEN; a channel enabled mid-frame runs from that point | `hdma_run_line` gates each channel on the live `hdmaen` bit and its `hdma_active` flag every line (the per-frame `hdma_started` lazy-start PR #3 introduced no longer exists — removed by row #9) | 🔧 fixed (PR #3 — Yoshi's Island) + row #9 (2026-07-01): the live per-line HDMAEN gate is faithful, and luna now keeps ares' stale state + `hdmaDoTransfer=true`-for-all at setup (no more lazy-init-from-source). |
| 7 | **Indirect address reload** — on a new entry read 2 bytes (`lo`, `hi`) into `indirectAddress` | reads `lo`+`hi` on reload | ✅ match (the common path) |
| 8 | **Frame-start init timing** — `hdmaSetup` at V=0 (`hcounter ≥ ~12`), `hdmaReset` clears completed/doTransfer for all | `hdma_init` at frame wrap | ✅ functionally; sub-dot H position not modelled (🔬 timing) |
| 9 | **`hdmaSetup` sets `hdmaDoTransfer=true` for ALL channels** (even disabled) when any HDMA is enabled (`dma.cpp:143`, Mesen2 `InitHdmaChannels:131`); a channel enabled mid-frame runs from its **stale** table pointer (no source re-copy) | `hdma_init` resets `hdma_active`/`do_transfer` for all 8, arms `do_transfer=true` for all when `hdmaen!=0`, sets up only the enabled ones from source; `hdma_run_line` no longer lazy-starts-from-source | 🔧 fixed — faithful port. luna previously invented a lazy-start-**from-source** (absent from both refs). Yoshi's Island (the canonical mid-frame `$420C=$F0` @ line ~12) renders correctly under the faithful model — screenshot-verified across 3 intro frames (text bands + HDMA gradient sky). Byte-identical fbhash on 7 other HDMA titles incl. the Contra III golden. Tests `hdma_mid_frame_enable_uses_stale_pointer_not_source`, `hdma_cold_mid_frame_enable_skips_transfer_first_line`. **A faithful port cannot regress a real game — real games are validated against the refs luna now matches.** |
| 10 | **Indirect "last active channel" 1-byte quirk** (`dma.cpp:162-169`) — a terminating (0 header) indirect reload still reads the pointer; but if this is the last active HDMA channel (`hdmaCompleted && hdmaFinished()`) only **1** byte is read (`indirectAddress = data << 8`, address ends one short, one fewer A-bus read) | `hdma_step_line(.., last_active)` mirrors ares `hdmaReload`: reads the pointer on a terminating header too, 1 byte when last-active else 2; controller computes `last_active` = no higher-indexed channel still active | 🔧 fixed — faithful port. Tests `hdma_indirect_terminator_on_last_channel_reads_one_byte`, `..._with_later_channel_reads_two_bytes`, `hdma_indirect_terminator_1byte_quirk_tracks_the_last_active_channel`. Visual no-op (das/a2a are dead after termination; the saved A-bus read is now charged exactly by row #11's `hdma_cost`) — proven byte-identical fbhash on 5 HDMA titles. **Residual:** a `0` header at *frame start* (`hdma_start_frame`, empty table) still skips the indirect pointer read — a distinct, even-more-theoretical dead-read divergence, not this row. |
| 11 | **Per-line table read for timing** — `hdmaReload` does `readA` of the header **every** active line (`dma.cpp:153`), even gap lines | `hdma_step_line` performs the read every line (consuming it only at counter==0) and returns the **A-bus read count**; `hdma_cost` charges 8 mclk per read + ares' `step(8)` + the two DMA-clock alignment steps (`timing.cpp:110-119`) | 🔧 **fixed 2026-07-15** — faithful cost model, `HDMA_OVERHEAD_MCLK` retired. luna's cost was ~5 mclk/line short on a 1-channel mode-2 table (~1 000 mclk of CPU phase error per frame). Verified by the Mesen2 per-instruction cycle differential (WaveHDMA drift +2 790 → +1 470 mclk) and the full HDMA corpus sweep. |
| 12 | **HDMA vs MDMA arbitration / mid-DMA pause** (`hdmaTransfer`/`dmaRun` set `dmaEnable=false`) | a long sync DMA is driven in scanline-bounded segments; HDMA fires at each crossed visible line via `sched_one_line` | 🔧 fixed (Phase 5 inc 1) — HDMA now preempts a mid-frame MDMA at scanline boundaries instead of being deferred to after the whole burst. Test `hdma_preempts_a_long_mid_frame_dma_at_scanline_boundaries`. Sub-line position (ares dot-276 `hdmaPosition=1104`) was line-granular — **inc 2 landed 2026-07-26 (end-of-line application point), see the note below**. |
| 13 | **`$420C` write mid-DMA, HDMA on the same line as MDMA, DMA during HDMA** edge interactions | 🔬 | unaudited |
| 14 | **Reset clears `$420B`/`$420C`** (`CPU::power(reset)` `channels[id] = {}`; anomie-regs: HDMAEN "$00 on power on or reset") | `Snes::reset` clears `mdmaen`, `hdmaen`, the MDMA cursor | 🔧 fixed (2026-09-11 audit) — HDMAEN survived a reset, so HDMA kept firing from the previous run's tables during boot. Test `reset_keeps_port_devices_and_clears_memsel_and_hdmaen`. The `$43xx` channel registers also return to their `$FF` power-on values on reset (`Dma::power_on`, `958ec06`, 2026-09-12). |
| 15 | **MDMA cost on every path** — `dmaEdge` wraps `dmaRun` in `step(8 - dmaCounter())` … `step(clockCount - counter.dma % clockCount)`; `dmaRun` = `step(8)` + per enabled channel `step(8)` + 8 mclk/byte, and `counter.dma` counts all of it (`Channel::step`, `timing.cpp:124-131`, `dma.cpp:16-22,45-48,108-122`). An HDMA that runs inside the burst skips both alignment steps (`timing.cpp:113,117`) and adds its `step(8)` + reads to the same counter. Mesen2 agrees (`_dmaClockCounter`, `SnesDmaController.cpp:75,99,206-218`), and anomie's timing document works the example | `mdma_cost` on the fast path; on the segmented path (HDMA armed) `Dma::mdma_clock` is that counter — preamble, 8 per channel started, 8 per byte, the clocks of an HDMA inside the burst — and `dma_edge_inner` realigns on its total | 🔧 fixed (2026-10-10). Two defects: the segmented path charged a flat 8 + 8/byte (no alignment, no per-channel 8, no realignment), **and both paths** computed the realignment from the preamble alone, where the references use the whole burst — 2 or 4 mclk off whenever the edge ran on a 6-clock access and `channels + bytes` was not a multiple of three. Tests `a_dma_burst_lasts_a_whole_number_of_cpu_clocks_since_the_pause` (anomie's four totals), `a_dma_costs_the_same_whether_or_not_an_hdma_is_armed`, `an_hdma_inside_a_dma_adds_its_clocks_to_the_burst_without_realigning`. Residual: the per-channel 8 is not counted when sizing a segment, so the line crossing inside a burst can be one byte late (line-granular already, row 12). |
| 16 | **DMA start edge** — the `$420B` write only sets `dmaPending`; the first following `dmaEdge()` just raises `dmaActive` ("Run one full CPU cycle", `timing.cpp:100-108,135-139`), and the burst runs at the edge **after** that | `$420B` arms `Dma::pending_mdma`; `SnesBus::dma_edge` (`snes.rs`) runs the burst at the **first** bus access after the write — no intermediate `dmaActive` cycle | ⚠️ gap (2026-09-11 audit) — one bus access early vs ares. Instruction-level placement already matches Mesen2's trace (issue #109). **Measured 2026-10-25 with the trace logger** (`docs/trace_logger_reference.md`): Mesen2 agrees with ares (`_dmaStartDelay`, `SnesDmaController.cpp:375-378`) — the opcode fetch after `STA $420B` comes before the burst there, after it in luna, so the next row's beam differs by the whole transfer (PeterLemon `CPUJMP`: `NOP` at V:18 in Mesen2, V:152 in luna). The two meet again within three instructions on `CPUADC`/`PHL`/`LDR`/`MOV`/`JMP`/`RET`; on `CPUMSC` luna stays 2-3 dots ahead after one burst. |
| 17 | **HDMA aborts the same channel's DMA** — `hdmaSetup` / `hdmaTransfer` clear the channel's `dmaEnable` ("HDMA will stop active DMA mid-transfer", `dma.cpp:146,175`), so `dmaRun`'s `while(dmaEnable && --transferSize)` exits with the remaining count left in `$43x5/6` | `hdma_start_frame` / `hdma_step_line` (`dma/channel.rs`) never touch `seg_running`; after the HDMA line the segmented MDMA **resumes** the same channel to completion (`Dma::run_mdma_segment`, `dma/controller.rs`) | ⚠️ gap (2026-09-11 audit) — only reachable when one channel is both in `$420B` and `$420C` and the burst crosses a visible line. |
| 18 | **APU ports (`$2140-$217F`) on the DMA B-bus; unmapped B-bus reads; MDR** — `readB`/`writeB` go through the full bus: `bus.read(0x2100 \| address, cpu.r.mdr)` / `bus.write(0x2100 \| address, data)` (`dma.cpp:70-83`), and every DMA/HDMA read latches `cpu.r.mdr` (`0` when `validA` / WRAM↔WMDATA blocks it, `dma.cpp:63-75`) | `DmaBusView::read_b` / `write_b` route `$40-$7F` to the APU mailbox (4 ports mirrored — the CPU path's rule; the stub fallback it once had is gone, 2026-11-08); unmapped A/B reads return the MDR; `DmaBus::latch_mdr` is called by the channel for every read (`read_a_valid`, `transfer_byte`) | 🔧 fixed 2026-09-18 (tests `a_dma_to_the_apu_ports_reaches_the_spc700`; goldens byte-identical). Residual: the APU is not clocked *within* a burst, so a mailbox read mid-burst sees the SPC as of the burst start — same granularity the CPU-side coproc had before `DmaBusView::tick`. |

| 19 | **One B-bus for the CPU and the DMA** — `readB` / `writeB` call the same `bus.read(0x2100 \| address, …)` / `bus.write(0x2100 \| address, …)` the CPU uses (`dma.cpp:70-83`, as quoted in row #18), so a DMA'd byte gets every side effect a CPU access to that register has | luna decodes the B-bus **twice**: the CPU path (`SnesBus::read_sampled` / `write_inner`, `snes.rs`) and the DMA path (`DmaBusView::read_b` / `write_b`, `snes.rs`). Reading both side by side, the DMA copy lacks or changes: **(a)** the picture gate — the CPU path refreshes `ppu.active_display` and `ppu.beam_dot` before *every* `$21xx` write, the DMA path only when `b_offset == CGDATA`, so a DMA'd VRAM / OAM byte is gated by whatever the last CPU PPU write (or the per-line refresh) left in `active_display`; **(b)** `$2100` INIDISP side effects — the OAM address reload when forced blank is released on the VBlank-start line (`reload_address_from_latch`) and the post-write `active_display` recompute exist only on the CPU path; **(c)** `$2137` SLHV (`latch_counters`, gated on WRIO bit 7) and the `$213B` CGDATAREAD catch-up flush + gate refresh are done by the CPU caller, so a B→A DMA reading those ports skips them; **(d)** the mailbox log records CPU accesses to the APU ports only — DMA traffic never reaches `mailbox_log`; **(e)** the dot is `self.hv().0` on the CPU path and `trace_hclock / 4` (the burst-start stamp) on the DMA path | ⚠️ gap — **found by the 2026-10-04 audit, not yet checked against ares / Mesen2.** Each item is a difference between luna's two paths, not yet a confirmed divergence from hardware; (c) and (d) are exotic, (b) matters for HDMA brightness fades to `$2100`. Past drift in the same place: the dropped `$2180` DMA writes (Kirby Super Star) and row #18. **(a) and the VRAM / OAM half of (e) fixed 2026-11-07, the CGRAM half on the cgram-per-byte-gate branch, see row #20.** |
| 20 | **The picture gate is per byte, on the byte's own line** — ares `writeVRAM` / `writeOAM` (`ppu/io.cpp`) and Mesen2 (`CanAccessVram`, `CanAccessOam`) lose a `$2118/9` / `$2104` byte when the screen is on and `vcounter() < vdisp`, at the moment of that byte; a DMA is a run of 8-master-clock slots (`dma.cpp`), so a burst that crosses the start of the `VBlank` or the frame return changes gate under its own feet (`VMADD` advances either way) | `DmaBusView` walks a `ByteBeam` (line, H clock) one 8-clock slot per byte (`DmaBus::tick`, plus 8 when a channel starts); `write_b` recomputes `ppu.active_display` from that line and `INIDISP` bit 7 before every `$2104` / `$2118/9` byte. A burst with no HDMA armed that writes OAM / VRAM / CGRAM and whose predicted end (`mdma_cost` plus the DRAM refresh) crosses a gate edge runs on the segmented path (`SnesBus::burst_crosses_gate`), cut at every line so the line scheduler runs between segments; any other burst keeps the single-lump path | 🔧 fixed (2026-11-07). Before: the gate was the last CPU PPU write's (stale in either direction) and the lump stamped the whole burst with its first line, so a 352-byte upload started on line 261 wrote all 352 bytes where the console keeps ~140 and loses the rest, and an upload started on line 223 wrote nothing where the console lands the bytes from line 225. Tests `one_block_dma_loses_its_end_after_the_frame_return`, `one_block_dma_started_in_the_picture_lands_from_the_vblank_line`, `a_burst_cut_at_the_gate_edge_costs_what_the_lump_costs` (same end clock as the lump), `strict_r1_rises_on_the_bytes_lost_after_the_frame_return`, `dma_trace_walks_the_bytes_across_lines_and_stamps_the_end`. **CGRAM half fixed (cgram-per-byte-gate branch):** the `$2122` gate and the partial flush use the write-instant beam (`DmaBusView::write_instant_beam`: the walker plus the slot `tick` charges after the write; byte i at P + 8 (i + 1), ares and Mesen2); a burst writing `$2122` with the screen on over a picture line boundary (`MdmaPlan::cgram_port`, `ByteBeam::line_crossed`) takes the segmented path so the scheduler runs between bytes; a byte landing past the line end flushes the start line to dot 256. Tests `a_cgram_byte_is_gated_at_its_own_clock_across_a_line`, `a_cgram_byte_at_the_1096_edge_lands_from_dot_274`, `the_cgram_burst_is_stamped_slot_by_slot`, `a_cut_cgram_burst_costs_what_the_lump_costs`, `a_cgram_burst_past_the_line_end_keeps_the_line_in_the_old_palette`. Residuals: the OAM / VRAM gate and the `--dma-trace` stamp still use the beam one slot early (a byte's gate is the slot's start, not its end); the beam carries no DRAM refresh (40 mclk at `dram_refresh_pos` of each line), so bytes after it are placed up to 40 mclk early (an A/B that added it to `ByteBeam` left the HTIME 80-175 chart byte-identical, so it is not what remains there); an A/B that flushed the CGRAM bytes at `dot - 22` (Mesen2 renders to `hPos - 22`) made the HTIME 150 / 175 charts worse (42348 / 30004 differing pixels against Mesen2, from 33676 / 25404), so the flush x stays the dot; on those charts luna still differs from ares-performance and Mesen2 (which agree with each other) at HTIME 150 and 175, cause open; the mem-trace stamps of a burst are the start's. |

## Fixed (regression-tested)

- **count-0 header = 128-line entry** — PR #6, test `hdma_header_low7_zero_is_a_128_line_entry`.
- **mid-frame HDMA enable** — PR #3 (live per-line gate) + row #9 (faithful
  stale-pointer setup), tests `hdma_mid_frame_enable_uses_stale_pointer_not_source`,
  `hdma_cold_mid_frame_enable_skips_transfer_first_line`.
- **indirect last-active-channel 1-byte quirk** — test
  `hdma_indirect_terminator_on_last_channel_reads_one_byte` (+ 2 companions).
- **HDMA direction bit** (row #3) — test
  `hdma_b_to_a_direction_reads_the_port_into_the_table`.
- **HDMAEN cleared on reset** (row #14) — test
  `reset_keeps_port_devices_and_clears_memsel_and_hdmaen`.

## Open work (priority order)

Rows #1-#12 and #14 are ✅/🔧. What remains — no known game impact:

1. ~~#11 cycle-accurate per-line HDMA timing~~ — **closed 2026-07-15** (see
   row #11: faithful per-read cost model, `HDMA_OVERHEAD_MCLK` retired).
   Still 🔬 under #13: the remaining edge *interactions* (`$420C` write
   mid-DMA, HDMA on the same line as MDMA).
2. Tiny residual under #10: `hdma_start_frame` skips the indirect pointer read
   on a `0`-header-at-frame-start (empty table) — dead reads, no observable
   effect; unify `hdma_start_frame`/`hdma_step_line` onto one `hdmaReload` port
   if ever closing the last micro-divergence.
3. ⚠️ rows #16-#17 (2026-09-11 audit; listed as **open** on the DMA row of
   `accuracy_scorecard.md`): DMA start edge, same-channel HDMA abort. (#15,
   segmented-path cost/realign, is 🔧 fixed 2026-10-10 (`efd9996`); #18, APU
   ports + MDR on the DMA B-bus view, 🔧 fixed 2026-09-18.)
4. ⚠️ row #19 (2026-10-04 audit): the DMA B-bus decode (`DmaBusView`)
   diverges from the CPU-bus decode in five places. To be read against
   `ares/sfc/cpu/dma.cpp` before any change; per this pillar's rule each
   confirmed item needs a regression unit test and the HDMA corpus run.

## Phase 5 inc 2 (sub-line dot-276 `hdmaPosition`) — ✅ LANDED (2026-07-26)

> **2026-07-26 resolution — the 2026-06-17 deferral is lifted.** The June
> attempt regressed the goldens because luna's **framebuffer line origin
> was off by one**, not because the whole-line renderer can't express the
> position: hardware displays PPU lines 1..=224 (fb row r is scanned
> during line r+1; line 0 is the pre-render line), while luna mapped line
> L to row L. Once the hardware origin landed (`flush_partial_scanline_inner`
> writes line V to row V-1) the faithful application point became a
> one-crossing move: `hdma_run_line` for line V now fires at the END of
> line V (after the row-V-1 render commits), matching ares' `hcounter()
> >= 1104` "after the visible pixels, before the next row" semantics at
> whole-line granularity. Every June symptom below was the OLD origin's
> artifact and is now gone — HiColor64, RedSpace9Bit, Mode7HDMA,
> Perspective, WindowHDMA, Rings and 10 more corpus tests are
> **pixel-exact vs their reference PNGs** (emulator captures of unverified provenance, `test_corpora.md` §2; 36/42 improved).
> A DMA B-bus write that lands mid-line also partial-flushes the
> in-progress row with the pre-write state (the CPU-path G6 flush,
> mirrored in `DmaBusView::write_b`). The suspected residual (per-BYTE
> clock advance within one burst, HiColor128, gap #7b) was not a DMA issue:
> #7b closed 2026-09-19 with the 65C816 interrupt-entry fix (ad8855f).

### The original 2026-06-17 deferral (historical — root cause was the line origin)


ares runs HDMA at `hcounter() >= 1104` (dot 276, `timing.cpp:76`) on each
visible line: the line's visible pixels (dots 0..255) are drawn *before*
that point, so a line's own HDMA transfer affects the **next** line, and a
CPU register write in late H-Blank likewise defers to the next line.

**This cannot be represented on luna's whole-line renderer without
corrupting output.** luna renders each scanline as one unit, so it has no
notion of "registers written after dot 276 only affect post-dot-276
pixels." A faithful port was implemented and measured against the golden
corpus; firing HDMA at dot 276 (transfer → next line) **regressed** the
known-good test ROMs:

- `HDMA/HiColor64…` — periodic **black horizontal lines** (per-block
  palette upload lands one line late).
- `HDMA/RedSpace…` — **black top scanline**, gradient shifted down one line
  (line 0 renders before its HDMA).
- `HDMA/Mode7HDMA`, `Mode7/Perspective` — **garbage band at the top edge**
  (line-0 matrix renders before its HDMA).

luna's existing model (HDMA applied at the scanline boundary, to the line
it affects) is what actually matches the hardware test-ROM images — all 58
goldens render correctly. So the boundary model is kept, and the *visual*
result is hardware-correct; only the sub-line **timing** of the HDMA
CPU-stall and of HDMA's preemption of an in-flight MDMA is line-granular
rather than dot-precise (a cycle-count gap with no known game impact).

**To actually land inc 2** luna would need a per-dot / sub-line renderer
(render dots 0..275 of line L, run HDMA, render the rest), or a register
write-log replayed per dot at scan-out. That is a PPU-architecture change,
out of scope for the DMA pillar. Reopen here if a per-dot renderer lands.

### Resolution (2026-06-20): the boundary model IS the faithful one

A dedicated investigation (per-dot renderer scoping) sharpened the
conclusion above from "deferred because we can't" to "**not needed —
luna is already correct**". The key fact: **dot 276 (hcounter 1104) is in
HBlank**, past the 256 visible dots (`FRAME_W = 256`). So a line's own HDMA
fires *after* every visible pixel of that line is drawn — its register
effect can only land on the **next** line. luna's `sched_one_line`
(`snes.rs`) already renders line N, increments to N+1, *then* runs
`hdma_run_line`, which is the exact ares ordering. There is no visible
sub-line split to represent: nothing visible happens at dot 276.

The regression of the dot-276 experiment (2026-06-17, reverted; the deferral is recorded in `b0f63f6`) was therefore a *bug*, not a missing feature — it
applied HDMA at dot 276 **within** line N's whole-line flush, retroactively
repainting line N. The fix was never a per-dot renderer; it was to keep the
boundary model and never repaint an already-scanned-out line.

luna's renderer is in fact a Mesen2-style lazy sub-range renderer
(`flush_partial_scanline_inner` commits `[last_flushed_dot, end_x)` before
each mid-line `$21xx` write), so the pre-write dots of a line are already
immutable once flushed. That invariant — the foundation of the
boundary-model correctness — is now locked by the regression test
`ppu::tests::partial_flush_isolates_pre_and_post_write_segments`
(`crates/luna-ppu/src/ppu.rs`): a backdrop change at dot 100 affects only
dots 100..256, never 0..100.

The only residual is the **cycle-count** timing of the HDMA CPU-stall and of
HDMA's preemption of an in-flight MDMA (line-granular vs dot-precise) — no
visual impact, no known game impact. **inc 2 is closed: the visual model is
hardware-correct; the sub-line cycle timing is an accepted residual.**

## How to extend

Run `tools/validate-hdma-corpus.sh` after any DMA change and eyeball. When a
game reveals a new case: add a row here, a corpus title to the script, a
regression unit test in `crates/luna-core/src/dma/`, then fix faithfully.

> Note: the Tales of Phantasia battle sprite garble (2026-06-14) is an
> **OBJ/sprite** bug, NOT HDMA (its HDMA channels touch only BG scroll /
> CGADD / TM — no sprite register), and pre-existing. Tracked separately
> from this audit.
