# Developing homebrew with luna — `luna test`

Homebrew developers have had no serious CI story: the classic loop is
"build, open an emulator, eyeball it". `luna test` turns
that into a declarative suite a pipeline can run in seconds — one TOML
manifest per test, executed in-process against the same `luna-api`
surface the GUI and MCP use, with the CLI's exit-code contract:

| Exit | Meaning |
|---|---|
| `0` | Every manifest's asserts passed. |
| `1` | At least one assert failed. |
| `2` | Manifest / usage error (bad TOML, missing ROM, no manifests found). |

```
luna test [PATHS...] [--update] [--only SUBSTR] [--report json] [--jobs N] [--render-all] [--no-share]
```

`PATHS` are manifest files, or directories scanned recursively for
`*.toml` (default: `./tests`).

**`--jobs N`** runs up to N manifests at once, each on its own emulator
(`0` = one per CPU; the default `1` is serial). The report is unchanged:
the same `PASS` / `FAIL` lines in the same order, the same `--report json`,
the same exit code. A corpus of 121 manifests takes 73 s serially and 16 s
with `--jobs 0` on six cores:

```bash
luna test --jobs 0 tests/
```

Only stderr (symbol-loading notes, warnings) interleaves across manifests.
**A manifest that cannot run does not hide the others.** One that fails
before its test starts (a missing key, a `[[poke]]` on a symbol the `.sym`
does not have, a ROM that does not load) is reported as `ERROR <path>:
<message>` on stderr, and every manifest that did run is reported as usual:
its `PASS` / `FAIL` / `UPDATED` / `SKIP` line, the summary and the
`--report json` document. The summary counts the errors (`, 1 errored`) and
the manifests left unrun (`, 2 not run`); the JSON report carries
`"errored"`, `"not_run"` and an `"errors"` array of `{"manifest", "error"}`
(the `tests` array holds only the manifests that ran). The exit code is
**2** whenever a manifest errored, even if another failed an assert (an
error is the stronger condition: the suite was not fully judged). `--update`
rewrites the manifests that ran and never an errored one.

The first error also stops the run early, so a broken suite does not burn
minutes: serially, the manifests after it are not started; with `--jobs`,
no worker takes a new manifest (the ones already running finish). The
manifests that finished by then are in the report, in manifest order,
whatever `--jobs`; which ones had finished depends on timing, and the
summary says how many were not run.

**The picture is composed only where it is read.** A manifest looks at the
screen on a few frames: a checkpoint's `fbhash`, the final frame (its hash
is in the report, and `asserts.fbhash` and `screenshot` read it). Composing
the picture on every other frame is over half the work of a run and changes
nothing the program can see, so `luna test` turns it off between the frames
that are read and back on for the frame that ends on each one, always at a
frame boundary. The `PASS` / `FAIL` lines, the failure messages, the
measured hashes and `--report json` are the same as with every frame
composed; only the time differs (the more frames before the first
picture, the larger the gain). A manifest whose picture is read at a frame
found by the run itself (a `[[checkpoint]]` with `at_symbol` and `fbhash`),
bounded by `steps`, or reading the picture before any frame has run keeps
every frame composed. **`--render-all`** restores that everywhere (to check
a doubt, or to compare), and `render = false` keeps its own meaning:

```bash
luna test --render-all tests/
```

**Manifests that begin the same share their beginning.** A suite often holds
many manifests of one ROM that press the same buttons for a while and part
later (a variant per ending, a checkpoint here, another there). `luna test`
orders such manifests by their input, runs them one after another, and lets
each resume from the machine state the one before took at the frame where
the two parts: the frames they have in common are played once. What a
whole-run assert counts from frame 0 goes with the state: the `WDM` hits,
the `$21FC` text, the DMA tally (`[asserts.dma]`), the pooled audio
(`audio_rms_min`), the instruction budget, the input already applied. The
`PASS` / `FAIL` lines, the failure messages, the measured hashes,
`--report json` and the exit code are byte for byte those of a run without
it, whatever `--jobs`; only the time differs, and one line on stderr says
what was shared:

```text
prefix sharing: 110 manifest(s) resumed from a shared state, 417741 frame(s) not replayed, 65 manifest(s) alone
```

Two manifests share when they start from the same machine (the ROM's bytes,
`force_mapper`, `region`, `power_on` and `seed`, `firmware`, `sym`, `port1`
and `port2`, `render`) and the state can speak for the first: it is taken
before any frame the second manifest reads (the picture of an `at_frame`
checkpoint needs the frame before it played by the manifest itself) and
before their input parts. The line is not printed when nothing was shared.
A manifest alone, as before, is one with a `[[poke]]`, `inject_nmi_at` /
`inject_irq_at`, `input_at`, an `at_symbol` checkpoint (`until_if`, `hit`),
a `steps` bound, `srm_in` / `srm_out`, `[asserts.trace]`, or `input2`,
`mouse` or `superscope` (also in a checkpoint). **`--no-share`** runs every
manifest from power-on on its own, as before sharing existed (to check a
doubt, or to time it):

```bash
luna test --no-share tests/
```

**A power-cycle pair keeps its order.** A manifest whose `srm_in` is another
one's `srm_out` (or two that write the same `srm_out`) runs after it, in
path order, exactly as a serial run would; `luna test` finds these chains
before starting and runs each one as a unit, in parallel with the rest.
Paths are compared by where the file lands, so `save.srm` and
`./sub/../save.srm` are the same file. Nothing else is ordered between
manifests: two that talk through anything but a battery file — a file a
script writes, a shared screenshot path — should not rely on `--jobs`.

## The manifest

```toml
# tests/boot.toml — "the game boots and reports ready"
rom = "../build/game.sfc"      # relative to this manifest
power_on = "random"            # optional: zero (default) | ones | random
seed = 1                       # optional: fixes the random machine (default 1)
sym = "../build/game.sym"      # optional (a beside-ROM .sym auto-loads)
force_mapper = "lorom"         # optional — headerless/WIP images
region = "pal"                 # optional: ntsc | pal — overrides the header
frames = 600                   # run bound: `frames` or `steps` (or checkpoints)
input = "300:0x1000,310:0"     # optional joypad script, or "@inputs/boot.txt"
input2 = "300:0x0080"          # optional joypad-2 script, same grammar
screenshot = "artifacts/boot.png"  # optional artifact, written after the run

[asserts]
wdm_empty = true               # SNES_ASSERT never fired (WDM channel silent)
nocash_contains = "BOOT OK"    # the $21FC TTY printed this
fbhash = "7429bf441a1c7d6c"    # displayed-frame hash — see below
audio_rms_min = 100.0          # the music is audibly playing

[asserts.values]               # loaded symbol (or "BANK:OFFSET") = expected
r_game_state = 0x02            # bare int = eq; a 16-bit variable is compared whole…
r_score = { ge = 0x1000 }      # …and tables give ge/gt/le/lt/ne thresholds
"results+16" = 0xFFFF          # symbol+N: N bytes in — decimal, 0x for hex

[asserts.blocks]               # byte-range equality, any memory space
"0000" = { space = "vram", hex = "7cc6cede..." }

[asserts.trace]                # a trace recorded at least `min` events
dma = { min = 1 }              # the boot uploaded something to VRAM by DMA

[asserts.ppu]                  # PPU registers, named as `luna state` prints them
inidisp = 0x0F                 # the screen is on at full brightness
bgmode = 5                     # …and the mode the example claims to demo
"windows.0" = 0x20             # `.` indexes arrays and nested tables
```

A Super FX cartridge adds one more table, `[asserts.gsu]`, with the same
vocabulary idea (the field names `luna state` prints under `gsu`). Keep it
out of a manifest for any other cartridge: with no GSU on board the table
fails instead of passing vacuously.

```toml
# tests/render.toml — a Super FX game: "the GSU ran, and nothing read under it"
rom = "../build/fxgame.sfc"
frames = 300

[asserts.trace]
superfx = { min = 1 }          # the GSU executed at least one opcode

[asserts.gsu]                  # Super FX state, named as `luna state` prints it
bus_violations = 0             # the CPU never read the cartridge while the GSU held it
instructions_executed = { gt = 10000 }
```

**Which console the ROM runs on** is set by three optional keys, all in
the manifest so a run never depends on a command-line flag:

- **`region`** — `"ntsc"` or `"pal"`, the video standard, whatever the
  cartridge header's country byte says (the CLI's `--force-region`; the
  older spelling `force_region` still works). It changes what the ROM can
  observe: 262 or 312 scanlines, 60 or 50 frames a second, and the PAL
  flag in `$213F`. Use it to check that a game behaves on the other
  standard **without building it twice**, including the case no header
  can express: an NTSC cartridge on a PAL console.
- **`power_on`** / **`seed`** — what RAM holds before the ROM boots.
- **`render = false`** — leave the picture uncomputed, as `--no-render`
  does: the same machine in about half the time, for a test that reads
  memory and never the screen. A manifest error with `asserts.fbhash`, a
  checkpoint's `fbhash` or `screenshot`.

  ```toml
  rom = "../build/game.sfc"
  render = false               # nothing below looks at the picture
  frames = 6000
  [[checkpoint]]
  at_symbol = "round_done"
  [checkpoint.values]
  round = 1
  ```
- **`force_mapper`** — for headerless or work-in-progress images.

```toml
# tests/boot_pal.toml — the same ROM, on a PAL console
rom = "../build/game.sfc"
region = "pal"
frames = 500                   # 10 s at 50 Hz

[asserts]
wdm_empty = true

[asserts.ppu]
stat78 = 0x13                  # $213F: bit 4 set, the console is PAL
```

What each assert means:

- **`wdm_empty`** — the SDK's `SNES_ASSERT` macro executes `WDM $00`;
  an empty log after the run is the "no assertions fired" green light.
- **`nocash_contains`** — the `$21FC` Nocash TTY is the ROM's printf
  channel (`SNES_NOCASH("...")`); assert on any marker text it prints.
- **`fbhash`** — the 64-bit displayed-frame hash (the same value
  `luna state --print-fbhash` emits — *not* the golden suite's SHA-256).
  Since v1.21.0 it is **fbhash v2**: FNV-1a 64 over the raw RGBA bytes,
  a pinned function that is stable across toolchains and architectures by
  construction (v1 used the standard library's hasher, which is not
  guaranteed to stay the same between Rust releases). After an
  **intended** render change — or when moving a corpus from a pre-v1.21.0
  luna — run `luna test --update` to regenerate every manifest's `fbhash`
  in place; formatting and comments are preserved.
- **`[asserts.values]`** — read memory through the loaded symbol table
  (or a literal `"7E:0100"` hex pair) and compare. A bare integer means
  `eq`; a table gives comparators — any of `eq`/`ne`/`ge`/`gt`/`le`/`lt`
  plus an optional `width = 1|2`. Without it the width is the
  variable's own: a symbol the `.sym` records as 2 bytes
  (`_sizeof_<name>`, which WLA-DX writes) is compared as a little-endian
  u16, so `cam_x = 21` fails when the variable holds 277. A symbol with
  no recorded size, an array, an address or a `symbol+N` key compares 1
  byte if every bound fits, else a u16 (a symbol the `.sym` sizes at 3
  bytes or more — an array, a struct — also prints a warning once, since
  only its start is compared: `width = 1` says that is meant, `key+N`
  names another element). A failure on fewer bytes than
  the symbol has says so (`values.cam_x (first byte of a 2-byte
  symbol): …`):

  ```toml
  [asserts.values]
  r_lives = 3                      # exact
  r_score = { ge = 0x1000 }        # threshold
  r_timer = { gt = 0, le = 0x63, width = 1 }
  ```

- **`audio_rms_min`** — RMS over the drained sample ring must reach
  this floor: the "music is actually playing" oracle. The ring holds
  the most recent audio, so this asserts on the state at the end of
  the run.
- **`[asserts.blocks]`** — arbitrary-length byte-range equality in any
  space. A bare hex string reads the CPU bus, and so does
  `space = "wram"` — both use **symbol or `BANK:OFFSET` keys** (a bare
  hex offset is only valid for `vram`/`cgram`/`oam`/`aram`, whose keys
  are 16-bit offsets). Failures report the first mismatching offset; the
  JSON report carries the whole block, and `--update` recaptures it (see
  [Recapturing a block](#recapturing-a-block)).
- **What is on screen: `vram:WORD` keys** — in `values` and in a
  checkpoint's `values` and `delta`, a key `"vram:7340"` reads the VRAM
  **word** at that word address (hex, as `VMADD` `$2116` takes it and as
  `--dma-trace` prints it): a tilemap entry, a row of a tile. The word is
  compared whole (`width = 1` takes its low byte). A status bar's digits
  are then asserted where the game writes them, with no frame hash to
  recapture each time the compiler moves a frame:

  ```toml
  [[checkpoint]]
  at_symbol = "matchDecide"
  hit = 100
  [checkpoint.values]
  "vram:7340" = 0x3415          # the tile and attributes of the first digit
  [checkpoint.delta]
  "vram:7341" = "changed"       # since the previous checkpoint
  ```

  A byte range of VRAM is still `[asserts.blocks]` with `space = "vram"`,
  whose offsets are in bytes (word address × 2).
- **Keys relative to a symbol** — anywhere a symbol or `BANK:OFFSET` key
  is accepted (`values`, checkpoint `values`, `blocks`), `symbol+N` and
  `symbol-N` name an address relative to it: `"results+16"` is sixteen
  bytes into `results`. Name an array element this way and it survives the
  array moving in RAM; a raw address breaks the moment the linker shifts
  anything above it.
- **A C `static` by its bare name** — `player_x = 120` resolves when the
  table holds one label spelled `player_x.<file>` (OpenSNES names a
  file-level `static` that way). Two files owning a `player_x` make the
  key ambiguous: the failure names both, and the key takes the full
  name, quoted (`"player_x.main" = 120`).

  `N` is **decimal** unless prefixed `0x` or `$`, as an offset reads in
  assembly. That differs on purpose from `BANK:OFFSET` and from the
  `--peek` count, which are hex: `+16` quietly meaning twenty-two bytes
  would be a trap nobody would suspect. `BANK:OFFSET+N` works too.

  With an explicit `offset`, the key becomes a **free label** — so two
  spaces at the same offset can share a manifest:

  ```toml
  [asserts.blocks]
  font_tiles = "7cc6ce...00"                    # symbol key, CPU bus
  "0000" = { space = "vram", hex = "7cc6ce" }   # key-as-offset form
  font = { space = "vram",  offset = "0000", hex = "7cc6ce" }  # labelled
  pal  = { space = "cgram", offset = "0000", hex = "0028ff7f" }
  ```

- **`[asserts.trace]`** — the named trace recorded at least `min`
  events: `dma`, `dsp` (S-DSP writes), `mailbox`, `sa1`, `superfx`,
  `dsp1`, `spc`. `superfx = { min = 1 }` is the "the GSU actually ran"
  liveness check.

## Recapturing a block

A block that follows something you meant to change (a table that depends
on how long the boot takes, say) has to be measured again. The text
report names the first wrong byte only:

```
FAIL blk
     blocks.row1 (vram): first mismatch at +0x0 (expected 00, got 44)
```

`luna test --update` rewrites the hex of every block that did not match
with the bytes the machine held, as it rewrites `fbhash`. The hex keeps
its own layout (the spaces and line breaks between digits stay where
they are, and the letters keep their case), and so do the comments:

```toml
# before
row1 = { space = "vram", offset = "6040", hex = "0000 0000 0000 0000" }  # 8 bytes
# after `luna test --update`
row1 = { space = "vram", offset = "6040", hex = "4420 3b20 3220 2920" }  # 8 bytes
```

Blocks that matched are not touched. As with `fbhash`, `--update` records
what the machine does, right or wrong: read the diff before committing
it.

The run that rewrites says so. A test whose only failures were the hash
or the blocks reads `UPDATED`, with one line for each thing rewritten; a
failure `--update` cannot rewrite (a value, a register, a trace count)
is still a `FAIL`:

```
$ luna test tests/ --update
rewrote 1 manifest(s), 1 block(s)
PASS boot
UPDATED blk
     updated: blocks.row1 -> 44203b2032202920 (8 byte(s))
1 passed, 1 updated, 0 failed, 0 skipped, 2 total
```

With `--report json` the report's `updated` (always present: the count,
and per test the same lines) is filled in. The exit code of an `--update` run is 0, as before.

To see the bytes without rewriting anything, `--report json` gives each
mismatched block whole, next to the `failures` sentences:

```json
"block_mismatches": [
  {
    "assert": "blocks.row1",
    "space": "vram",
    "offset": "6040",
    "expected_hex": "0000000000000000",
    "actual_hex": "44203b2032202920"
  }
]
```

## Checkpoints — before/after assertions

`[[checkpoint]]` tables measure *along* the run, in order: each leg
runs to its `at_frame` (applying that leg's `input` entries), then
evaluates its `values` and `delta` asserts. `delta` compares against
the previous checkpoint (the run start for the first one):

```toml
# "pressing RIGHT moves the player right"
rom = "../build/game.sfc"
force_mapper = "lorom"

[[checkpoint]]                 # settle: establish the baseline
at_frame = 60

[[checkpoint]]                 # press RIGHT for 3 frames
at_frame = 90
input = "62:0x0100,65:0"
[checkpoint.delta]
xloc = "increased"             # increased | decreased | changed | unchanged
yloc = "unchanged"
r_mode = { dir = "unchanged", width = 1 }
```

A `delta` entry compares a **little-endian u16** unless it says
`width = 1` — unlike `[asserts.values]`, which takes the size the `.sym`
records and, without one, reads one byte when the expected value fits in
one. A counter that is a single byte next to an
unrelated one needs the table form, as `r_mode` above.

`at_frame` values must increase; `steps` cannot be combined with
checkpoints (use `frames`, which may extend past the last checkpoint —
with checkpoints alone, the last one ends the run). The final
`[asserts]` block still evaluates at the very end.

**A checkpoint on a routine.** `at_frame` reads the machine at a frame
boundary. A game whose tick spans more than one frame is almost always
in the middle of a tick there. `at_symbol` fires when execution
*reaches a routine* instead, just before its first instruction, and
`hit` says which arrival — counted from power-on, so two checkpoints on
the same routine ask for increasing hits:

```toml
rom = "../build/game.sfc"
frames = 600                   # the horizon: where the run gives up

[[checkpoint]]
at_symbol = "tick_end"         # a label, label+N, or BANK:OFFSET
hit = 120                      # its 120th arrival (default 1)
input = "10:0x8500"            # input stays indexed by frame
[checkpoint.values]
cam_x = 384
"pl_x+4" = { le = 255 }
```

The input can follow the same clock. With `input_at = "tick_start"` at
the top of the manifest, every `input` (top level and checkpoints) is
indexed by arrivals on that routine instead of by frame — `input =
"81:0x0800"` presses at the 81st tick, and `input = "3+30:0x8000"`
30 frames after the 3rd arrival
([a press some frames after an arrival](input-scripts.md#a-script-clocked-by-the-game-not-by-the-frame)).
Checkpoints on a routine and
input on frames still depend on the speed of the code, because the tick
that receives the press does; with both on the routine, a test that
fails after a compiler change means the logic changed
([input scripts](input-scripts.md#a-script-clocked-by-the-game-not-by-the-frame)).

**The picture at an arrival.** A frame hash taken at a fixed frame
(`asserts.fbhash`) shows whichever tick the game has reached by then: a
faster compiler or a lighter library moves it, and the hash with it,
though nothing drawn changed. `fbhash` in a checkpoint follows the
routine instead:

```toml
[[checkpoint]]
at_symbol = "tick_start"
hit = 516
fbhash = "ad64152ce963c062"    # `luna test --update` records it
```

It hashes the picture of **the first frame that begins after the
arrival**: every line of it is drawn after the routine was reached,
wherever in the frame that was (in the middle of the display or in
VBlank), and the rule does not depend on it. The run goes on meanwhile:
a later checkpoint is not delayed, and `frames` must reach two frames
past the arrival or the test fails saying so. On an `at_frame`
checkpoint the key hashes the picture as it stands at that frame, what
`frames = N` and `asserts.fbhash` would give. `--update` rewrites these
hashes as it does the final one, and `--report json` lists them as
`checkpoint_fbhashes: [{checkpoint, fbhash}]`. A manifest error with
`render = false`.

The hash is as steady as the picture is a function of the game's state
at that arrival: an effect the game advances once per frame, whatever
the tick, still moves it.

**Writing a state the game does not reach.** `[[poke]]` writes values
when execution reaches a routine, just before its first instruction:

```toml
[[poke]]
at_symbol = "tick_start"
hit = 91                       # default 1
[poke.values]
ball_x = 0x140                 # the keys and widths of [asserts.values]:
ball_y = 0x30                  # two bytes when the .sym says two
```

**At an event, not at a number.** `until_if` on an `at_symbol`
checkpoint or a `[[poke]]` makes it fire at the first arrival where an
[expression](mcp.md#expressions) holds, and `hit` then counts those
arrivals. A checkpoint looks from the checkpoint before it on ("the
first goal after tick 216"), so it can follow numbered ones; a
`[[poke]]` counts from power-on. The report gives the arrival it fired
on, so a test keeps following the event when the game's logic moves it:

```toml
[[checkpoint]]
at_symbol = "tick_start"
until_if = "[score] != 0"      # the first tick after the first goal
[checkpoint.values]
ball_x = 0x80

[[poke]]
at_symbol = "tick_start"
until_if = "[player_hp] < 10"  # once the player is weak: heal
[poke.values]
player_hp = 99
```

`until_if` needs `at_symbol`. An expression that does not parse makes
the manifest invalid (exit 2). A checkpoint whose condition never held
fails with the count of arrivals where it did. In `--report json`,
`symbol_checkpoints[].arrival` is the arrival it fired on.

A checkpoint on the same arrival reads the values written. A `[[poke]]`
whose arrival the run never reaches fails the test (`poke@tick_start#91:
not reached by frame 600 …; nothing was written`): every assert after it
would read a state the manifest did not mean.

A failure names the routine, the arrival, and where it happened:
`checkpoint@tick_end#120 (frame 243, line 31) values.cam_x: …`. A
routine not reached by `frames` fails its checkpoint (`not reached by
frame 600 (reached 97 time(s))`) and its asserts are not evaluated.
`at_symbol` checkpoints need `frames`; they mix with `at_frame` ones, in
the order the run meets them. `--report json` lists where each fired, as
`symbol_checkpoints: [{at_symbol, hit, until_if?, arrival, reached, frame, line}]` — the
answer to "does this routine still start inside VBlank".

## More asserts and inputs

- **Peripheral input** — top-level or per-checkpoint `mouse =
  "frame:dx,dy,buttons"` (`;`-separated, the `--mouse` grammar; plugs a
  SNES Mouse into port 1) and `superscope = "frame:x,y,buttons"`
  (port 2). Mix freely with joypad `input`.
- **Port devices** — `port1` / `port2` take the `--port1` vocabulary
  (`pad`, `mouse`, `superscope`, `multitap`, `none`). Left unset, a port
  keeps the inference above; set, it wins, which is the only way a
  manifest can **unplug** a port — the case a "is a controller
  connected?" routine needs:

  ```toml
  port1 = "none"          # nothing in either port
  port2 = "none"
  [asserts.values]
  pad_connected = 0
  ```

  A script whose device no port carries is a manifest error (exit 2)
  rather than a silent pass: `port1 = "none"` beside a `mouse` script would
  otherwise feed the mouse input into nothing. The scripts follow their
  device, so `port2 = "mouse"` with a `mouse` script is fine.
- **Joypad 2** — `input2` beside `input`, top-level or per leg, same
  `frame:hex` grammar: the second half of a two-player probe, or the
  replay of an MCP capture's `script_p2`.

  ```toml
  [[checkpoint]]                 # P2 joins: pad 2 presses Start
  at_frame = 120
  input2 = "100:0x1000,105:0"
  [checkpoint.values]
  players = 2
  ```
- **`[asserts.dsp]`** — the S-DSP register file, by name (`FLG`, `EDL`,
  `KON`, `MVOL_L`, `V0_VOLL`…`V7_GAIN`, the per-voice read-backs
  `V0_ENVX`…`V7_ENVX` / `V0_OUTX`…`V7_OUTX`, `FIR0`…`FIR7`) or raw hex
  index (`"7D"`). The names the `--dsp-trace` CSV prints are accepted as
  they are (`V3_PL` is `V3_PITCHL`, `KOFF` is `KOF`, `MVOLL` is
  `MVOL_L`), so a register can be copied from a trace. Asserts use the
  `[asserts.values]` comparator grammar (registers are bytes). ENVX is the voice's envelope, OUTX its last
  output — the pair that answers "is this voice actually sounding?".

  The same table exists per leg, `[checkpoint.dsp]`: the register file is
  read at the instant of the checkpoint, with the same names and the same
  comparators, at an `at_frame` or at an `at_symbol` (the checkpoint's
  usual failure line, `` checkpoint@… dsp.V3_ENVX: 0x4F violates `eq 0x0` ``).

  ```toml
  # "the voice is silent by the time the stop routine has been called again"
  [[checkpoint]]
  at_symbol = "audioUpdate"      # a CPU routine of the game's audio loop
  hit = 40                       # arrivals count from power-on
  [checkpoint.dsp]
  V0_ENVX = 0
  V0_OUTX = { le = 1 }
  ```

  **How fine can the instant be?** A checkpoint is taken at an `at_frame`
  boundary (16.7 ms NTSC) or just before the first instruction of a
  routine the CPU reaches (`at_symbol`, with `hit` / `until_if`): there is
  no clock offset ("8 ms after the KOFF") in the manifest. The sub-frame
  handle that exists is the routine's own period: put the checkpoint on a
  routine the game calls at a known rate (an audio tick, a per-voice
  update) and count arrivals with `hit`, or condition the arrival with
  `until_if` (for instance on the RAM flag the KOFF routine sets). The
  granularity is then the period of that routine, and the assertion
  replays exactly. An `[[poke]]` on the same arrival writes before the
  checkpoint reads. For an offset in milliseconds,
  `luna state --dsp-events` and `luna diff --audio --window-ms` remain the
  measuring tools; the manifest cannot express it yet.
- **`[asserts.ppu]`** — the PPU registers, keyed by the field names
  `luna state --out -` prints under `ppu`: `inidisp`, `bgmode`, `tm`,
  `ts`, `tmw`, `tsw`, `w12sel`, `w34sel`, `wobjsel`, `wbglog`, `cgwsel`,
  `cgadsub`, `coldata_r/g/b`, `mosaic`, `setini`, `obsel`, `m7sel`,
  `m7a`…`m7d`, `m7x`, `m7y`, and the counts. A `.` steps into the arrays
  and tables the same JSON prints — `windows.0` is WH0,
  `bgs.1.h_scroll` BG2's scroll, `cgram.16` palette 1's colour 0. The
  vocabulary **is** the state JSON, so it cannot drift from what the
  runner can observe; values are compared with the `[asserts.values]`
  grammar and may be signed (`m7a = -256`).

  This is the handle for an example whose only frame-boundary
  observable is a register: an HDMA gradient that rewrites the backdrop
  and INIDISP per scanline, a Mode-7 matrix written straight to the
  registers with no RAM shadow, or windows programmed as raw `$2123`
  writes — where asserting the library's shadow would assert your own
  bookkeeping rather than the PPU.

  ```toml
  # "the gradient really is running with the screen on"
  [asserts.ppu]
  inidisp = 0x0F
  "bgs.0.tilemap_addr_words" = 16384

  [[checkpoint]]               # per-leg too
  at_frame = 120
  [checkpoint.ppu]
  m7a = -256
  ```

  `[checkpoint.gsu]` is the same per-leg form for the Super FX table
  below.
- **`[asserts.gsu]`** — the Super FX, keyed by the field names
  `luna state --out -` prints under `gsu`, same grammar and the same `.`
  into arrays: `running`, `pbr`, `cbr`, `scbr`, `colr`, `por`, `clsr`,
  `instructions_executed`, `r.15` for the GSU program counter, and the
  two that say who owns the cartridge, `scmr_ron` / `scmr_ran`.

  `SCMR` is given decoded as well as raw because its wire layout is
  scrambled; assert on `scmr_ron`, not on a bit of `scmr`.

  A cartridge with no GSU **fails** an `[asserts.gsu]` table rather than
  passing it vacuously — an assert that cannot fail is worse than none.

  ```toml
  # "the renderer ran, and the CPU never read the cartridge under it"
  [asserts.gsu]
  instructions_executed = { gt = 10000 }
  bus_violations = 0

  [[checkpoint]]               # per-leg: the GSU has started by frame 200
  at_frame = 200
  [checkpoint.gsu]
  instructions_executed = { gt = 0 }
  ```

  `bus_violations` counts CPU reads that got a dummy byte or open bus
  because the GSU held the bus. Vector-page fetches are counted separately
  (`bus_vector_fetches`) and are *not* faults — the busy vector is shaped
  so they land on `$0108` / `$010C` in WRAM, which is how Super FX titles
  take interrupts during a job. When a violation does appear,
  `luna state --gsu-bus-trace` names the instruction. `ms0_at_21mhz = 0`
  asserts no multiply ran with the fast multiplier at 21 MHz, a pair the
  console forbids and luna runs exactly.
- **`[asserts.footprint]`** — `vram = { nonzero_min = 5000 }`: at least
  N non-zero bytes in `wram`/`vram`/`cgram`/`oam`/`aram` — proof an
  upload happened without pinning exact bytes.
- **`[asserts.dma]`** — DMA-discipline ceilings from the trace luna
  records: `unsafe_writes = 0` (max DMA→VRAM bytes written during
  active display — the writes real hardware drops) and
  `max_vblank_bytes = 4096` (max screen-on VRAM bytes in any single
  frame's burst window). Both count only the VRAM data ports
  (`$2118`/`$2119`) — OAM/CGRAM/scroll-register (H)DMA writes never
  race the VRAM deadline and are ignored — and forced-blank bytes are
  excluded from `max_vblank_bytes`: under forced blank there is no
  VBlank deadline, which is exactly why big boot uploads use it. A
  failing `unsafe_writes` names the first offending write (frame,
  line, channel, VRAM word, source address). The counts are kept frame
  by frame as the run goes, not from a stored trace, so a run of any
  length fits.
- **`[asserts.oam]`** — decoded sprite structure, no raw-OAM golden
  needed: `visible = 1` counts on-screen sprites (the standard
  predicate `0 <= y < 224`, `-32 < x < 256`; comparator tables like
  `{ ge = 1 }` work), and `[asserts.oam.sprites.N]` (hardware OAM
  index 0-127) asserts decoded fields — `x`, `y`, `tile`, `palette`,
  `priority`, `w`, `h` with the comparator grammar, `hflip`/`vflip`
  as booleans:

  ```toml
  [asserts.oam]
  visible = 1

  [asserts.oam.sprites.0]
  x = 112
  y = 95
  tile = 16
  priority = 3
  w = 32
  h = 32
  ```

- **Battery SRAM round-trip** — `srm_out = "save.srm"` writes SRAM
  after the run; a later manifest (sorted order!) reloads it with
  `srm_in` and asserts the value persisted:

  ```toml
  # a_write.toml: play, then persist    # b_read.toml: power-cycle
  srm_out = "save.srm"                  # srm_in = "save.srm"
                                        # [asserts.values]
                                        # "70:0000" = 0x5A
  ```

  What the `.srm` holds depends on the board, as on a real cartridge: the
  SRAM of a LoROM / HiROM / S-DD1 / DSP-1 cart; the part of BW-RAM an SA-1
  header declares; the **whole GSU work RAM** of a Super FX cart whose
  header has a battery (chipset byte `$15` or `$1A`, e.g. Yoshi's Island,
  Stunt Race FX). A board without a battery (Star Fox `$13`, Doom `$14`)
  has no save: `srm_out` writes an empty file and `srm_in` is ignored.

- **`firmware = "dsp1b.rom"`** — SKIP (not fail) when the named blob is
  absent from luna's firmware folder, so a DSP-1 test stays green in CI
  where Sony firmware can't ship. Skips print `SKIP <name> (reason)`,
  count separately, and never affect the exit code.

Input scripts use exactly the `--input` grammar (`frame:mask`, `#`
comments, `@file`), so a recording exported from the GUI or captured
over MCP (`take_input_capture`) replays verbatim. Script entries
spend from the run bound: under `steps = N` the run is exactly N
instructions long, and an entry whose frame it never reaches does not
fire.

## A GitHub Actions recipe

Copy this into a homebrew repo — it builds the ROM, fetches a pinned luna
release binary (no Rust toolchain), and runs the suite. Set `LUNA_VERSION`
to the version you test against. Only the five most recent versions keep
a release with binaries, so a pin has to be moved forward from time to
time; an older version is built from its tag instead (every tag is kept —
see [Installing](install.md)):

```yaml
name: test
on: [push, pull_request]
jobs:
  luna-test:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Build the ROM
        run: make        # your wla-dx build
      - name: Install luna
        env:
          LUNA_VERSION: vX.Y.Z
        run: |
          PKG=luna_${LUNA_VERSION}_linux_x86_64
          curl -sL -o luna.zip \
            https://github.com/k0b3n4irb/luna/releases/download/${LUNA_VERSION}/${PKG}.zip
          unzip -q luna.zip && sudo install ${PKG}/luna /usr/local/bin/
      - name: Run the test suite
        run: luna test tests --report json
      - name: Upload screenshots
        if: always()
        uses: actions/upload-artifact@v4
        with:
          name: luna-artifacts
          path: tests/artifacts/
```

`--report json` appends a machine-readable summary to stdout, after the
`PASS` / `FAIL` lines, for dashboards or PR comments: the five counters
(`passed`, `failed`, `updated`, `skipped`, `total`), then one object per
test (pass/fail, failure details, measured `fbhash`, the `manifest` path,
`skipped` — the skip reason, or `null` — and `updated`,
`block_mismatches`, `symbol_checkpoints`, `checkpoint_fbhashes`, empty
when they do not apply). Each
test also carries the machine it ran on — `"power_on":
"random", "seed": 12345` (a deterministic run reports `"zero"` / `"ones"`
with `"seed": null`) — so a red `random` run is reproducible from the
report alone — and the `"region"` its manifest forced (`null` when the
cartridge header decided):

```json
{
  "passed": 0, "failed": 1, "updated": 0, "skipped": 0, "total": 1,
  "tests": [
    { "name": "boot", "manifest": "tests/boot.toml", "passed": false,
      "skipped": null, "failures": ["…"], "updated": [], "fbhash": "…",
      "block_mismatches": [], "power_on": "random", "seed": 12345,
      "region": "pal", "symbol_checkpoints": [], "checkpoint_fbhashes": [] }
  ]
}
```

## Tips

- Keep one manifest per behaviour ("boots", "menu reachable", "level 1
  completable") — `--only level1` runs a subset while iterating.
- A **black screenshot is not a failed test**: commercial-style intros
  sit in forced blank waiting for Start. Drive them with `input` (the
  same lesson as the smoke-test corpus).
- For deeper debugging of a failing test, replay the same ROM + input
  under `luna state` with traces, or over MCP with the interactive
  tools — every assert here reads the same `luna-api` state they do.
