# Compare, measure, export

The subcommands built on top of a run: capture consecutive frames,
record a run as a video, compare two ROMs, measure what the code costs, compare with another
emulator, sweep a folder of ROMs, export the music and the graphics, run
a test suite.

## `luna frames` — consecutive-frame capture (temporal artefacts)

```
luna frames [OPTIONS] <ROM>
```

Captures a run of consecutive PPU frames as PNGs through the same render
path the GUI uses — for flicker / page-flip-desync bugs a single
screenshot can't show. Each PNG is tagged with its frame number and the
forced-blank flag.

| Option | Default | Purpose |
|---|---|---|
| `-n, --steps <N>` | `1000` | Warm-up instructions before capture begins. |
| `--from-frame <F>` | — | Start the capture at PPU frame `F` (the first PNG is frame `F`; `-n` is then ignored). Frame-indexed like `state --until-frame`. |
| `--power-on <S>` | `zero` | What RAM holds before the ROM boots: `zero`, `ones`, `random` (seed derived and printed) or `random=<seed>`. See *Power-on memory state* above. |
| `-c, --count <N>` | `8` | Number of consecutive frames to capture. |
| `--out-dir <DIR>` | `/tmp/luna_frames` | Output directory (created if absent). |
| `--force-mapper <M>` | auto | As in `state`. |
| `--force-region <R>` | header | As in `state`. |
| `--input <SCRIPT>` | — | Joypad-1 script ([input scripts](input-scripts.md)). Checkpoints inside the warm-up spend from `-n` exactly as in `state` (or are chased frame by frame under `--from-frame`); later ones fire during the capture, on their own frame. |

## `luna record` — a run as a video, a timeline and contact sheets

```
luna record <ROM> --out <BASE> [OPTIONS]
```

Shows a run to someone who was not there: a person, or a model. One
run writes three things, named after `--out`:

| File | What it holds | Who reads it |
|---|---|---|
| `<BASE>.mp4` | the picture at twice its size (512 wide, the true hi-res frame when the game uses one) and the sound, H.264 + AAC | eyes, and the models that take a video |
| `<BASE>.md` | when the picture moves, holds or goes off; when the pad changes; the sound second by second | any model: about 5 KB for a minute |
| `<BASE>-1.png` … | one labelled picture per second, 36 to a sheet | the models that take pictures but no video |

A model that takes a video looks at about one picture a second, so the
frame number cannot come from the file's clock: a strip under each
picture carries it, with the time and the buttons held, as
`F001803 T025.01 B......>....`. The twelve slots are B, Y, E (Select),
S (Start), up, down, left, right, A, X, L, R; a dot is a released
button.

```
luna record game.sfc --from-frame 300 --count 3600 \
  --input "400:0x1000,410:0,1500:0x8100" --out /tmp/demo
```

```
recorded frames 300..3899 (3600 frames, 59.90 s, sound at 32040 Hz)
    4851251 bytes  /tmp/demo.mp4
       4950 bytes  /tmp/demo.md
    1534092 bytes  /tmp/demo-1.png
    1330901 bytes  /tmp/demo-2.png
```

The timeline is what costs least to read:

```
| frame | time (s) | event |
|---|---|---|
| 300 | 0.00 | moving, 63 distinct pictures in 103 frames |
| 401 | 1.68 | pad 1: Start held |
| 403 | 1.71 | screen off, 52 frames |
| 468 | 2.80 | still picture, 778 frames (fbhash `f8d3bf30fdafa7cc`) |
```

A scene behind a menu is reached the way a test reaches it, and the
timeline says what drove the run:

```
luna record game.sfc --poke-at main --poke skip_menu=01 \
  --input-at game_tick --input "80:0x0800" --input2 "100:0x0400" --out /tmp/match
```

A picture is *still* once it holds 30 frames and the screen is *off*
once it stays off 4; a game that draws every other frame reads as
moving, with half as many distinct pictures as frames. A pad row names
the first picture drawn with those buttons, one frame after the frame
the input script gives. The sound table gives, for each second, the RMS
level and the notes started on each S-DSP voice.

| Option | Default | Purpose |
|---|---|---|
| `-o, --out <BASE>` | required | Base path of the files written (a trailing `.mp4` is dropped). |
| `--from-frame <F>` | `1` | First PPU frame recorded, frame-indexed like `state --until-frame`. |
| `-c, --count <N>` | `600` | Consecutive frames recorded (600 is ten seconds of NTSC). |
| `--input <SCRIPT>` | — | Joypad-1 script ([input scripts](input-scripts.md)), inline or `@file` — a recording exported from the GUI replays as it is; an event before `--from-frame` is applied on its frame during the warm-up. |
| `--input2 <SCRIPT>` | — | Joypad-2 script, as in `state`. |
| `--input-at <ROUTINE>` | — | Number the input scripts by arrivals on this routine instead of by frame, as in `state`. |
| `--poke-at <ROUTINE>`, `--poke-hit <N>`, `--poke <NAME=HEX>` | — | Write bytes at an arrival on a routine, as in `state`: record a scene the game only reaches through a menu. A `--poke-at` the run never reaches fails the record (exit `1`). |
| `--sym <FILE>` | the `.sym` beside the ROM | The names `--poke-at`, `--poke` and `--input-at` resolve. |
| `--video-kbps <N>` | `500` | Bitrate the picture is held to, which bounds the size of the file. |
| `--raw <FILE\|->` | off | The bare picture instead of the video: see below. |
| `--raw-audio <FILE>` | `<BASE>.pcm` | With `--raw`: where the sound goes. |
| `--sheet-every <N>` | one second | Frames between two pictures of the contact sheets. |
| `--no-video` | off | Write the timeline and the sheets only; `ffmpeg` is not needed. |
| `--ffmpeg <PATH>` | `ffmpeg` | The encoder to run. |
| `--force-mapper <M>` | auto | As in `state`. |
| `--force-region <R>` | header | As in `state`. |
| `--power-on <S>` | `zero` | As in `frames`. |

**The bare picture.** `--raw` writes every frame as raw RGB
(3 bytes a dot), 512 dots wide — the true hi-res frame in Mode 5 and
pseudo-hires, each dot doubled otherwise — with no strip, no timeline
and no sheets, to a file or to stdout (`-`), and the sound as 16-bit
stereo little-endian PCM in a file of its own. `--out` is then optional.
The size and the rate are said on stderr as one JSON line before the first frame, and the
sound rate, the frame count and the number of frames whose height had to
be cropped or padded black to keep the size fixed (overscan switching
mid-run) in a second line at the end; stdout carries nothing but pictures.
The sound is whole once luna exits.

```
luna record game.sfc --count 600 --raw - --raw-audio /tmp/a.pcm 2>/tmp/info.json |
  ffmpeg -f rawvideo -pixel_format rgb24 -video_size 512x448 -framerate 60.0988 -i - \
         -c:v libx264 -pix_fmt yuv420p /tmp/picture.mp4
```

**The size.** Measured on two commercial games, a minute weighs 3 MB
when the picture is calm and 5 MB in an action scene, sound included.
The bitrate is a ceiling: at 500 kbit/s a scene where the whole picture
changes at every frame is soft, and `--video-kbps 1000` makes it sharp
for about twice the weight.

**The encoder.** The video is written by the `ffmpeg` of the machine,
with `libx264` when it has it and `libopenh264` otherwise; luna checks
before the run and says so when there is none. Everything else is
written by luna itself.

**The sound.** The console's audio clock is its own, a little faster
than the 32000 Hz of the nominal figure; a `.wav` from `--audio-out` declares the console's own 32040 Hz. `record` plays
the samples of the run at the rate that makes them last exactly as long
as its pictures (the line it prints gives that rate), so the two do not
drift.

Exit `0` when every file was written, `1` when the run or the encoder
failed, `2` on a malformed option.

## `luna diff` — two ROMs at equal PPU frame (MATCH / DIFF)

```
luna diff <ROM_A> <ROM_B> --frames 200,400 [--tolerance N] [OPTIONS]
```

The "compare at equal frame" protocol that validates a compiler or
library change: both builds run side by side in one process, the
displayed frame is hashed at every PPU frame, and each requested frame
prints `MATCH` when A's frame `F` equals B's frame at some `F ± tolerance`
(the boot-length offset a codegen change can introduce — the offset is
reported) or `DIFF` otherwise. Exit `0` = every frame matched, `1` = at
least one `DIFF`, `2` = usage error — the `luna test` CI contract.

| Option | Default | Purpose |
|---|---|---|
| `--frames <F,…>` | — | PPU frames to compare (required). |
| `--tolerance <N>` | `0` | Accept `b = a ± N` frames; the nearest offset wins. |
| `--input <SCRIPT>` | — | Joypad-1 script applied to **both** machines ([input scripts](input-scripts.md)). |
| `--screenshot-dir <DIR>` | — | Write `frame_<F>_a.png` / `frame_<F>_b.png` for every `DIFF` frame. |
| `--out <PATH>` | — | JSON report (`-` = stdout after the text lines): `{a, b, tolerance, frames: [{frame, status, offset?, a_hash, b_hash, screenshot_a?, screenshot_b?}], diff_count}`. |
| `--force-display`, `--native-res` | off | Hash as `run` does with the same flags. |
| `--force-mapper`, `--force-region`, `--power-on` | — | Applied to both ROMs. |

```bash
# Did the new codegen change what the game draws? Two frames, boot offset allowed.
luna diff build/old/game.sfc build/new/game.sfc --frames 200,400 --tolerance 3 \
  --screenshot-dir /tmp/diff
# frame 200: MATCH (offset +0) a=303497668ba19add b=303497668ba19add
# frame 400: MATCH (offset -1) a=6b9aeb3479655b43 b=6b9aeb3479655b43
# 2 frame(s): 2 match, 0 diff (tolerance ±3)
```

### `luna diff --sequence` — the same pictures, another cadence

```
luna diff <ROM_A> <ROM_B> --sequence [--from F1] --to F2 [--min-common N | --min-common-pct P]
```

`--tolerance N` asks whether B shows at `F ± N` what A shows at `F`. Two
harmless changes escape it: a boot that moved by more than `N` frames,
and a loop that runs freely and now fits in a frame more often, so that
no single offset lines the two ROMs up. `--sequence` ignores time. Every
frame of the range is hashed on both machines, each run of identical
frames counts as one *picture*, and the longest run of pictures the two
ROMs show **in the same order** is measured. `SAME-SEQUENCE` when that
run reaches the threshold, `DIFF` otherwise; exit `0` / `1`, `2` for a
usage error. A single instruction can run past a whole frame (a long
DMA, a boot upload): that frame number cannot be observed, it is named in
a note and left out of both the sequence and the verdict.

| Option | Default | Purpose |
|---|---|---|
| `--sequence` | off | Compare the sequence of pictures. Excludes `--frames`, `--tolerance`, `--screenshot-dir`, `--audio`. |
| `--from <F1>` | `1` | First PPU frame of the range. |
| `--to <F2>` | — | Last PPU frame of the range (required). |
| `--min-common <N>` | — | `SAME-SEQUENCE` when the common run holds at least `N` pictures. |
| `--min-common-pct <P>` | `90` | …or at least `P` percent of the pictures of the ROM that shows fewer of them. One threshold or the other. |
| `--input`, `--force-display`, `--native-res`, `--force-mapper`, `--force-region`, `--power-on` | — | As for the frame comparison. |
| `--out <PATH>` | — | JSON report: `{a, b, from, to, side_a: {pictures, frames_per_picture}, side_b: {…}, common_run: {pictures, a_frame, b_frame, offset, pct_of_shorter}, min_common \| min_common_pct, status}`. |

```bash
# The compiler made a sprite-copy loop faster: it now fits in one frame
# more often. --frames 200,400 --tolerance 40 says DIFF twice.
luna diff build/old/starfield.sfc build/new/starfield.sfc --sequence --to 200
# frames 1-200
# A: 100 pictures, frames per picture [1, 2]
# B: 165 pictures, frames per picture [1, 2]
# longest common run: 98 pictures in the same order (from frame 6 in A, frame 6 in B, offset +0)
# 98 of 100 pictures (98.0% of the shorter sequence, at least 90% asked): SAME-SEQUENCE
```

98 of A's 100 pictures are in B, in order: the same animation, and B gets
through it faster. `frames per picture` lists the distinct durations (the
first and last picture, cut by the range, are left out), and `offset` is
the frame the run starts at in B minus the frame in A — the boot offset,
when that is all that moved.

**Read the counts, not only the verdict.** Two unrelated ROMs share one
picture, the black screen of their boot: `1 of 100 pictures`, `DIFF`. But
a range that covers nothing except that black screen is one picture on
each side, and `1 of 1` is `SAME-SEQUENCE`. Choose a range in which the
program draws something, or ask for a count with `--min-common`.

### `luna diff --audio` — the same sound, a few samples apart

```
luna diff --audio <ROM_A> <ROM_B> --until-frame N [--window-ms 500] [--tolerance-pct 2]
```

A hash of the audio output is a good tripwire and a poor judge: it flips
as soon as the code that talks to the SPC700 moves by a few CPU cycles,
because the same sound then comes out a handful of samples earlier or
later. `--audio` is the comparison that survives that. Both ROMs run to
`--until-frame` (the capture `run --until-frame N --audio-out` writes),
the output is cut into windows, and each window's RMS level is compared.
`MATCH` when every window is within the tolerance, `DIFF` otherwise;
same exit codes as above.

| Option | Default | Purpose |
|---|---|---|
| `--audio` | off | Compare the sound instead of the frames. Excludes `--frames`, `--tolerance`, `--screenshot-dir`, `--force-display`, `--native-res`. |
| `--until-frame <N>` | — | PPU frame both ROMs run to (required). |
| `--window-ms <MS>` | `500` | Window length. Only windows complete on **both** sides are compared: the two captures end a few samples apart, and a last window partial on one side and empty on the other is not a difference in the sound. Captures too short for one window are compared as a single window over their common length. |
| `--align-onset` | off | Compare each window with the stretch of B that fits it best within `--max-shift` samples, and print the shift kept (see below). |
| `--max-shift <N>` | `64` | With `--align-onset`: how far a window may be moved, in samples (a frame is 534). Shorter than a window. |
| `--tolerance-pct <P>` | `2` | Largest difference a window may show, in percent of the louder of the two levels. |
| `--silence <LEVEL>` | `64` | Sample level counted as silence (of 32767): the threshold of the reported onset, and the floor differences are measured against, so two near-silent windows are not a 100 % difference over one LSB. |
| `--input`, `--out`, `--force-mapper`, `--force-region`, `--power-on` | — | As for the frame comparison. The JSON report is `{a, b, until_frame, window_ms, tolerance_pct, silence, samples_a, samples_b, onset_a, onset_b, align_onset, shift_limit, largest_shift, shift_at_limit, length_mismatch, windows: [{start_ms, rms_a, rms_b, delta_pct, shift}], max_delta_pct, status}`. |

```bash
# Two builds of a music player; the second adds two instructions to its init.
# Their audio hashes differ. Is it the same sound?
luna diff --audio build/old/music.sfc build/new/music.sfc --until-frame 300
# window      0 ms: a=     0.00 b=     0.00 delta=0.00%
# window    500 ms: a=     0.00 b=     0.00 delta=0.00%
# window   1000 ms: a=  5491.35 b=  5491.35 delta=0.00%
# window   1500 ms: a=  5716.50 b=  5716.44 delta=0.00%
# window   2000 ms: a=  4510.42 b=  4508.98 delta=0.03%
# …
# first sample above 64: a=32384 b=32384 (of 159936 / 159936)
# 10 window(s) of 500 ms, max delta 0.04% (tolerance 2%): MATCH
```

**The same sounds, each a few samples away.** A shift of a few samples
disappears in a 500 ms window, unless the window's edge falls in a
sound's attack: then two samples of shift put a different amount of the
attack in the window, and its level moves by twenty percent for a sound
nobody could tell apart. And sounds move independently: the first can
stay where it was while the second comes two samples late.
`--align-onset` compares each window of A with the stretch of B that
fits it best (least sum of absolute differences, sample against sample)
within `--max-shift` samples either way, and prints the shift it kept:

```bash
luna diff --audio --align-onset build/old/echo.sfc build/new/echo.sfc --until-frame 300
# window      0 ms: a=   473.72 b=   473.72 delta=0.00% shift=+2
# window    500 ms: a=   459.01 b=   458.76 delta=0.05% shift=+0
# window   1000 ms: a=   193.96 b=   193.67 delta=0.15% shift=+0
# window   1500 ms: a=   484.44 b=   484.05 delta=0.08% shift=-2
# …
# first sample above 64: a=9672 b=9674 (of 159936 / 159936)
# 9 window(s) of 500 ms, max delta 0.15% (tolerance 2%), per-window shift, max 2 samples (searched ±64): MATCH
```

A shift is `b - a`: positive when B's sound comes later. The verdict
line names the method and the largest shift, so "the same sound, every
window within 2 samples" is one line to quote. A window where several
shifts fit equally (silence, a steady tone) keeps the one nearest to
none. Before sample 0 the machine was not running, and is read as
silence.

The default reach of 64 samples is deliberate: a sound that starts a
whole frame sooner (534 samples) is a fact to explain, not noise. On a
sound with attacks it stays a `DIFF`. On a held sound it may still
`MATCH`, because the levels agree at any shift: the best fit is then the
edge of the search, and the shift printed is the limit, not a
measurement. That case is marked, per window (`shift=-64 (limit)`) and on
the verdict line:

```
9 window(s) of 500 ms, max delta 0.56% (tolerance 2%), per-window shift, max 64 samples (searched ±64), at the search limit — widen --max-shift: MATCH
```

Widen the search until the mark goes (`--max-shift 1200` reads `-534`
here): the number is then the shift. The JSON report says the same with
`shift_at_limit`.

> Until 1.36.0 `--align-onset` cut both captures at their first sample
> above `--silence` and printed `onset shift N samples`: one shift for
> everything, taken from the first sound. The `onset_shift` key of the
> JSON report is gone with it.

**A capture that stops short** is a `DIFF` whatever its windows say: both
ROMs ran to the same frame, so one capture a whole window shorter than
the other is a machine that halted, not a late sound. The report says so
(`length_mismatch`).

**What it does not see.** It compares a loudness envelope, not a
spectrum: a wrong note played at the same level passes. Keep the hash as
the signal that something moved, and use this to say how much. Two
silent captures also `MATCH` (the onset line then reads `none`), so
check that line when a ROM is expected to play.

## `luna profile` — real master cycles per symbol

```
luna profile [OPTIONS] <ROM>
```

Where the time goes, measured rather than estimated: every step credits
its master cycles — bus + internal cycles **plus the DMA / HDMA / refresh
stalls charged during it** — to the instruction's address, and the report
folds those onto the nearest `.sym` label at or below the PC (mirror
aware, by the cartridge's own mapping: a `00:` label catches code running
in `$80:`, a `c0:` HiROM label matches bank `$02`, and a 4 MB LoROM's `$82`
never folds onto a `c2:` table, a different ROM bank there). PCs no label covers fold onto their
256-byte page. Rows come heaviest first; `idle%` is the share spent
parked in `WAI` / `STP` under that label.

| Option | Default | Purpose |
|---|---|---|
| `-n, --steps <N>` | `3000000` | Instructions to profile (after `--from-frame`). |
| `--until-frame <F>` | — | Profile until PPU frame `F` instead of `-n`. |
| `--from-frame <F>` | `0` | Start at PPU frame `F` — skip the boot to profile the game loop. |
| `--input <SCRIPT>` | — | Joypad-1 script ([input scripts](input-scripts.md)). |
| `--input2` … `--input5`, `--port1`, `--port2`, `--mouse`, `--superscope` | `pad` | The same controller flags as `state`, same grammars — so a coverage run can replay a manifest that plugs a mouse or a Super Scope instead of running it with an empty port. |
| `--input-at <SYMBOL>` | — | Index the input scripts by arrivals on this routine instead of by frame ([input scripts](input-scripts.md#a-script-clocked-by-the-game-not-by-the-frame)): two builds are then profiled over the same game ticks. |
| `--until-pc <SYMBOL>` | — | End the profile when execution reaches this routine (a `.sym` label, `label+N`, `BANK:OFFSET`), just before its first instruction: a window of N game ticks instead of N frames (see below). Bounded by `--until-frame` when given, else 36000 frames; `-n` does not apply. Not reaching it is an error, exit 1; the report is still written. |
| `--hit <N>` | `1` | With `--until-pc`: which arrival, counted from power-on. |
| `--poke-at <SYMBOL>`, `--poke-hit <N>`, `--poke <NAME=HEX>` | — | Write bytes into memory when execution reaches a routine, at its N-th arrival counted from power-on, before its first instruction: the grammar and the meaning of [`luna state --poke-at`](cli-run-state.md#stopping-on-a-routine-not-on-a-frame), repeatable the same way (see below). An arrival the run never reaches is an error, exit 1. |
| `--sym <PATH>` | auto `<rom>.sym` | Labels to fold onto. |
| `--top <N>` | `25` | Rows printed (the JSON has them all). |
| `--out <PATH>` | — | JSON report (`-` = stdout after the table): `{rom, from_frame, end_frame, total_mclk, instructions, frames, entries: [{symbol, addr, instructions, mclk, idle_mclk, pct, wram, pcs, per_frame: {max, max_frame, mean, frames} \| null}], budgets: [{symbol, limit, max, max_frame, ok}], frame_series: [{frame, active_mclk, idle_mclk, cpu_mclk, dma_mclk, hdma_mclk, refresh_mclk, refresh_in_wai_mclk, total_mclk, nmi, lag}], worst_frames: [{…the same fields, entries: [{symbol, addr, mclk}]}], frame_summary: {frames, active_mean, active_max, active_max_frame, total_mean, lag_frames, lag_run, lag_run_frame, lag_runs: [{frame, length}], gates: [{gate, limit, value, frame, ok}]}}`. `per_frame` is the row's master cycles per **completed** PPU frame in the window: `max` (and the frame that paid it), `mean` over every completed frame (a frame the row did not run in counts 0), `frames` it ran in; `null` when no frame completed while it ran. The trailing partial frame is never counted. |
| `--frames-out <PATH>` | — | The window **frame by frame**, as CSV: `frame,active_mclk,idle_mclk,cpu_mclk,dma_mclk,hdma_mclk,refresh_mclk,total_mclk,nmi,lag,refresh_in_wai_mclk`, one row per completed frame. The same rows are `frame_series` in `--out`. See *Frame by frame* below. |
| `--worst <N>` | `0` | Print the per-symbol table of the `N` heaviest frames (by `active_mclk`); they are `worst_frames` in `--out`. |
| `--max-frame-mclk <N>` | — | Gate: no completed frame may use more than `N` active master cycles, else **exit 1**. |
| `--max-lag-frames <N>` | — | Gate: at most `N` lag frames in the window, else **exit 1**. |
| `--no-render` | off | Leave the picture uncomputed: the same cycles and the same report, in about half the time (`luna profile game.sfc --until-frame 3000 --no-render`). A profile never reads the screen. |
| `--max-lag-run <N>` | — | Gate: at most `N` lag frames **in a row**, else **exit 1** — the check for a game whose tick is allowed to take more than one frame. |
| `--budget <SYMBOL=MCLK>` | — | Gate (repeatable): the symbol's worst completed frame must not exceed `MCLK` master cycles, else **exit 1** with the frame named. A symbol the loaded `.sym` does not know is a usage error (exit 2) — a typo must not pass; a known symbol that never ran costs 0 and passes. The VBlank-budget check for CI. |
| `--gsu-pc-set <PATH>` | — | The distinct **GSU** PCs executed, same encoding as `--pc-set`, in a separate file (a GSU PC and a 65816 PC can be the same number and mean different code). |
| `--stack-floor <ADDR>` | — | Gate: the stack must never reach below `ADDR` (`0x`-hex, `$`-hex or decimal), else **exit 1**. Measured, not guessed — see below. |
| `--pc-set <PATH>` | — | Write the set of executed PCs: every distinct 24-bit address that ran an instruction in the window, sorted, one little-endian `u32` each — the raw input of a code-coverage tool (fold onto `.sym` labels or a listing on your side). |
| `--force-mapper`, `--force-region`, `--power-on` | — | As elsewhere. |

```bash
# The game loop, boot excluded: frames 120..600.
luna profile --from-frame 120 --until-frame 600 --top 5 game.sfc
# profile: frames 120..600 (480 completed), 1848213 instructions, 171536640 master cycles, 42 symbol(s)
#       %            mclk         instr   idle%     pcs   max/frame  symbol
#  61.02%       104672880        483840   99.6%       2      226410  WaitForVBlank
#  12.40%        21270530        291840    0.0%      61       48120  DrawSprites
#   7.91%        13570200         96480    0.0%      14       28271  DmaOamTable      <- the DMA burst is charged here
#   …
```

`max/frame` is the row's worst completed frame — the number that decides
whether a routine fits its VBlank. Gate on it in CI:

```bash
# The NMI handler must never cost more than 6000 master cycles in a frame.
luna profile --from-frame 120 --until-frame 600 --budget NmiHandler=6000 game.sfc
# budget: NmiHandler max 5210 mclk (frame 133) <= 6000 — ok        → exit 0
# budget: NmiHandler max 6512 mclk (frame 402) > 6000 — OVER       → exit 1
```

Read `per_frame.max_frame` from the JSON, then `luna state --until-frame
402 --screenshot` to see what that frame was doing.

### The same work on two builds — `--until-pc`

A window in frames compares two builds over different work as soon as
one of them is faster: in 600 frames the faster build plays more ticks.
End the window on an arrival instead, and both run the same ticks; the
total is then the cost of that work, and the frames it took are a
result:

```bash
# Five ticks of the game, whatever number of frames they take.
luna profile game.sfc --until-pc tick_end --hit 5 --top 2
# reached tick_end ($00:8015), hit 5 — frame 14, line 260
# profile: frames 0..14 (14 completed), 206057 instructions, 5358848 master cycles, 5 symbol(s)
#       %            mclk         instr   idle%     pcs   max/frame  symbol
#  99.98%         5358000        206030   28.7%       8      357318  tick
#   0.01%             660            15    0.0%       1          44  nmi
```

With `--input-at` on the same or another routine, the input script
follows the ticks too.

The stop is the one `luna state --until-pc` makes, to the scanline, and
the JSON report carries it as `until_pc`
(`{spec, addr, hit, reached, hits_seen, frame, line}`). The last frame is
not complete: the frame series and the frame gates cover the completed
ones, the table and the totals cover everything up to the stop.

### A scene behind a menu — `--poke-at`

A game with a menu starts its match only after a choice, and a profile
of "frames 316 to 400" then measures the menu. The input script cannot
always walk through it: with `--input-at` the script follows a routine
of the match, and a run has one clock for its inputs. Write the choice
into memory instead, as a test does:

```bash
# Left alone the game waits: nothing but `wait` in the window.
luna profile game.sfc --from-frame 6 --until-frame 12 --top 2
# profile: frames 6..12 (6 completed), 30 instructions, 2144200 master cycles, 2 symbol(s)
#       %            mclk         instr   idle%     pcs   max/frame  symbol
#  99.99%         2143936            24  100.0%       3      357324  wait
#   0.01%             264             6    0.0%       1          44  nmi

# The byte the menu would have set, written at the third arrival on `wait`.
luna profile game.sfc --poke-at wait --poke-hit 3 --poke go=01 \
    --from-frame 6 --until-frame 12 --top 2
# poked 1 value(s) at wait hit 3 — frame 1, line 225
# profile: frames 6..12 (6 completed), 3114 instructions, 2144196 master cycles, 3 symbol(s)
#       %            mclk         instr   idle%     pcs   max/frame  symbol
#  97.32%         2086764            24  100.0%       3      347798  wait
#   2.67%           57168          3084    0.0%       4        9528  work
```

Arrivals are counted from power-on, the warm-up before `--from-frame`
included, so the write usually lands before the window opens. Several
`--poke-at` are grouped as in `luna state`: each takes the `--poke-hit`
and the `--poke`s that follow it. The JSON report carries one
`{spec, addr, hit, hits_seen, applied}` per `--poke-at` under `pokes`.
Watching for the arrival does not change what is measured: a write that
changes no behaviour leaves every figure of the report as it was.

### Frame by frame — which frame overran, and what ran in it

The per-symbol maxima do not fall on the same frame, so their sum is an
upper bound, not a measurement: it cannot say "frame 263 was the heavy
one". The frame series can. Every completed frame of the window gets one
row:

| Column | Meaning |
|---|---|
| `active_mclk` | What the program used: `cpu_mclk` (instructions) + `dma_mclk` (the DMA it started). |
| `idle_mclk` | CPU parked in `WAI` (or `STP`): the frame's headroom. |
| `hdma_mclk`, `refresh_mclk` | HDMA stalls, and the DRAM refresh (40 master clocks a line). |
| `refresh_in_wai_mclk` | The part of `refresh_mclk` that fell while the CPU was parked in `WAI` / `STP`: the refresh halts a parked CPU too. `idle_mclk + refresh_in_wai_mclk` is the time the CPU spent parked, the headroom a frame gauge wants (a ROM that waits until line L then parks reads `(262 − 225 + L) / 262` of the frame there); `idle_mclk` alone keeps its meaning. Last column of the CSV. |
| `total_mclk` | `active`, `idle`, `hdma` and `refresh` added up: the frame's length (357 368 on NTSC, give or take the short line). |
| `nmi` | The NMI was raised in this frame. |
| `lag` | A **lag frame**, i.e. a **full frame**: the NMI came while the CPU was executing, not parked in `WAI` — the main loop had not finished its frame. It is a property of one frame, **not the duration of a game tick** (see the trap below). |

A step that crosses the frame edge is split at the edge, a DMA burst
included, so each row is the frame's own time. `lag` is meaningful for a
main loop that waits for VBlank with `WAI` (OpenSNES's `WaitForVBlank`
does); one that polls a flag is executing at every NMI, and reads `idle`
0 everywhere.

```bash
# A game whose tick is meant to take two frames, measured over 12:
luna profile --from-frame 2 --until-frame 14 --top 3 \
  --frames-out frames.csv --worst 1 --max-lag-run 1 game.sfc
# …the per-symbol table…
# frames: 12 completed, active mean 247123 mclk of 357366 a frame, max 346888 (frame 4); 8 lag frame(s), longest run 2 (from frame 4)
# lag runs of 2 or more: 3 (from frame 4, 7, 10)
# gate: max-lag-run 2 (frame 4) > 1 — OVER                          → exit 1
# worst frame 4: active 346888 mclk (cpu 346888, dma 0), idle 0, hdma 0, lag
#  99.99%          357318  tick
#   0.01%              44  nmi
```

#### The trap: `lag` is not the duration of a tick

`lag` says that the CPU had **no wait left** in that frame, nothing more.
A game whose tick takes two frames, with 40 % of the second one idle, has
one lag frame out of two (the first one, full) and every tick lasts
exactly two frames; a tick that really took three frames shows the same
two flags in a row plus a third full frame. Two consecutive lag frames
are therefore not a "slow tick" or a "burst", and a count of flags is not
a number of images. The names and columns (`lag`, `lag_frames`,
`lag_run`, `--max-lag-*`) are unchanged for the readers downstream; the
table now says it in a `note:` line next to the lag figures.

To measure how long each tick lasted, from one arrival on the tick
routine to the next, with the ticks above N frames listed, record the
ticks and read the intervals:
[`luna ticks --intervals`](#how-long-each-tick-lasted----intervals).

Three gates, for CI:

- `--max-frame-mclk N` — no frame may use more than `N` active master
  cycles. For a loop that must fit one frame with room to spare.
- `--max-lag-frames N` — at most `N` lag frames in the window. `0` for a
  game that must never drop a frame.
- `--max-lag-run N` — at most `N` lag frames in a row. A tick that takes
  two frames lags every other frame by design: `--max-lag-run 1` passes
  it and fails the tick that spills into a third, which a lag *counter*
  cannot tell apart.

`--worst N` is the breakdown of the heaviest frames. A row there is a
symbol's cost in that one frame, `WAI` time included; a step that
crosses the frame edge is credited whole to the frame it ends in, as in
`max/frame`, so the rows can differ from `total_mclk` by that one step.
For any other frame `F` the series pointed at, profile it alone:
`--from-frame F --until-frame F+1`.

## What a Super FX job cost

A renderer's frame budget is per **job** — everything between the GSU's GO
and the STOP that ends it — not per frame, because a frame may run several.
`luna profile` reports them:

```bash
luna profile --from-frame 60 --until-frame 120 --top 0 game.sfc
# gsu: 184 job(s), 3507194 instr, 11175728 clocks (99.9% cache hits, 356300 stalled)
# gsu: worst job #0 — 959024 clocks, 431964 instr, 0 stalled
```

The `--out` JSON carries every job under `gsu.per_job`
(`seq, start_mclk, end_mclk, gsu_cycles, instructions, cache_hits,
cache_misses, stall_cycles`), plus the totals and the worst job by clocks.

**`stall_cycles` is the figure to look at first.** It counts clocks the GSU
was running but parked, waiting for the CPU to release ROM or Game Pak RAM
(`SCMR` `RON` / `RAN` not granted) — the difference between a job that was
slow and one that was blocked, which a total cannot tell you.

There is no "CPU cycles waiting for the GSU" counterpart, because there is
nothing to count: a 65816 read of a cartridge the GSU owns is not stalled,
on hardware or here — it gets the busy vector or open bus immediately and
carries on (see below). For wall-clock budgeting use `start_mclk` /
`end_mclk`; the gaps between jobs are CPU-only time.

## How fast the SA-1 actually runs

"The SA-1 runs at 10.74 MHz, three times the S-CPU" is true for code
running out of its I-RAM. Every access to a resource the S-CPU is using at
the same moment costs extra — one step when both are in ROM, two when both
are in BW-RAM or I-RAM (ares' `conflict()` model) — so ROM-against-ROM code
can fall to half speed. `luna profile` measures which case you are in:

```bash
luna profile --from-frame 60 --until-frame 180 --top 0 game.sfc
# sa1: 4391220 instr, 21441240 clocks (0.0% idle in WAI), 20.2% of busy clocks lost to bus conflicts (rom 4324140, bwram 0, iram 13380) — ~8.57 MHz while running
# sa1: accesses 85.9% rom, 14.1% iram, 0.0% bwram, 0.0% other
```

That example lands between the two textbook figures: 86% of its accesses
are in ROM, but the S-CPU is only in ROM part of the time, so a fifth of the
clocks are lost rather than half.

Two things to read carefully:

- **Idle time is reported apart.** Clocks spent parked in `WAI` are counted
  as clocks but not as instructions, and they are left out of the MHz
  figure: an SA-1 waiting for work is not a fast SA-1. A chip that only
  idled in the window reports `never ran`.
- **The window is the profiled one.** The counters are cumulative since
  power-on; `profile` reads them at `--from-frame` and at the end, so boot
  does not skew the figure. `luna state` carries the running total as
  `sa1.instructions_executed`.

The `--out` JSON has every counter under `sa1`: per-region accesses and
conflict steps, DMA and idle steps, `conflict_share`, `idle_share` and
`effective_mhz`.

## Who owns the cartridge (Super FX)

While `SCMR`'s `RON` / `RAN` bits grant the cartridge to the GSU, a 65816
read of Game Pak ROM returns a dummy "busy" byte and a read of Game Pak RAM
returns open bus. Nothing raises — on hardware or here. A program that
forgets, an NMI handler still in ROM, a routine touching `$70:xxxx`
mid-frame, silently reads garbage.

`luna state --out -` counts it under `gsu`:

```json
"gsu": { "running": true, "scmr_ron": true, "scmr_ran": true,
         "bus_violations": 0, "bus_vector_fetches": 452, … }
```

A third counter, **`ms0_at_21mhz`**, counts the multiplies (`MULT`,
`UMULT`, `FMULT`, `LMULT`) run with the fast multiplier (CFGR `$3037`
bit 5, MS0) while the chip is at 21 MHz (CLSR `$3039` bit 0). Nintendo's
manual fixes MS0 at 0 in that mode and the console may then multiply
wrong; no source says which products, so luna computes them exactly and
counts. A ROM that sets both is green here and can be wrong on a
cartridge: gate on 0.

```bash
luna state game.sfc --until-frame 120 --out - | jq '.gsu.ms0_at_21mhz'   # 0, or the launcher sets both bits
```

Gate on **`bus_violations`**, and note the second counter exists so you
can. A denied read of the `$FFE0-$FFFF` vector page is not a fault: the
busy vector is shaped so those fetches resolve to `$0108` (NMI) and
`$010C` (IRQ), which is exactly why Super FX titles keep their handlers in
WRAM at those addresses. Star Fox does it once a frame. Folding the two
together would make `bus_violations == 0` fail on correct code.

When the count is non-zero, `--gsu-bus-trace` names the instruction:

```bash
luna state -n 8000000 --gsu-bus-trace bus.csv "Star Fox (USA) (Rev 2).sfc"
# seq,frame,line,mclk,pc,addr,kind
# 0,149,207,53530022,$7E:4F00,$00:FFEE,vector
```

`kind` is `rom` (got the busy byte), `ram` (got open bus) or `vector` (the
interrupt mechanism above). The capture reports how many accesses it saw
as well as how many it kept, so a hit cap cannot quietly under-report.

This is also why `--peek` on cart RAM can come back `unmapped` mid-job:
the GSU owns it at that instant, and luna is reporting what the CPU would
have read.

## How deep the stack actually went

A link-time RAM budget can only *guess* how much stack a program needs, and
the guess is what fails: a stack sized at 512 bytes that really reaches 989
overwrites the globals under it, silently, and only on the path that goes
that deep. luna measures it instead — every run reports the deepest the
stack got, the instruction that took it there and the frame it happened on:

```bash
luna profile --from-frame 120 --until-frame 600 --stack-floor 0x1C60 game.sfc
# stack: deepest S $1C23 at $00CB5B (AudioDriverBoot, frame 4) < $1C60 — UNDER   → exit 1
```

The same figure is in `luna state`'s JSON as `cpu.sp_min`
(`{sp, pc, frame, symbol}`, `null` if the run never pushed in native mode)
and in the profile JSON under `stack`.

Two rules make the number mean something, and both matter if you compare it
with your own bookkeeping. Only an instruction that **lowers** `S` — a push
— can move the mark, so a value the program merely inherited or loaded with
`TXS` is not counted. And it is tracked only in **native** mode, because
emulation mode pins `S` to page 1 in hardware: every ROM carries `S = $01FF`
out of reset until it installs its real stack, and counting that would peg
the mark at `$01FF` for the whole run, below any floor worth checking.

`profile` starts the measurement at `--from-frame`, so the figure is the
window's and not the boot's; `state` measures from reset.

`WaitForVBlank` at 61 % idle is the frame's headroom (the same number
`stats.last_frame.cpu_wai` gives); a DMA burst's cost lands on the
instruction that triggered it, so a "cheap" `STA $420B` routine can top
the table — that is the real cost.

```bash
# Coverage: which addresses ran at all between frames 120 and 600?
luna profile --from-frame 120 --until-frame 600 --pc-set /tmp/pcs.bin game.sfc
# pc-set: 4182 distinct PCs -> /tmp/pcs.bin
python3 -c "import struct,sys; d=open('/tmp/pcs.bin','rb').read(); \
  print(*('%06X' % pc for (pc,) in struct.iter_unpack('<I', d)), sep='\n')" | head
```

Unmapped or WRAM-resident code is listed as it ran (`$7E:xxxx`, `$80:`
FastROM mirrors and all): fold the mirrors yourself if your listing is in
`$00:` terms.

**Which label a PC folds onto.** The nearest `--sym` label at or below it,
in its own bank — and, for a PC in ROM, in the banks that mirror it: an
SDK that assembles under `.BASE $80` labels its code `80:xxxx`, and the
reset and interrupt vectors run it through bank `$00`, so `$00:8248` folds
onto `80:8248 NmiEntry`. "Mirror" means the cartridge shows the same ROM
byte there, read from its mapper: in a HiROM `$02`, `$42`, `$82` and `$C2`
are one bank, while in a LoROM over 2 MB `$82` (ROM bank 2) and `$C2` (ROM
bank 66) are not, so a table labelled `c2:a140` never takes a PC of
`$82:a1f6`. For a mapper whose banking registers move the ROM (SA-1, S-DD1,
SPC7110), and for a table loaded with no ROM, the rule is the bank-only one:
`$00`, `$40`, `$80` and `$C0` banks of the same number. A RAM label (`$7E`/`$7F`, or below `$8000` in the
system banks) never takes a ROM PC; with no ROM label before it, the PC goes
to the 256-byte page row (`$00:8200 (no symbol)`). The row's `addr` is the
label's own.

**Code that runs from RAM.** A PC in WRAM (`$7E`/`$7F`, or the low 8 KB mirror in the system banks) is code
that runs from RAM. When the `.sym` links it there (its `[ramsections]` hold the PC, as the routines a Super FX
game keeps in RAM do), the row carries the routine's own name, like any other code. When it is code
copied there at run time, such as the `MVN` block move a `memcpy` writes on the stack, it lies in no
section of the `.sym` and never folds onto a label: a data label near the address says nothing about code,
and it used to take the cost (a `memcpy` of 37 000 master clocks a frame showed under a variable, and moved
from one variable to the next when RAM grew). Each 256-byte page of such code gets its own row,
`[code in RAM] $7E:0E00`, with `"wram": true` in the JSON (`addr` is the page, the low-RAM mirror counted as
bank `$7E`). To know which routine ran there, read the caller's row, or `--call-stack` on a `state` run.

> **Local labels split a routine's row.** An assembler that emits its
> internal labels (WLA-DX writes `NmiHandler@oam_done`, `@mp5_done`, …)
> gives each one its own row, because every PC folds onto the *nearest*
> label at or below it — so `--budget NmiHandler=…` would gate the entry
> stub alone. Measure the whole routine by handing `--sym` a copy of the
> symbol file with the child labels stripped; summing the printed rows
> instead would be wrong twice over (the maximum of a sum is not the sum
> of maxima, and children below `--top` are not printed).
> (Found by `OpenSNES`, 2026-09-17: 652 mclk for the stub vs 7258 for the
> handler.)

## `luna wram-trace` — cross-emulator state differential

```
luna wram-trace [OPTIONS] <ROM>
```

Emits per-frame (vblank-aligned) FNV-1a hashes of each WRAM page. With no
input, WRAM-at-vblank-N is the **same game-frame** in luna and a
reference emulator, so the first differing frame pins the first real
state divergence (THE method's confound-free oracle). Line format:
`<ppu_frame> <h0> <h1> … <hN>`.

| Option | Default | Purpose |
|---|---|---|
| `-n, --steps <N>` | `0` | Warm-up instructions before frame 0. |
| `-c, --count <N>` | `300` | Consecutive frames to hash. |
| `--page-size <BYTES>` | `4096` | Page size (power of two dividing `0x20000`). |
| `--out <PATH>` | `/tmp/luna_wram_hashes.txt` | Hash-table output. |
| `--dump-frame <N>` | — | Also dump the full 128 KiB WRAM as raw `.bin` at frame `N`. |
| `--dump-out <PATH>` | `/tmp/luna_wram_frame.bin` | Where the `--dump-frame` snapshot goes. |
| `--force-mapper <M>` | auto | As in `state`. |
| `--force-region <R>` | header | As in `state`. |
| `--input <SCRIPT>` | — | Joypad-1 script ([input scripts](input-scripts.md)). |

## `luna ticks` — a record per game tick

```
luna ticks [OPTIONS] --spec <SPEC> <ROM>
```

A game advances by ticks, not by frames: one tick of its logic may span
several frames, and a frame boundary may fall in the middle of one. `luna
ticks` reads named memory zones at **every arrival on the routine that
starts a tick**, just before its first instruction, and writes them as
JSONL in the `tick-record` format. Two runs then line up tick by tick
whatever their speed: two builds of a game, or a port and the program it
reproduces, recorded on its own machine by another emulator that writes
the same format. The first tick where the zones differ is the first
divergence of the game's state.

| Option | Default | Purpose |
|---|---|---|
| `--spec <SPEC>` | — | The record's description (TOML, below). |
| `--out <PATH>` | `-` | The record; `-` is stdout. |
| `--shots-dir <DIR>` | `<OUT>.shots` | Where the `[shots]` pictures go. |
| `--audio-out <FILE>` | — | A 16-bit stereo WAV of the sound of the `every_frame` pictures: the same frames, from the same anchor tick (see [a picture per frame](#a-picture-per-frame--every_frame)). Refused (exit 2) without `[shots] every_frame = true`. |
| `--save-state-at <N> <FILE>` | — | Write the machine state at the `N`-th tick, at the point of its line (see [cutting a long run in two](#cutting-a-long-run-in-two----save-state-at-and---load-state)). The record is byte for byte the same with or without it. It also writes `FILE.arrivals`, the arrival counts a resume needs. |
| `--load-state <FILE>` | — | Resume the record from a state written by `--save-state-at`; reads `FILE.arrivals` when it exists. Exit 2 when the state is another ROM's or another version's, or when the spec depends on history neither the state nor its arrivals file carries. |
| `--first-tick <N>` | the arrivals file's tick, else 1 | With `--load-state`: the number of the arrival the state stands at (the `N` it was saved with). |
| `--schema` | — | Print the JSON Schema of the three kinds of line, and exit (no ROM needed). |
| `--sym <PATH>` | `<ROM>.sym` | WLA-DX symbol file. |
| `--force-mapper <M>` | auto | As in `state`. |
| `--force-region <R>` | header | As in `state`. |
| `--power-on <S>` | `zero` | As in `state`. |

Exit 0: the record is complete. Exit 1: the run fell short of it (a tick
or a start never reached, fewer ticks than asked for); the record still
ends with its end line, which says why. Exit 2: the spec was refused, and
nothing ran.

### The spec

```toml
format = 1
tick   = { symbol = "matchDecide", if = "[mode] == 2" }  # if: optional
start  = { symbol = "matchInit", hit = 1 }               # optional
ticks  = 3000                     # stop after this many ticks; or:
until_frame = 36000               # stop at this frame (default: 10 minutes)
until  = { symbol = "gameOver", hit = 1 }   # optional: end on another routine
srm_in  = "save.srm"              # optional: battery RAM to load first
srm_out = "after.srm"             # optional: battery RAM to keep after the run
input  = "pad.txt"                # optional, see below
input2 = "pad2.txt"               # optional: a second pad (port 2)

[[poke]]                          # optional: bytes written at a tick
tick  = 1
at    = "rngSeed"
bytes = "78563412"                # hex, in memory order

[[poke]]                          # or at an arrival on a routine
on    = { symbol = "main", hit = 1 }
at    = "skipIntro"
bytes = "01"

[[zone]]
name   = "ball"                   # the key a comparison pairs
at     = "ball_x"                 # symbol, symbol+N, BANK:OFFSET, or APU:, VRAM:, CGRAM:, OAM:, PPU:
length = 6                        # bytes, decimal

[shots]                           # optional: pictures, at some ticks...
ticks  = [1, 100, 500]
native = false                    # true: the 512-wide native capture
# ...or one per frame from an anchor tick (not both, see below):
# every_frame = true
# from_tick   = 3
# count       = 120
```

- **The ticks.** `t` = N is the N-th arrival on `tick.symbol` where
  `tick.if` holds, counted from the `start`: the `hit`-th arrival on
  `start.symbol` where `start.if` holds. An arrival that is both the start
  and a tick is tick 1.
- **`until`** ends the record on the `hit`-th arrival (1 by default) on
  another routine, where its own `if` holds, counted like the `start`'s
  from power-on: that arrival is recorded as the **last tick** (the next
  `t`, its zones read before the routine runs, after the pokes due there),
  and the end line says `until`. An arrival that is also a tick is one
  tick. `ticks`, when given, becomes a maximum; an `until` the run does not
  reach before `until_frame` (or the ten-minute cap) is a shortfall, and
  before the `start` it ends the record with no tick. The header gives it
  as `tick.until`. For recording a whole match up to its result.
- **`srm_in` / `srm_out`**: the battery RAM, as `luna state --srm-in` and
  `--srm-out` (files relative to the spec). `srm_in` seeds it before the
  run, for a check that loads a save and reads memory after the game
  writes; `srm_out` keeps what it holds after the run. A cartridge with no
  battery RAM refuses both.
- **The zones** are read without touching the bus: WRAM, cartridge RAM
  and ROM through the CPU's addresses, and `APU:OFFSET` (SPC700 RAM),
  `VRAM:WORD` (a word address, as `VMADD` takes it), `CGRAM:COLOR` (a
  colour index), `OAM:OFFSET` (the PPU's own 544 bytes, not the WRAM
  copy) and `PPU:REGISTER` (write-only registers as the PPU holds them,
  one byte each: `PPU:2101` is OBSEL; the list is under `--peek` in
  [`luna state`](cli-run-state.md), any other register refuses the spec),
  all in hex. A zone that reaches the I/O
  registers (`$2000-$5FFF` of the system banks), that nothing maps, or
  that runs past the end of its memory, refuses the spec. Lengths are
  always decimal.
- **The pokes** go into WRAM, each with either `tick = N` (at that tick's
  arrival, before its zones are read) or `on = { symbol, hit }` (at the
  `hit`-th arrival on a routine, counted from power-on, before the
  routine runs and before any tick read there). The first gives the seed
  of a random generator, so the run does not depend on how long a menu
  waited; the second puts the game in a state it reaches only through
  menus, long before the first tick. A poke whose moment never comes
  fails the run.
- **The input** is a [joypad script](input-scripts.md) whose entries count
  arrivals on a routine, as `luna state --input-at`: by default the tick's,
  from power-on (so the script can also drive the menus before the
  `start`). The table form names the port and the routine:
  `input = { file = "pad.txt", port = 1, at = "mainLoop" }`; `at = "frame"`
  counts frames instead, and `script = "…"` gives the script inline. The
  file is relative to the spec. `input2` takes a second script, in the same
  forms, on another port (2 by default) and counted the same way as
  `input`: a two-player game is driven from one record.
- Every key is checked: an unknown key, symbol or zone name given twice
  refuses the spec too.

### The conditions

`tick.if` and `start.if` take a small part of the [debugger's
expression language](debugging.md), the part every program that writes
the format evaluates alike:

```
cond = conj { "||" conj } ;   conj = cmp { "&&" cmp } ;
cmp  = term [ relop term ] ;  relop = "==" | "!=" | "<" | "<=" | ">" | ">=" ;
term = read | number | "(" read "&" number ")" ;
read = "[" ref "]" | "{" ref "}" ;   ref = name [ "+" decimal ] ;
number = decimal | "$" hex | "0x" hex ;
```

`[name]` reads a byte and `{name}` a word in the machine's own byte
order; values and comparisons are unsigned; spaces do not count. A mask
is written in parentheses, `([flags] & $80) != 0`, because `&` binds
less tightly than `==`. Anything outside this, or a name that is not a
symbol, refuses the spec.

### The record

One JSON object per line. The first is the header:

```json
{"format":"tick-record","version":1,"producer":{"name":"luna","version":"1.42.0+…"},
 "subject":{"machine":"snes","sha256":"…","file":"game.sfc"},"endian":"little",
 "tick":{"symbol":"tick"},
 "clock":{"frame":"frame_end","cycles":"snes_master","hz":21477272,"beam":"line,mclk"},
 "zones":[{"name":"halves","at":"half_a","length":2}]}
```

then one line per tick, and an end line that a complete record always
has:

```json
{"t":1,"frame":0,"cycles":307000,"beam":[225,100],"z":{"halves":"0000"}}
{"t":2,"frame":3,"cycles":1379098,"beam":[225,98],"z":{"halves":"0101"}}
{"t":3,"frame":6,"cycles":2451196,"beam":[225,100],"z":{"halves":"027f"}}
{"end":{"ticks":3,"reason":"limit"}}
```

- `z`: each zone's bytes, lowercase hex **in memory order**, in the
  spec's order. Decoding them (width, sign, the header's `endian`) is the
  comparison's job, done once for both sides.
- `frame`, `cycles` and `beam` only say where the tick fell; their units
  are in `clock`. Two records are paired by `t`, never by frame.
- `in`: the joypad masks that changed since the previous tick (on the
  first, those that are not zero), by port; the header names the scripts
  in `inputs` and `inputs2`.
- `screen`: at a `[shots]` tick, the FNV-1a 64 of the picture and its PNG
  file, in `shots_dir`.
- `end.images`: with `every_frame`, `count` pictures written,
  `first_frame` (the frame counter at the end of image 1) and, with
  `--audio-out`, the WAV's `file`, `samples` (stereo pairs) and `hz`.
- `end.reason`: `limit` (the ticks asked for), `until` (the record's
  closing arrival), `until_frame`,
  `frame_cap`, `halted` or `error`. A record without its end line was cut
  short.
- `version` goes up with any change that breaks reading; a field a reader
  may ignore can be added without it. `luna ticks --schema` prints the
  schema of each kind of line.

### A picture per frame — `every_frame`

`ticks = [...]` writes a picture *per tick*, and a tick spans several
frames. A video of two builds side by side at the console's frame rate needs
a picture *per frame* and the sound of the same frames: `every_frame`.

```toml
[shots]
every_frame = true    # f000001.png, f000002.png, ... one per frame
native      = true    # 512x448, nothing scaled or cropped (default: 256x224)
from_tick   = 3       # the anchor: image 1 is the frame tick 3 falls in
count       = 120     # how many images
```

- **The anchor.** Image 1 is the first frame to end at or after tick
  `from_tick`; the images then run on, one per frame, to the `count`-th. The
  files are numbered from 1 and carry no tick number, so
  `ffmpeg -i f%06d.png` reads them. The run goes on past the spec's `ticks`
  until they are all written; with no `ticks`, it ends on the last image.
- **The sound.** `--audio-out` (MCP: `audio_out`) writes only the sound of
  those frames: the sound of the frame of image 1 up to that of image
  `count`, not from power-on. Its length is the frames' own, about 533 sample
  pairs a frame. The WAV header's rate is those samples spread over the time
  the pictures last (`count` / 60.0988 s on NTSC, 50.007 on PAL), about
  32040 Hz, so the file lasts exactly as long as the video.
- **Refused (exit 2, nothing runs).** `every_frame` without `from_tick`
  (from 1) or `count` (at least 1); `every_frame` together with `ticks`;
  `from_tick` or `count` without `every_frame`; `[shots]` with neither;
  `--audio-out` without `every_frame`. If the run ends before the
  `count`-th image (the anchor never reached, `until`, `until_frame`), the
  record still ends, `end.images.count` says how many, and the exit is 1.
- **`native`.** The native frame is always 512 wide and twice the frame's
  height (512x448; 512x478 in overscan): hi-res (Mode 5/6, pseudo-512) rows
  keep their two dots, and interlace its two fields, instead of the averaged
  256x224.

```
$ luna ticks game.sfc --spec clip.toml --out clip.jsonl \
    --shots-dir clip-png --audio-out clip.wav
42 tick(s) recorded (limit)
$ ls clip-png | wc -l
120
$ tail -1 clip.jsonl
{"end":{"ticks":42,"reason":"limit","images":{"count":120,"first_frame":7,"audio":{"file":"clip.wav","samples":63975,"hz":32040}}}}
```

`clip.wav` lasts 63975 / 32040 = 1.9967 s, which is 120 / 60.0988. One
`ffmpeg` line makes the clip (an encoder other than `mpeg4` is as good):

```
ffmpeg -framerate 60.0988 -i clip-png/f%06d.png -i clip.wav \
    -c:v mpeg4 -q:v 3 -c:a aac -shortest clip.mp4
```

### Cutting a long run in two — `--save-state-at` and `--load-state`

A record of a whole game can replay hours of emulated play, and every
attempt replays them again. `--save-state-at N FILE` writes the machine at
the `N`-th tick, at the very point of the record's line `N` (the tick
routine's first instruction not yet run), without changing the record. A
later run resumes from it:

```
$ luna ticks game.sfc --spec run.toml --out full.jsonl --save-state-at 40000 t40000.luna
$ luna ticks game.sfc --spec run.toml --out tail.jsonl --load-state t40000.luna --first-tick 40000
$ diff <(tail -n +40001 full.jsonl) <(tail -n +2 tail.jsonl)      # the same lines
```

The file is the blob `luna state --load-state` and the GUI's slots read.
`--first-tick` says which arrival the state stands at (default 1): the first
line written is that arrival, numbered so, and every line after it, and the
end line, is that of the whole run. The header is the whole run's too.
Resuming needs the same ROM and the same spec; a state of another ROM or of
another save-state version is refused (exit 2) before the record is created.
`--save-state-at` also needs its tick to be reached: past the spec's `ticks`
it is refused (exit 2), and a run that ends first writes no file and exits 1.

A state does not say how it got there, so what depends on the history before
it is either carried or refused (exit 2, the message names the key):

- **`start`** counts as reached; **`poke`** at a `tick` before the state is
  already in the machine and is skipped.
- **`srm_in`** is not loaded: the state carries the cartridge RAM of its
  tick (a note says so).
- **`input`** resumes, without an arrivals file, when it counts the arrivals
  on the tick routine itself (the default `at`) and the spec has no `tick.if`
  and no `start`: its arrival numbers are then the tick numbers, which is
  what a state is given. The first line's `in` field says what changed since
  the previous tick, as in the whole run. Refused with or without the file:
  an input counted by `frame` (the previous tick's frame is not in a state)
  and one with `N+K` entries (they schedule frames from earlier arrivals).
- **A `poke` on an arrival**, **`until.hit` above 1**, an input counted by
  another routine, **`tick.if`** and **`start`** count arrivals from the
  start of the record: refused without the arrivals file (the message says
  so), resumed with it (next section). `until.hit = 1` resumes either way.
- **`every_frame` pictures and `--audio-out`** resume when the anchor
  (`from_tick`) is the state's tick or later: the pictures and the sound are
  those of the whole run. A `from_tick` before the state is refused. The
  frame in flight when the state was saved is drawn by the run that saved it,
  and a run that composed no picture (a spec without `[shots]`) left it
  incomplete: a resumed run asks for no picture before the second frame it
  computes itself, and says so (exit 1) if an `every_frame` anchor or a
  `shots.ticks` entry falls earlier. Save the state with a spec that has
  `[shots]`, or anchor a few ticks later.
- **`until_frame`** is a frame number of the whole run; without it the cap
  of 36000 frames is counted from power-on.

```
$ luna ticks game.sfc --spec run.toml --load-state t40000.luna --first-tick 40000
error: image 1 of `every_frame`: frame 12001 is drawn from the frame in flight when the state was saved, which this run did not compute; pictures are whole from frame 12002 (ask for a later tick, or for the pictures of the whole run)
```

The same options are the MCP `record_ticks` parameters `save_state_at` and
`save_state_file`, and `resume_first_tick` (after a `load_state` of the
state), with `resume_arrivals_file` for the arrivals file.

#### The arrivals file — `FILE.arrivals`

`--save-state-at N FILE` writes, beside the state, `FILE.arrivals`: JSON
(`format = 1`, unknown keys refused when it is read) of how many times each
routine the spec names was entered since power-on, taken at the same instant
as the state. `--load-state FILE` reads it when it exists. With it a resumed
record is the tail of the whole run for every spec the run itself accepts
but an input counted by frame or with `N+K` entries: `[[poke]]` on arrivals
(before and after the cut), `until.hit` above 1, an `input` clocked by `at`
on any routine, `tick.if`, `start`.

What it holds: `tick` (the number saved), `at` (the address the state stands
on), `arrivals` (raw counts by address: the tick routine, each `on` poke's,
the input clock, `start`, `until`), `start` and `until` (their matches, and
whether `start` had opened), `pads` (the last mask written per port),
`pokes` (the `on` pokes already written, in the state) and `fingerprint`
(the `tick`, `start`, `until` and `input.at` fragments the counts mean
something under).

- **The saved arrival is counted, and replayed.** The counts include the
  arrival the state stands on; the resumed run meets that arrival first and
  does not count it again. An `on` poke whose arrival is the saved one is
  already in the state; a `tick = N` poke with `N` the saved tick is written
  after the state, so the resumed run writes it again, as the whole run did.
- **Never guessed.** A resume is refused (exit 2) with the routine named
  when its spec names one the saving spec did not ("poke on routine_b: the
  arrivals file has no count for it"), when a fragment it uses says another
  thing (a different `tick.if`, `start` or input clock), when the file is of
  another tick than `--first-tick`, when a poke whose arrival is behind the
  state was not in the saving spec, or when the state was saved on the
  arrival that ended the record by `until`. Save the state again with the
  routine in the spec.
- A state with no `.arrivals` beside it (saved by an older luna) resumes as
  before, with the refusals above.
- A resumed record may save again (`--save-state-at` with `--load-state`):
  the counts continue and the new file is the one a run from power-on would
  have written at that tick.

```
$ luna ticks game.sfc --spec run.toml --out full.jsonl --save-state-at 40000 t40000.luna
$ ls t40000.luna*
t40000.luna  t40000.luna.arrivals
$ luna ticks game.sfc --spec run.toml --out tail.jsonl --load-state t40000.luna
$ diff <(tail -n +40001 full.jsonl) <(tail -n +2 tail.jsonl)      # the same lines
```

### Comparing two records — `--compare`

```
luna ticks --compare <A> <B> [--csv <FILE|->] [--zone NAME]...
```

Two records of the same game (two builds, or a port and the program it
reproduces) say where they part ways: the **first tick** where a zone's
bytes differ, with the zone, the byte offset inside it and both byte
values. No ROM and no spec: the records may come from luna or from any
program that writes the format. Ticks are paired by `t`, never by frame or
cycles, and `frame`, `cycles` and `beam` are never compared.

```
$ luna ticks --compare original.jsonl port.jsonl --csv diff.csv
first divergence at tick 3, zone `halves`, byte 0: A=02 B=ff (3 of 5 tick(s) differ)
$ echo $?
1
$ cat diff.csv
t,zone,first_offset,a,b,differing_bytes
3,halves,0,02,ff,1
4,halves,0,03,00,1
5,halves,0,04,01,1
```

- Both headers must name the same zones, of the same lengths (the `at`
  may differ: it is where each machine keeps them). Otherwise the
  comparison is refused; `--zone NAME` (repeatable) restricts it to zones
  both records have.
- The bytes are compared as stored, in memory order. Records of different
  `endian` differ wherever a word does; the summary does not decode them.
- A record shorter than the other diverges by `length` at the first tick
  it lacks, and the summary gives both end lines' reasons. A record without
  its end line is compared as far as it goes and reported as cut short.
- `--csv` has one row per differing zone per tick, all of them, the first
  row being the first divergence, so a spreadsheet can plot where the two
  runs drift. `a` and `b` are the bytes at `first_offset`. When one record
  is shorter, a last row (zone `-`, `present` / `absent`) marks the first
  missing tick.
- Exit 0: identical. Exit 1: they diverge. Exit 2: they cannot be compared
  (unreadable, not a version-1 `tick-record`, different zones, a tick line
  out of order).

### How long each tick lasted — `--intervals`

```
luna ticks --intervals <RECORD|-> [--over N] [--csv FILE] [--frame-cycles X] [--cycle-hz HZ]
```

`luna profile`'s `lag` flags full frames, not the duration of a tick
(see [the trap](#the-trap-lag-is-not-the-duration-of-a-tick)). The duration
is the distance between two consecutive arrivals on the tick routine, and
a record already holds it: the `cycles` of each tick line. `--intervals`
reads a record written earlier, by luna (`luna ticks --spec`, or the
`record_ticks` tool) or by any program that writes the format, and gives
each tick's length from its arrival to the next one, in frames and
milliseconds, the mean, the longest tick and, with `--over N`, the ticks
lasting more than `N` frames (fractional: `--over 2.5` lists the ticks
that spilled into a third frame).

```
$ luna ticks --intervals record.jsonl --over 3 --csv intervals.csv
5 tick(s), 4 measured (arrival to arrival, NOT lag frames); frame = 357366 snes_master cycles
mean 3.000 frame(s); longest: tick 1 with 3.000 frame(s) (49.92 ms)
0 tick(s) over 3 frame(s)
```

- **The conversion to frames.** A record of luna says `snes_master` at
  21 477 272 Hz (NTSC) or 21 281 370 Hz (PAL) in its header: a frame is
  then 357 366 or 425 568 of those cycles and the milliseconds come from
  the rate. A record of another machine counts `cycles` in its own unit
  (a quarter of its master clock, for instance), which the header does
  not turn into a frame length without ambiguity: give
  `--frame-cycles X` (cycles of one frame in that unit), and `--cycle-hz`
  for the milliseconds, which are left out otherwise. Without
  `--frame-cycles` such a record is refused (exit 2), never guessed.
- `frame_delta` in the CSV is the whole number of frame boundaries crossed
  between the two arrivals (the `frame` fields), which the beam's phase
  can put one off; `frames` is the exact length over the frame, the one
  `--over` compares.
- The last tick has no next arrival and no duration. A record without its
  end line is measured as far as it goes and said to be cut short. A
  tick missing in the record, or a clock that goes backwards, refuses the
  measure.
- `--csv` writes one row per measured tick,
  `t,frame_delta,cycles,frames,ms,over`, to a file (the summary is on
  stdout). Exit 0: measured; exit 2: it cannot be measured. The MCP tool
  is `tick_intervals`.
- Two records of the same game (a port and the program it reproduces)
  compare tick by tick with `--intervals` on each, then
  [`--compare`](#comparing-two-records----compare) for the zones.

## `luna bench` — whole-corpus compatibility report

```
luna bench [OPTIONS] [DIR]
```

Runs every `.sfc`/`.smc` in `DIR` headless, detects anomalies (crashes,
freezes, dead APU, missing firmware) panic-safely, and writes a
compatibility report + one markdown bug file per finding. Reports stay
local (gitignored under `--out`).

| Option | Default | Purpose |
|---|---|---|
| `[DIR]` | `tests/roms` | Directory of ROMs to scan. No ROM ships with luna: point it at your own dumps. |
| `--out <DIR>` | `tests/roms/bench` | Output dir for `report.md`, `bugs/*`, `screenshots/*`. |
| `-f, --frames <N>` | `600` | Frames to run per ROM. |
| `--input <SCRIPT>` | Start-pulse | Override the default title-clearing input ([input scripts](input-scripts.md)). |
| `--jobs <N>` | `1` | Bench up to N ROMs at once (`0` = one per CPU). Same progress lines, report and bug files, in the same order, as a serial run. |

Each ROM runs alone in its own emulator, so a corpus spreads over every
core: the 41-title local corpus takes 85 s serially and 15 s with
`--jobs 0`.

```bash
luna bench ~/roms --jobs 0 --out /tmp/bench
```

Before a release, `tools/commercial-negative-control.sh` runs `bench` and
the DMA oracle (`[asserts.dma] unsafe_writes = 0`, through `luna test`)
over the same corpus. A commercial ROM was written by professionals and ran
on real consoles, so an alarm there is almost surely luna's.

## `luna spc-dump` — export a `.spc` sound file

```
luna spc-dump [OPTIONS] <ROM>
```

Runs the ROM until its music driver is playing, then writes the live APU
state as a `.spc` file (`SNES-SPC700 Sound File Data v0.30`): SPC700
registers + 64 KB ARAM + 128 DSP registers + IPL ROM, playable in any SPC
player. Step far enough in — and pulse Start via `--input` — that the
music has started before the snapshot.

| Option | Default | Purpose |
|---|---|---|
| `<ROM>` | — | Path to the ROM. |
| `-n, --steps <N>` | `5000000` | CPU instructions before the snapshot. |
| `-o, --out <PATH>` | `<rom-stem>.spc` | Output path for the `.spc`. |
| `--force-mapper <M>` | auto | As in `state`. |
| `--force-region <R>` | header | As in `state`. |
| `--dsp1-rom <PATH>` | — | Install `dsp1b.rom` then load (DSP-1 games). |
| `--input <SCRIPT>` | — | Joypad-1 script applied before the snapshot ([input scripts](input-scripts.md)). |

```bash
luna spc-dump "game.sfc" -n 8000000 -o /tmp/song.spc
```

## `luna audio-check` — did the sound break?

```
luna audio-check [OPTIONS] <WAV>
```

Listening to a long run to find a lag, a noise or a silence does not scale,
and it cannot be repeated. `audio-check` reads the WAV the core produced
(`luna state --audio-out`, 32 040 Hz) and reports, with the numbers it
measured, four kinds of fault. It reads files only; it never starts the
emulator.

| Kind | What it is | How it is told |
|---|---|---|
| `gap` | a hole in a sound that was playing | stretches of one eighth of a frame whose RMS is under `--gap-floor`, lasting `--gap-min-frames` to `--gap-max-frames`, after `--gap-before` frames averaging at least `--gap-level`, with sound again after. The sound must stop abruptly (the RMS of the 32 samples before the hole is at least `--gap-edge-ratio` of the level before): a musical rest fades out and is not a gap. Silence at the start, and a fade at the end, are never gaps. |
| `click` | a jump out of the slope of the signal | the second difference of a channel is at least `--click-floor` and `--click-ratio` times the mean second difference of the 32 samples around it. A click whose preceding 32 samples are 8 times quieter than the following ones is an attack from silence and is kept as a `note`, not a fault. |
| `saturation` | clipping | at least `--sat-run` consecutive samples at +32767 / -32768 on one channel. |
| `voice-cut` | a voice that vanished with no release | with `--voices-dir` (the `voice0.wav`..`voice7.wav` of `luna state --voice-wav-dir`): a voice above `--voice-level` that falls to exact silence in fewer than `--voice-cut-samples` samples, keeping at least `--voice-decay-ratio` of its earlier peak (a hardware key-off decays over about 8 ms, 256 samples, and does not). |

```
luna audio-check run.wav --region pal --voices-dir voices/ --json
GAP frame 145 t=2.416s sample 77400 duration 2.19 frames (1170 samples) level 647.1 -> 499.4 edge rms 184 [gap_floor, gap_level, ...]
CLICK frame 85 t=1.719s sample 55071 ch L level 13091.8 -> 5010.8 jump 20475 ratio 99.3 [click_ratio, click_floor, click_span]
faults: 399 frame(s) of 640.7 samples at 32040 Hz (Pal), gap 0 click 1 saturation 0 voice-cut 0 (notes 0)
```

One line per fault: kind, nominal frame, time, sample, the measured values and
the names of the thresholds that decided it. Exit code: `0` = no fault of a
`--fail-on` kind, `1` = at least one, `2` = usage or I/O error.

| Option | Default | Purpose |
|---|---|---|
| `<WAV>` | — | 16-bit PCM, mono or stereo. |
| `--voices-dir <DIR>` | — | Enables the voice-cut check. |
| `--region <ntsc\|pal>` | `ntsc` | Sets the frame length: 533.1 samples (NTSC, 60.0988 Hz) or 640.7 (PAL, 50.007 Hz) at 32 040 Hz. |
| `--json` | off | The report below instead of text. |
| `--fail-on <LIST>` | `gap,click,saturation` | The kinds that make the exit code 1. A voice cut is listed but does not fail unless asked for (see the limits). |
| `--gap-floor` | `16` | RMS under which a stretch is silent. |
| `--gap-level` | `256` | RMS the sound before a gap averages at least. |
| `--gap-before` | `3` | Frames of sound required before a gap. |
| `--gap-min-frames` | `0.75` | Shortest gap. Under one frame, because a hole does not fall on the frame grid. |
| `--gap-max-frames` | `60` | Longer silence is a pause. |
| `--gap-edge-ratio` | `0.35` | How abruptly the sound must stop. |
| `--click-ratio` | `40` | Second difference over its local mean. |
| `--click-floor` | `4000` | Smallest second difference, so quiet noise does not trigger. |
| `--sat-run` | `4` | Consecutive samples at the rails. |
| `--voice-level` | `2000` | A voice cut falls from above this peak. |
| `--voice-cut-samples` | `32` | The fall takes fewer samples than this. |
| `--voice-decay-ratio` | `0.25` | A release decay leaves less than this fraction of the earlier peak in those samples. |

`--json` prints schema 1: `{schema, wav, rate, channels, samples, duration_s,
region, frame_samples, frames, voices, thresholds{...}, fail_on, faults[],
summary{gap, click, saturation, voice_cut, notes}, verdict: "ok"|"faults"}`.
Each fault has `kind`, `severity` (`fault` or `note`), `frame`, `sample`,
`time_s`, `threshold`, and the numbers of its kind (`duration_frames`,
`level_before`, `level_after`, `edge_rms`, `magnitude`, `ratio`, `run`,
`channel`, `voice`). The MCP tool `audio_check` takes the same options and
returns the same JSON.

What it cannot see, honestly:

- **The core's stream, not the host's.** The WAV is what the S-DSP produced.
  The resampling, the pacing and the underruns of the GUI's audio thread are
  not in it: a crackle heard in the GUI and absent here is the host's.
- **Nominal frames.** A WAV has no frame marks; a frame is the region's
  nominal length cut on a grid from sample 0, so `frame` is accurate to a
  frame or so, and a hole is not tied to the grid.
- **A voice cut can be legitimate.** The hardware ends a voice with no release
  at the end of a BRR sample that is not looped, which looks like a forced
  stop. That is why a voice cut does not fail by default; the list of cuts and
  their positions is the tool for a voice that must not stop.
- **A quiet voice cut is not listed.** A voice that falls from under
  `--voice-level` (2 000) is ignored, however sharp the fall. To look for
  voices cut just after their key-on, where the level is still low, lower it:
  `luna audio-check out.wav --voices-dir v/ --voice-level 300`. Expect more
  legitimate cuts in the list.
- **A truncated file is silent.** A WAV that simply ends (a crash, a short
  run) shows no gap: an ending is not a hole.
- **A click is not proof of a fault.** A sharp attack over a sound already
  playing looks like a click. The ratio and the levels are in the line;
  tune `--click-ratio` / `--click-floor` for the material.

### How the defaults were chosen

On 2026-11-10, with the build of that day. Three sets, none with a game in
the repository.

- **Clean music** (the SPC700 test ROMs, PAL, 400 frames, `--voices-dir`):
  `ItaloTest`, `Axel-F`, `FFVIIPrelude`, `SpeechSynth`, `PlayTwoSong`,
  `Twinkle` and `PitchMod` all give `ok` (no gap, click or saturation). The
  voice files list 22 cuts for `Axel-F` and 10 for `SpeechSynth`: short
  samples that end without a loop, the case above.
- **A census of 41 commercial titles** (local only; the first 900 frames of
  each, no input):

  | Kind | Titles raising it | Faults |
  |---|---|---|
  | `gap` | 1 of 41 | 1 (a 1.1-frame hole in a level of about 600, abrupt: unexplained, left for a listener) |
  | `click` | 0 of 41 | 0 |
  | `saturation` | 0 of 41 | 0 |

  The first gap rule (silence under the floor after sound) raised 74 gaps in
  11 titles: music has rests. The abruptness rule (`--gap-edge-ratio`) brought
  it to 1. For the margin: at `--click-ratio 15 --click-floor 1500` the census
  gives 26 clicks in 5 titles, at `10` / `800` it gives 204 in 12, mostly the
  ends of sounds that stop short; the defaults sit above that noise.
- **A known glitch**: `PitchMod` before the S-DSP stepping fix, where a voice
  restarts at 1.72 s. The analyzer sees it as a `click` (a jump of 20 475 in a
  signal at 13 092 RMS, ratio 99), not as a gap, at frame 85; the file after
  the fix shows the same jump, so it is still in the stream.

```bash
luna state game.sfc --until-frame 1200 --audio-out run.wav --voice-wav-dir voices/
luna audio-check run.wav --voices-dir voices/ --json | jq '.faults[] | {kind, frame, time_s}'
```

## `luna race-sweep` — which instruction is the race?

```
luna race-sweep [OPTIONS] --from <SPEC> --to <SPEC> <ROM>
```

A race between the main loop and an interrupt is won by luck on a frame and
lost on another, and a one-in-ten-thousand loss shows nothing in a test that
passes nine thousand times. `race-sweep` removes the luck: it takes a
snapshot where you say, runs the program to its end once as the **baseline**,
then, for **every instruction** of a routine and from that same snapshot,
forces an NMI (or an IRQ) just before it
([`--inject-nmi-at`](cli-run-state.md#forcing-an-interrupt---inject-nmi-at---inject-irq-at)
does one such run by hand) and compares the outcome with the baseline's.

| Option | What it sets |
|---|---|
| `--from SPEC`, `--to SPEC` | the swept range, both ends included: a `.sym` label, `label+N`, or `BANK:OFFSET` in hex. Every instruction address the baseline executes in it is a trial (an address it never runs is not swept). |
| `--kind nmi\|irq\|both` | the interrupt forced at each address (default `nmi`). |
| `--hit N` | inject at the N-th arrival of each address (default 1); an address the baseline reaches less often is not swept. |
| `--warm-until-pc SPEC` [`--warm-hit N`], or `--warm-frames N` | where the sweep starts, and the snapshot is taken: the N-th arrival on a routine, or an absolute frame number. Default: right after reset. |
| `--until-pc SPEC` [`--until-hit N`], or `--until-frame N` | the end of every run, baseline and trials: the N-th arrival on a routine (counted from the snapshot; standing on it counts), or an absolute frame number. One of the two is required. |
| `--compare SPEC[:COUNT]` | bytes that must be equal at the end (repeatable): `BANK:OFFSET` in hex or a symbol, `:COUNT` bytes (a symbol defaults to its size in the `.sym`; a bare `BANK:OFFSET` takes its count as `BANK:OFFSET:COUNT`). |
| `--max-steps N` | instruction budget of the baseline (default 20 000 000); a trial gets four times the baseline plus 100 000, within this. |
| `--allow-baseline-interrupt` | run although the window takes a real interrupt of its own (see below). Default: refused, exit 2. |
| `--jobs N` | trials in parallel (0 = one per CPU). The report is the same for any value. |
| `--json`, `--out PATH` | the report as JSON (schema 1) instead of text; into a file instead of stdout. |
| `--fail-on-race` | exit 1 when a race was found, or when every injection was refused. |
| `--sym`, `--force-mapper`, `--force-region`, `--power-on` | as for `luna state`. |

What you compare is the point of the sweep: **the invariants of the main
thread**, bytes that an extra interrupt must not move. Not a counter the
handler also counts in (it legitimately differs by one): a value the main
thread derives at the end, such as a checksum, a sum that must equal a
count, or the flag a wait loop sets. The end is a place the program reaches
(`--until-pc`) or a frame, never an instruction count, so the extra NMI the
trial adds does not shift it.

Each trial ends one of six ways:

| Verdict | Meaning |
|---|---|
| `identical` | the compared bytes equal the baseline's. |
| `DIFFERS` | at least one differs: the address, symbol, baseline and injected byte (hex) are listed. This address is racy. |
| `not taken` | the injection was refused, with the reason: `NMITIMEN.7` clear for an NMI, the I flag set for an IRQ, a stopped CPU. **Nothing was tested at that address**, and the summary says so; it is never counted as a pass. |
| `END NOT REACHED` | the end was not reached within the budget: a hang, or a lost wake-up. A finding like `DIFFERS`. |
| `not reached` | the arrival to inject at never came (the run ended first). |
| `NESTED` | only with `--allow-baseline-interrupt`: the baseline runs this address inside the handler of an interrupt the window took by itself. A second interrupt there is a nested NMI, which hardware does not give: the trial is not run, is never counted as racy, and does not fail `--fail-on-race`. |

**Pick a window with no interrupt of its own.** The baseline counts the
interrupts the CPU takes (`baseline_interrupts` in the JSON: kind, the
instruction index it was taken at, the index after its `RTI`). If the window
holds one (a natural NMI at line 225 landing inside it), each trial would add
a second interrupt a few thousand cycles after the first, or nest one inside
the handler: neither can happen on hardware (one NMI per frame), so every
difference found would be an artifact. The sweep is therefore refused (exit 2,
`error: the window contains a real NMI at instruction N of M; …`): warm up at
a point with no interrupt in the next M instructions, or shorten the window.
`--allow-baseline-interrupt` runs it anyway: the trials at addresses the
baseline executes inside the real handler are `NESTED` (not run), and the
report carries a `WARNING:` line (`warnings` in the JSON) saying the other
trials, before or after the real interrupt, stack a second one and must be read
with that in mind. A window that is the wait for an interrupt (the end
condition is the return of the very NMI it waits for, as in a lost wake-up
search) holds a real one by construction: use the flag there, and read each
forced NMI as that one arriving early.

The baseline is run twice from the snapshot before any trial: a run that
does not reproduce from its snapshot cannot be compared, and the command
stops with an error (exit 2) rather than report noise. The sweep is
deterministic: two runs, or any `--jobs`, print the same bytes.

A synthetic ROM keeps a 16-bit counter whose low byte `store`s to `$20`; its
main loop does `LDA $20 / CLC / ADC #1 / STA $20` forty times, and the NMI
handler does `INC $20` (and counts its entries in `$23`). The main thread
ends by computing `$24 = $20 - $23`, which is 40 whatever the number of
interrupts: that is the invariant.

```
luna race-sweep game.sfc --warm-until-pc loop --from loop --to loop_end \
  --until-pc end --compare invariant --fail-on-race
# race-sweep $00:8012..$00:8023  NMI  inject at arrival 1  end: pc $00:802F hit 1  baseline 365 instructions
#   compare $7E:0024 x1 = 28  (invariant)
#   ADDRESS    SYMBOL                   KIND VERDICT
#   $00:8014   clc                      NMI  DIFFERS: $7E:0024 invariant 28 -> 27
#   $00:8015   adc                      NMI  DIFFERS: $7E:0024 invariant 28 -> 27
#   $00:8017   store                    NMI  DIFFERS: $7E:0024 invariant 28 -> 27
# 9 addresses swept, 3 racy (9 trials: 6 identical, 3 differ, 0 end not reached)
```

The `= 28` after the compared bytes is what the baseline ended with (hex, memory
order): check that it is the *right* value, not only the one every trial is
compared to; a baseline that is itself wrong hides the race it should show.
Exactly the three instructions between the load and the store are racy: an
interrupt there loses the handler's increment (the invariant reads 39, `27`
in hex). Replace the read-modify-write by one `INC $20` and the sweep finds
nothing. Wrap it in `SEI`/`CLI` and `--kind both` shows what the guard does
and does not do:

```
#   $00:8015   clc                      NMI  DIFFERS: $7E:0024 invariant 28 -> 27
#   $00:8015   clc                      IRQ  not taken: I flag set, IRQs are masked
# …
# 11 addresses swept, 3 racy (22 trials: 14 identical, 3 differ, 0 end not reached, 5 NOT TAKEN: not tested)
```

`SEI` keeps the IRQ out of the window (those trials are refused, and listed)
and does nothing against an NMI. A lost wake-up reads differently: a loop
that tests a flag the NMI handler sets and then `WAI`s hangs when the NMI
lands between the test and the `WAI`, and the trial there ends `END NOT
REACHED`.

Limits. The interrupt is forced on **instruction boundaries**, which is where
a real one lands (the CPU polls at the last cycle of an instruction); the
injected edge is synthetic (see the page above: a frame can see two NMIs),
and an NMI that arrives only because it was forced can reach a state the
console never reaches. Sweep the window where the race can happen, not the whole routine around it: an
NMI forced where the program has not yet announced it is ready (or has already
been woken) changes a lag counter or a flag by design, and the sweep reports it
like any other difference. A clean sweep says no boundary of the range loses the
bytes you compared, from the state you warmed up to; it does not say the
bytes you did not compare are right. The MCP tool `race_sweep` takes the
same options (`from`, `to`, `kinds`, `hit`, `warm_until_pc`, `warm_hit`,
`warm_frames`, `until_pc`, `until_hit`, `until_frame`, `compare`,
`max_steps`, `allow_baseline_interrupt`) and returns the schema-1 report; it sweeps from where the
session stands (or from the warm-up) and leaves the session at that state.
`luna-api`: `Emulator::race_sweep` (and `race_sweep_baseline`,
`race_sweep_trial`, `race_sweep_report` to spread the trials over several
emulators, as `--jobs` does).

Exit code: `0`, or with `--fail-on-race` `1` when a trial `DIFFERS` or loses
its end, or when every injection was refused (nothing was tested); `2` for a
usage error (an unknown symbol, no end condition, a baseline that does not
reach its end or does not reproduce); `1` for a failure of the run itself.

## `luna cart-check` — is the header ready for a physical cartridge?

```
luna cart-check [--json] [--no-sram] <ROM>
```

An emulator forgives what a repro board or a console does not: a copier
header still on the file, a checksum that no longer matches, a size byte
that disagrees with the image, vectors that point outside the ROM. The
command reads the file only (it never starts the emulator) and prints one
line per finding, `SEVERITY CODE: message`, each message saying what to fix.

| Severity | Meaning |
|---|---|
| `ERROR` | The cartridge cannot boot or be built as it is. |
| `WARN` | The header contradicts itself or the file. |
| `INFO` | A fact worth knowing (a rule with no documented source is never more than this). |

Exit code: `0` = no `ERROR`/`WARN` (`INFO` allowed), `1` = at least one,
`2` = the file cannot be read. `--json` prints `{rom, errors, warnings,
infos, ok, findings: [{severity, code, message}]}` instead. The MCP tool
`cart_check` (`path`) returns the same findings.

| Code | Severity | What it checks |
|---|---|---|
| `SMC_COPIER_HEADER` | error | The file carries a 512-byte copier header (size % 1024 == 512); a chip holds the bare ROM. |
| `ROM_TOO_SMALL` | error | Under 32 KiB: no internal header. |
| `HEADER_FOUND` | info | Where the internal header was read (LoROM, HiROM or ExHiROM position). |
| `CHECKSUM_COMPLEMENT_INVALID` | error | Checksum and complement do not XOR to `$FFFF`. |
| `CHECKSUM_MISMATCH` | warn | The declared checksum is not the ROM's sum (a non-power-of-two image counted with its tail mirrored). |
| `SIZE_NOT_32K_MULTIPLE` | info | The image is not a multiple of 32 KiB. |
| `SIZE_NOT_POWER_OF_TWO` | warn | The image is not a power of two (2.5 MB, say). A repro board takes a power-of-two chip and requires the completed image: the message gives the size, the next power of two, and says to mirror the tail as the board maps it (ABCDEEEE for 2.5 MB in 4 MB) and recompute the checksum. |
| `ROM_SIZE_BYTE_MISMATCH` | warn | `$FFD7` is not the image size rounded up to a power of two. |
| `LOROM_BIGLOROM` | info | A LoROM image above 2 MiB (BigLoROM): the data above 2 MiB is reachable only through banks `$40-$7D` / `$C0-$FF`, the board must wire bank bit BA6 to the ROM, and `$FFD7` must be the size rounded up (4 MB = `$0C`; a wrong byte is `ROM_SIZE_BYTE_MISMATCH`). |
| `LOROM_BIGLOROM_SRAM` | info | Such an image above 3 MiB with SRAM: the SRAM must sit in the lower 32 KiB of banks `$70-$7D` only. |
| `MAP_MODE_MISMATCH` | warn | `$FFD5` (`001s mmmm`) does not fit the position the header was found at. |
| `VECTOR_RESET_EMU` | error | The emulation RESET vector is `$0000`, `$FFFF` or below `$8000`. |
| `VECTOR_NMI_EMU`, `VECTOR_IRQ_EMU`, `VECTOR_NMI_NATIVE`, `VECTOR_IRQ_NATIVE` | warn | Same test on the other vectors. |
| `CHIPSET_UNKNOWN` | warn | `$FFD6` (or the `$FFBF` sub-type for `$Fx`) is not a documented code. |
| `CHIPSET_NOT_EMULATED` | warn | The board names a chip luna does not emulate: it cannot be checked in luna. |
| `CHIPSET_COPROCESSOR` | info | The board carries a coprocessor luna emulates; the cartridge must fit it. |
| `SRAM_BATTERY_WITHOUT_SRAM` | warn | The chipset declares a battery but the SRAM size is 0 (Super FX boards excepted: their save is the GSU RAM). |
| `SRAM_WITHOUT_RAM_CHIPSET` | warn | A SRAM size with a chipset that says no RAM. |
| `SRAM_NOT_BATTERY_BACKED` | info | RAM with no battery: lost at power-off. |
| `SRAM_DECLARED` | error | Only with `--no-sram` (MCP `no_sram`): any declared save RAM, whether the size byte `$FFD8` or a RAM/battery chipset code. For a cartridge that saves nothing, as the original did. |
| `REGION_DECLARED` | info | The video standard the country byte `$FFD9` declares: NTSC (60 Hz) or PAL (50 Hz). |
| `SRAM_SIZE_IMPLAUSIBLE` | info | SRAM size byte above 7 (over 128 KiB). |
| `COUNTRY_UNKNOWN` | warn | Country byte above `$14`: no video standard can be derived. |
| `COUNTRY_VIDEO_AMBIGUOUS` | info | Country `$0E` (Common) says neither NTSC nor PAL. |
| `COUNTRY_GAMECODE_MISMATCH` | info | With an extended header, the game code's last letter disagrees with the country. |
| `TITLE_NOT_PRINTABLE` | warn | A title byte outside `$20..$7E` (zero/`$FF` padding instead of spaces included). |
| `TITLE_EMPTY` | info | The title is 21 spaces. |

Sources: the header tables of fullsnes and the snesdev wiki (field layout,
chipset and country codes, vectors in `$8000..$FFFE`, the "Header
Verification" list) and ares `mia/medium/super-famicom.cpp` (`board()`,
`scoreHeader`). BigLoROM: fullsnes (Cartridge ROM Capacity, LoROM Mapping)
and luna's own LoROM mapper, which continues the 32 KiB banks through
`$40-$7D`. Hypothesis, not modelled: on a real board the lower halves of those
banks may also map ROM ("mapped twice in the 64K hirom banks").

```bash
luna cart-check "game.sfc"
# INFO HEADER_FOUND: internal header read at ROM offset $007FC0 (LoROM position, ...)
# WARN CHECKSUM_MISMATCH: the header declares checksum $1234 but the ROM sums to $5678 ...
luna cart-check --no-sram "game.sfc"
# ERROR SRAM_DECLARED: the header declares save RAM (size byte $03 at $FFD8, chipset $02) but this cartridge must save nothing ...
luna cart-check --json "game.sfc" | jq '.findings[] | select(.severity != "info")'
```

## `luna strict` — what a real console would have refused

```
luna strict [--frames N] [--json] [--force-mapper M] [--force-region R]
            [--power-on S] [--input S] [--input2 S] [--input-at ROUTINE]
            [--poke-at ROUTINE [--poke-hit N] --poke NAME=HEX]... [--sym FILE] <ROM>
```

An emulator lets through accesses a console ignores: a byte written to VRAM
while the picture is drawn simply vanishes on hardware, and so does a DMA
that reads the I/O registers. A game that works in an emulator can break on a
cartridge for that reason. `luna strict` runs the ROM for `--frames` frames
(600 by default) with a **hardware strict journal** on and prints one line per
distinct (rule, instruction address, address touched), with how many times it
happened and where it first did.

The journal only observes. It never changes what the machine does: the frame
hash of a run is the same with and without it (`luna run --print-fbhash`
proves it on any ROM).

| Rule | Fault | Source |
|---|---|---|
| R1 | Write to `$2118` / `$2119` while the picture is drawn (not in `VBlank`, not in forced blank, line 0 included): the byte is dropped. | ares `ppu/io.cpp` `writeVRAM`; Mesen2 `CanAccessVram` |
| R2 | Write to `$2104`, same condition: it lands on the sprite the PPU is evaluating. | ares `writeOAM` |
| R3 | Write to `$2122` while the PPU fetches colours (line 1 to the last visible one, H clock 88 to 1095): it lands on the entry being fetched. | ares `writeCGRAM`; Mesen2 `CanAccessCgram` |
| R4 | Read of `$2138` / `$2139` / `$213A` (conditions of R1, R2) or `$213B` (those of R3): not the addressed byte. | ares `readOAM`, `readVRAM`, `readCGRAM` |
| R5 | DMA or HDMA access to the A-bus zone the hardware blocks in banks `$00-$3F` / `$80-$BF` (`$2100-$21FF`, `$4000-$41FF`, `$4200-$421F`, `$4300-$437F`): reads as 0, a write is dropped. | ares `cpu/dma.cpp` `validA` |
| R6 | DMA between WRAM and `$2180`: the B side does not happen. | ares `cpu/dma.cpp` `transfer` |
| R8 | Manual read of `$4016` / `$4017` while the auto-joypad read runs (`$4212` bit 0). | ares `cpu/io.cpp` |
| R9 | Read of `$4218-$421F` while the auto-joypad read runs (`$4212` bit 0): the registers are the shift registers the console is filling, so the value is a partial word (zero at the start, one more bit every 256 master clocks, 4224 in all). Wait for the flag to fall, as the SDK does. | ares `cpu/io.cpp`, `cpu/timing.cpp` `joypadEdge`; Mesen2 `SnesReadDuringAutoJoy` |
| R10 | CPU write to `$2100` (INIDISP) while the picture is drawn (`HBlank` included) with bit 7 on the data bus just before the write and bit 7 clear in the value: the PPU latches the register early, from the previous bus byte, and on a three-chip console corrupts sprite tile data. Mitigation: a write whose preceding bus byte has bit 7 clear (`sta $0f2100`, not `sta $802100`), or a value with bit 7 set. | the author's hardware tests (`inidisp-d7-glitch-test`, `inidisp-hammer-*`), not a reference emulator |
| R11 | CPU write to `$2133` (SETINI) while the picture is drawn, where bit 1 or bit 6 of the value differs from the previous bus byte: the PPU may latch the register early and show the old bits (red or blue dots in Mode 7 EXTBG). | the author's hardware test (`setini-early-read-mode7ex`); the exemption of `VBlank` and forced blank is a **hypothesis** carried over from INIDISP, not a measurement |
| R12 | Brightness 0 (`$2100` bits 0-3 clear) with the display on (force blank clear), over a picture that is not black, **held for every picture line of one frame**. A console does not draw brightness 0 as black but as a faint picture; luna, like ares and Mesen2, draws black. An **advisory** of a fidelity difference, not a hazard: nothing is lost on a console, the picture is simply not the one luna shows. Reported at the last CPU write to `$2100`, once per whole frame. | the author's hardware test (`inidisp_brightness_0`, "a simple test to demonstrate brightness 0 is not black on a SNES console"), which gives neither the level nor the console model: none is claimed |
| R13 | General-purpose DMA (a write to `$420B`) that begins while the picture is drawn (not `VBlank`, not forced blank) while at least one HDMA channel is enabled (`$420C` non-zero). On version 1 of the 5A22 the chip can crash if a general DMA finishes right before an HDMA transfer. An **advisory**: the condition is necessary, not sufficient; luna models neither the chip revision nor the "right before" window (the source gives none). Reported at the instruction that wrote `$420B`, with the A-bus address of the first channel of the burst as address. | snesdev wiki, errata of the S-CPU (5A22), DMA; not a reference emulator |

`VBlank` starts on line 225 (240 with overscan, `$2133` bit 2): a write on
line 224 is a fault, on line 225 it is not. A DMA is judged byte by byte, at
the line of each byte's own 8-master-clock slot: a burst that begins in
`VBlank` and runs past its end is reported on the bytes that land on picture
lines (the ones the console loses, and luna loses too), and a burst that
begins on the last picture lines is reported only on the bytes before line
225. `--dma-trace` shows the end of each burst (`end_line`, `end_hclock`). Two rules were left out
because no reference settles them: the effect of a DMA to a B-bus register
with no device, and open-bus values. There is no R7: that number was never issued, the first commit goes from R6 to R8, then R9.

**R10 and R11 cite the author's hardware tests, not a reference emulator.** Neither ares
(`ppu/io.cpp`) nor Mesen2 (`SnesPpu.cpp`) models the early latch, so these two rules rest on
undisbeliever's test ROMs (`snes-test-roms`, Zlib), run on real consoles and described in their
sources. `tools/fetch-undisbeliever-roms.sh` builds the ones the tests use, and
`cargo test -p luna-cli --test strict_undis` checks the verdicts. A worked example:

```
$ luna strict inidisp-hammer-0f8f.sfc            # stx $20ff: $8f on the bus, then $0f to $2100
R10 pc=$80:A34F $2100 cpu x106037 (first: frame 6 line 114 h 180)  ...early latch
$ luna strict inidisp-hammer-0f-long.sfc         # sta $802100: the bank byte $80 is on the bus
R10 pc=$80:A34E $2100 cpu x145803 ...
$ luna strict inidisp-hammer-long-0f2100.sfc     # sta $0f2100: the mitigation
strict: no hardware fault in 30 frame(s)
$ luna strict setini-early-read-mode7ex.sfc
R11 pc=$80:86AB $2133 cpu x147999 ...
```

Run over a local corpus of 41 commercial ROMs (600 frames each), R10 fires on two, one to four times each, and R11 on none; both
R10 sites are a `sta.l $802100` with a value whose bit 7 is clear, in picture time: the pattern the author's test
flags, written by professionals who could not know it. Over the 88 Peter Lemon test ROMs, neither rule fires.

The limits, stated as such: the rules see CPU writes only. `setini-early-read-obj` (and the
`inidisp-early-read-glitch-hdma` ROMs) write the register through HDMA, whose bus writes luna
does not judge here, so `luna strict` stays silent on them. That the glitch needs the data bus
byte of the *previous* cycle is the author's measurement; that `VBlank` and forced blank spare
SETINI as they spare INIDISP is a hypothesis.

**R12 is an advisory, and "held for a whole frame" is a measured choice.** The definition has three parts:
`$2100 & $8F == 0` (brightness 0, display on), a framebuffer row luna drew that is not pure black (a black
picture is black on a console too: the usual blank-by-brightness), and a run covering every picture line of a
frame (224, or 239 with overscan). A shorter run is deliberately not flagged. Measured with the first two parts
only, the rule fired on one of the 88 Peter Lemon ROMs (single-line blips) and on 22 of 42 local commercial files
(600 frames each): mostly a few lines (4 to 14) at the top of every frame, a fade begun a little late, which a
console shows for a few lines only. By run length: 1 line or more 22 commercial files, 8 lines or more 21, 30 or
more 12, a whole frame 4, and 0 of the 88 Peter Lemon ROMs from 8 lines up. The whole frame fires on four commercial
ROMs, each a frame (or more) at brightness 0 over a lit picture, which is the difference the rule exists to tell
you about; one more sits at 223 lines and is not flagged (that is the price of a threshold). Exit code `1` follows
the other rules: an R12 alone makes `luna strict` exit 1.

**R13 is an advisory too, and says less than it seems.** It answers one question: "does this ROM run a general DMA
during the picture while HDMA is on?", which is the situation in which the documented 5A22 revision-1 crash can
happen. It does not say the DMA ends right before an HDMA transfer, nor that the console is a model 1; it never
changes what luna does. The fix on the program's side is to start such a DMA in `VBlank` or in forced blank, or to
switch the HDMA channels off (`$420C = 0`) around it. Example, a ROM that enables HDMA channel 7 then copies a byte
by DMA on every pass of its loop, screen on:

```
$ luna strict hdma_then_dma.sfc
R13 pc=$00:8032 $8000 dma0 x405027 (first: frame 0 line 0 h 686)  general DMA during the picture with HDMA active: a model-1 5A22 can crash if it ends right before an HDMA transfer (advisory, revision not modelled)
```

```
$ luna strict inidisp_brightness_0.sfc            # white backdrop and checkerboard, INIDISP = 0
R12 pc=$80:8691 $2100 cpu x23 (first: frame 7 line 224 h 0)  brightness 0 with the display on over a lit picture, ... (advisory)
```

Exit code: `0` = no fault, `1` = at least one (or a core panic), `2` = the
ROM cannot be loaded. `--json` prints `{rom, frames, ok, occurrences,
overflow, faults: [{rule, what, pc, addr, origin, frame, line, hclock,
count}]}`; `origin` is `cpu`, `dma<n>` or `hdma<n>`. At most 4096 distinct
faults are kept; `overflow` counts the others. `luna run --strict-hw` prints the same list
after the final state (exit 1 on a fault), and the MCP tools `enable_hw_strict` /
`take_hw_faults` give it to a client (a `load_rom` turns the journal off).

**VRAM provenance: sprite tiles nobody filled.** Besides R1-R6 and R8-R13, `luna strict` and
`luna run --strict-hw` tag every VRAM byte written through `$2118` / `$2119` with its
writer (the instruction, or the DMA channel and its source, the frame, `OBSEL` at that
moment; a write the active display drops tags nothing). Once per frame the journal then
judges the sprite tiles the picture draws:

| Rule | Finding |
|---|---|
| S1 | A visible sprite draws a tile that no write touched since power-on, whatever that tile holds (blank included: with the default zero power-on a never-written tile is transparent, yet a console shows its undefined content). Its content is the power-on VRAM, which a console does not define, so a cartridge can show something else than the emulator. |
| S4 | The tile was last written while `OBSEL` (name base and name select, bits 0-4) put the OBJ character data elsewhere than it does now: the upload was made for another layout. |

One line per distinct (rule, tile), with the first sprite that drew it and the last write:

```bash
luna strict "game.sfc" --frames 600
# S1 tile $6A40 sprite #12 (char $0A2) obsel $63 (first: frame 2)  sprite tile drawn but never written: its content is the power-on VRAM  [never written]
# S4 tile $4000 sprite #3 (char $000) obsel $03 (first: frame 41)  sprite tile written under another OBSEL character layout than the one that draws it  [last write dma0 pc=$00:8120 src=$01:C000 frame 1 obsel $63, 32/32 byte(s)]
# strict: 0 fault site(s), 0 occurrence(s), 2 sprite tile finding(s) in 600 frame(s)
luna strict "game.sfc" --json | jq '.vram_provenance.entries[] | select(.rule == "S1")'
```

(Sample output: the addresses are those of an imagined ROM.) The exit code is `1` on any
finding, and `--json` carries them under `vram_provenance: {entries: [{rule, what,
tile_addr, sprite, sprite_tile, frame, obsel, last_write: {origin, pc, source, frame,
obsel, bytes_written} | null}], overflow}`. The MCP tools `enable_vram_provenance
{enabled}` and `take_vram_provenance` give it to a client; `luna-api` has the same pair.

What the check does not see, on purpose:

- It runs **once per frame, at the end of line 1**. An `OBSEL` change made later in the
  frame (a mid-frame switch of the OBJ base) is missed, and so is a tile uploaded after
  that point and needed in the same frame.
- Sprite visibility is **approximate**: the 32 sprites / 34 slivers per line limits are
  not modelled, so a tile of a sprite the line drops still counts.
- S1 is **per tile** (32 bytes): a tile written in part counts as written. It does not look at
  the content, so it fires with the default zero power-on too; `--power-on random` is not
  needed to see it, only to see what the console might show instead. A sprite the game never
  parked (OAM at power-on holds sprites at X = 0, Y = 0) draws tile 0: initialise the OAM or
  hide the sprites (Y = 240) before the screen goes on.
- The journal must be **on before the ROM runs**: `strict` and `--strict-hw` do it, but over
  MCP, call `enable_vram_provenance` right after `load_rom` (a `load_rom` turns it off). A tile
  written before the switch reads as never written.
- S4 is a **heuristic**: a game may re-upload on purpose, or keep tiles that the new layout
  never draws. Read it as a lead, then look at the writer it names.

**Playing a scenario.** A run with the pad at rest only sees the screens a
game reaches by itself. `--input`, `--input2` and `--input-at` (the grammar of
`luna state`: `frame:hex`, or `N+K:hex` counted from the N-th arrival on a
routine) press buttons during the run, so the menus, a match, the victory and
the GAME OVER can be played under the journal. `--poke-at ROUTINE` with
`--poke NAME=HEX` (and `--poke-hit N`, repeatable) writes bytes when execution
reaches a routine, to jump to a scene. A poke the run never reaches means the
scenario was not played: the exit code is `2`, not a false "no fault".
`--sym` names the symbols (default: the `.sym` beside the ROM).

```bash
luna strict "game.sfc" --frames 1800 --input "300:0x1000,310:0,400:0x0080,410:0"
luna strict "game.sfc" --frames 600 --poke-at menu_ready --poke mode=03
```

A ROM that is not written for the console's region can show faults only
under `--force-region`: a test ROM that waits for `VBlank` by polling `$4210`
reaches it late on a PAL frame (the flag stays set during the whole
`VBlank`) and prints into the first picture lines.
Measured on the 30 `CPUTest` ROMs of the pinned corpus (300 frames,
`--force-mapper lorom`): none faults in NTSC, 23 fault under
`--force-region pal`, all of them on R1 (425 occurrences). The 7 others
stay clean. A ROM of your own that is
clean in NTSC proves nothing for PAL: run both.

```bash
luna strict "game.sfc" --frames 300
# R1 pc=$00:8436 $2118 cpu x4 (first: frame 4 line 1 h 936)  VRAM write ($2118/$2119) outside VBlank and forced blank: dropped
# strict: 1 fault site(s), 4 occurrence(s) in 300 frame(s)
luna strict "game.sfc" --json | jq '.faults[] | select(.rule == "R5")'
```

## `luna assets-dump` — export the loaded graphics as PNGs

```
luna assets-dump [OPTIONS] <ROM>
```

Runs the ROM to a scene, then writes every graphics asset **currently
loaded** as PNGs: `screen.png`, `vram_tiles.png` (the whole 64 KB VRAM as
a tile sheet), `bg1..4_tilemap.png` (only the layers enabled in the
current mode; Mode 7 → one `bg1_tilemap_mode7.png`), `palette.png`, and
`sprites.png` (the 128 OAM sprites at native size, transparent). Also
raw `vram.bin` / `cgram.bin` and `oam.json` (sprite metadata).

> **This captures only what is loaded at that instant** (already
> decompressed by the game). Snapshot several scenes — different `-n`
> or `--until-frame`, or `--input` to reach them — to cover a whole game. A static
> whole-ROM rip is **not** possible: SNES graphics are
> game-specific-compressed with no standard layout.

| Option | Default | Purpose |
|---|---|---|
| `<ROM>` | — | Path to the ROM. |
| `-n, --steps <N>` | `5000000` | CPU instructions before the snapshot. |
| `--until-frame <F>` | — | Run to PPU frame `F` instead, as `state --until-frame` does. The frame reached under `-n` depends on how fast the code is; this takes the assets at the frame a test manifest checks. Excludes `-n`. |
| `--out <DIR>` | `/tmp/luna_assets` | Output directory (created if absent). |
| `--bpp <2\|4\|8>` | auto (BG1 mode) | Bit-depth for the VRAM tile sheet. |
| `--palette <N>` | `0` | CGRAM sub-palette row for the tile sheet (2/4bpp). |
| `--force-mapper <M>` | auto | As in `state`. |
| `--force-region <R>` | header | As in `state`. |
| `--dsp1-rom <PATH>` | — | Install `dsp1b.rom` then load (DSP-1 games). |
| `--input <SCRIPT>` | — | Joypad-1 script applied before the snapshot ([input scripts](input-scripts.md)). |

```bash
luna assets-dump "game.sfc" -n 8000000 --out /tmp/assets

# The VRAM a manifest with `frames = 200` asserts on, to read a block back.
luna assets-dump "game.sfc" --until-frame 200 --out /tmp/assets
# assets @ frame 200 (BGMODE $02, tile sheet 4bpp):
#   /tmp/assets/screen.png (5842 bytes)
#   …
```

Two of the files it writes for a Mode 7 test ROM, `bg1_tilemap_mode7.png`
and `palette.png`:

<div class="captures">
<figure><img src="../assets/captures/mode7-tilemap.png" alt="A flat 1024 by 1024 tilemap: sky, trees, a tiled floor"><figcaption>The tilemap, before the PPU transforms it</figcaption></figure>
<figure><img src="../assets/captures/mode7-palette.png" alt="A 16 by 16 grid of colour swatches, the first two rows in use"><figcaption>CGRAM, sixteen entries per row</figcaption></figure>
</div>

## `luna test` — manifest-driven homebrew tests

```
luna test [OPTIONS] [PATHS]...
```

Runs one TOML manifest per test (ROM, input, run bound, asserts) in
process, and exits `0` when every manifest passes, `1` on an assert
failure, `2` on a manifest or usage error (`2` wins over `1`; a manifest that errors is named, the others are still reported, and the run stops early). `[PATHS]` are manifest files or
directories scanned for `*.toml` (default `./tests`). The machine is set
per manifest, not by flags (`region`, `force_mapper`, `power_on`, `seed`).

| Option | Default | Purpose |
|---|---|---|
| `--update` | off | Rewrite each manifest's `asserts.fbhash`, its checkpoints' `fbhash` and the blocks that did not match with the measured values (regenerate goldens after an intended render change); formatting and comments are kept. A test it just rewrote reads `UPDATED`, not `FAIL`. |
| `--only <SUBSTR>` | all | Only run manifests whose path contains the substring. |
| `--report json` | — | Also print a machine-readable JSON report to stdout. |
| `--jobs <N>` | `1` | Run up to N manifests at once (`0` = one per CPU); same lines, same order and same exit code as a serial run. |
| `--render-all` | off | Compose the picture on every frame, as before. By default only the frames a manifest reads (a checkpoint's `fbhash`, the final frame) are composed: same report, less time. See [the picture is composed only where it is read](homebrew-ci.md). |

The manifest format, the assert families and a GitHub Actions recipe are
the subject of [Developing homebrew with luna](homebrew-ci.md).
