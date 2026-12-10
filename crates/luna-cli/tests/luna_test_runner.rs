//! `luna test` end-to-end (issue #181): manifests against the synthetic
//! ROM, pinning the CI exit-code contract (0 pass / 1 fail / 2 usage),
//! `--only`, `--update` golden regeneration, and `--report json`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Path to the `luna` binary under test (same profile as the test run).
fn luna_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_luna"))
}

/// The minimal spinning `LoROM` (see `input_script_budget.rs`), with an
/// optional program patched over the entry point.
fn synthetic_rom(path: &Path, prog: &[u8]) {
    let mut rom = vec![0u8; 0x1_0000];
    rom[0x0000] = 0x80; // $8000: BRA -2
    rom[0x0001] = 0xFE;
    rom[..prog.len()].copy_from_slice(prog);
    rom[0x7FC0..0x7FD5].copy_from_slice(b"LUNA TEST RUNNER     ".as_ref());
    rom[0x7FD5] = 0x20;
    rom[0x7FD7] = 0x07;
    rom[0x7FFC] = 0x00;
    rom[0x7FFD] = 0x80;
    std::fs::write(path, &rom).expect("write synthetic rom");
}

fn run(args: &[&str], cwd: &Path) -> std::process::Output {
    Command::new(luna_bin())
        .arg("test")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run luna test")
}

fn fresh_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("luna_test_runner_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn passing_manifest_exits_zero() {
    let dir = fresh_dir("pass");
    synthetic_rom(&dir.join("game.sfc"), &[]);
    std::fs::write(
        dir.join("boot.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
frames = 3

[asserts]
wdm_empty = true

[asserts.values]
"7E:0000" = 0
"#,
    )
    .unwrap();
    let out = run(&["boot.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "stdout: {stdout}");
    assert!(stdout.contains("PASS boot"));
    assert!(stdout.contains("1 passed, 0 failed, 0 skipped"));
}

#[test]
fn sdk_channels_and_failures_exit_one() {
    let dir = fresh_dir("channels");
    // Print "OK" over the nocash TTY, fire SNES_ASSERT, then spin.
    synthetic_rom(
        &dir.join("game.sfc"),
        &[
            0xA9, 0x4F, // LDA #'O'
            0x8D, 0xFC, 0x21, // STA $21FC
            0xA9, 0x4B, // LDA #'K'
            0x8D, 0xFC, 0x21, // STA $21FC
            0x42, 0x00, // WDM #$00
            0x80, 0xFE, // BRA *
        ],
    );
    // nocash_contains passes; wdm_empty fails (the WDM fired).
    std::fs::write(
        dir.join("channels.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
steps = 200

[asserts]
wdm_empty = true
nocash_contains = "OK"
"#,
    )
    .unwrap();
    let out = run(&["channels.toml", "--report", "json"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
    assert!(stdout.contains("FAIL channels"));
    assert!(stdout.contains("wdm_empty"), "the WDM assert names itself");
    assert!(
        !stdout.contains("nocash_contains:"),
        "the nocash assert passed"
    );
    // The JSON report is on stdout after the human lines.
    let json_start = stdout.find('{').expect("json report");
    let report: serde_json::Value = serde_json::from_str(&stdout[json_start..]).unwrap();
    assert_eq!(report["failed"], 1);
    assert_eq!(report["tests"][0]["passed"], false);
}

#[test]
fn malformed_manifest_exits_two() {
    let dir = fresh_dir("malformed");
    std::fs::write(dir.join("bad.toml"), "frames = 3\n").unwrap(); // no rom
    let out = run(&["bad.toml"], &dir);
    assert_eq!(out.status.code(), Some(2));

    // Both bounds is also a usage error.
    synthetic_rom(&dir.join("game.sfc"), &[]);
    std::fs::write(
        dir.join("bad2.toml"),
        "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\nsteps = 1\n",
    )
    .unwrap();
    let out = run(&["bad2.toml"], &dir);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn only_filters_manifests() {
    let dir = fresh_dir("only");
    synthetic_rom(&dir.join("game.sfc"), &[]);
    for name in ["alpha", "beta"] {
        std::fs::write(
            dir.join(format!("{name}.toml")),
            "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 2\n",
        )
        .unwrap();
    }
    let out = run(&[".", "--only", "alpha"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success());
    assert!(stdout.contains("PASS alpha"));
    assert!(!stdout.contains("beta"));
    assert!(stdout.contains("1 passed, 0 failed, 0 skipped, 1 total"));
}

#[test]
fn thresholds_blocks_traces_and_audio_asserts() {
    let dir = fresh_dir("asserts_v2");
    // $8000: INC $10 ; BRA -4 — a WRAM counter that climbs forever.
    synthetic_rom(&dir.join("game.sfc"), &[0xE6, 0x10, 0x80, 0xFC]);
    std::fs::write(
        dir.join("v2.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
frames = 3

[asserts]
audio_rms_min = 0.0            # trivially satisfiable floor (IPL is silent)

[asserts.values]
"7E:0010" = { ge = 1, width = 1 }     # the counter climbed
"7E:0011" = { le = 0 }                # neighbour untouched
"7E:0012" = { ne = 5, lt = 6 }        # multi-op comparator

[asserts.blocks]
"00:8000" = "e610 80fc"               # the program bytes, via the CPU bus
"0100" = { space = "vram", hex = "00000000" }   # VRAM powers up zeroed

[asserts.trace]
spc = { min = 1 }                     # the SPC700 IPL executed

[asserts.footprint]
wram = { nonzero_min = 1 }            # the counter made WRAM non-empty
"#,
    )
    .unwrap();
    let out = run(&["v2.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // The failing directions: threshold violated, block mismatch,
    // impossible trace count, unreachable RMS.
    std::fs::write(
        dir.join("v2_fail.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
frames = 3

[asserts]
audio_rms_min = 1.0

[asserts.values]
"7E:0010" = { le = 0, width = 1 }

[asserts.blocks]
"00:8000" = "ffffffff"

[asserts.trace]
superfx = { min = 1 }
"#,
    )
    .unwrap();
    let out = run(&["v2_fail.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
    for needle in [
        "values.7E:0010",
        "blocks.00:8000",
        "trace.superfx: 0 event(s)",
        "audio_rms_min",
    ] {
        assert!(stdout.contains(needle), "missing `{needle}` in: {stdout}");
    }

    // Vocabulary errors are usage errors (exit 2).
    std::fs::write(
        dir.join("v2_bad.toml"),
        "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\n[asserts.trace]\nwarp = { min = 1 }\n",
    )
    .unwrap();
    let out = run(&["v2_bad.toml"], &dir);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn checkpoints_track_deltas_between_legs() {
    let dir = fresh_dir("checkpoints");
    // The same climbing counter: increases between any two checkpoints.
    synthetic_rom(&dir.join("game.sfc"), &[0xE6, 0x10, 0x80, 0xFC]);
    std::fs::write(
        dir.join("delta.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"

[[checkpoint]]
at_frame = 2
[checkpoint.values]
"7E:0010" = { ge = 1, width = 1 }
[checkpoint.delta]
"7E:0010" = { dir = "increased", width = 1 }
"7E:0020" = "unchanged"

[[checkpoint]]
at_frame = 4
[checkpoint.delta]
"7E:0010" = { dir = "increased", width = 1 }
"7E:0020" = "unchanged"
"#,
    )
    .unwrap();
    let out = run(&["delta.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // The wrong direction fails, naming the checkpoint.
    std::fs::write(
        dir.join("delta_fail.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"

[[checkpoint]]
at_frame = 2
[checkpoint.delta]
"7E:0010" = { dir = "decreased", width = 1 }
"#,
    )
    .unwrap();
    let out = run(&["delta_fail.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stdout.contains("checkpoint@2 delta.7E:0010"),
        "stdout: {stdout}"
    );

    // Non-increasing checkpoints and steps+checkpoints are usage errors.
    std::fs::write(
        dir.join("delta_bad.toml"),
        "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nsteps = 100\n[[checkpoint]]\nat_frame = 2\n",
    )
    .unwrap();
    assert_eq!(run(&["delta_bad.toml"], &dir).status.code(), Some(2));
}

#[test]
fn block_labels_with_explicit_offset_share_a_manifest() {
    // Issue #210: two spaces at the same offset used to collide on the
    // TOML key; an explicit `offset` frees the key into a label.
    let dir = fresh_dir("block_labels");
    synthetic_rom(&dir.join("game.sfc"), &[0xE6, 0x10, 0x80, 0xFC]);
    std::fs::write(
        dir.join("labels.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
frames = 2

[asserts.blocks]
vram_zero  = { space = "vram",  offset = "0000", hex = "00000000" }
cgram_zero = { space = "cgram", offset = "0000", hex = "00000000" }
prog       = { space = "wram",  offset = "00:8000", hex = "e610" }
"00:8002"  = "80fc"     # the v1.15.0 key-as-location form still works
"#,
    )
    .unwrap();
    let out = run(&["labels.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // A failing labelled block names the label, not the offset.
    std::fs::write(
        dir.join("labels_fail.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
frames = 2

[asserts.blocks]
font = { space = "vram", offset = "0000", hex = "ff" }
"#,
    )
    .unwrap();
    let out = run(&["labels_fail.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1));
    assert!(stdout.contains("blocks.font"), "stdout: {stdout}");
}

#[test]
fn audio_rms_pools_the_whole_stream_not_just_the_ring() {
    // Issue #211: the APU ring holds 512 ms (16384 samples) and drops
    // NEW samples when full, so a single end-of-run drain only ever saw
    // the boot window. The runner now drains during the run — over a
    // ~2 s bound the pooled count must exceed the ring capacity.
    let dir = fresh_dir("audio_pool");
    synthetic_rom(&dir.join("game.sfc"), &[]);
    std::fs::write(
        dir.join("audio.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
frames = 120

[asserts]
audio_rms_min = 99999.0     # unreachable — we want the FAIL line's count
"#,
    )
    .unwrap();
    let out = run(&["audio.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1));
    let count: u64 = stdout
        .split("over ")
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("no sample count in: {stdout}"));
    assert!(
        count > 16384,
        "pooled {count} samples — still capped at the ring size"
    );

    // Same manifest under `steps` exercises the chunked path.
    std::fs::write(
        dir.join("audio_steps.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
steps = 2000000

[asserts]
audio_rms_min = 99999.0
"#,
    )
    .unwrap();
    let out = run(&["audio_steps.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let count: u64 = stdout
        .split("over ")
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| panic!("no sample count in: {stdout}"));
    assert!(count > 16384, "steps path pooled only {count} samples");
}

#[test]
fn final_capabilities_dsp_footprint_dma_peripherals() {
    let dir = fresh_dir("final_caps");
    // A program that immediately DMAs 16 ROM bytes to VRAM during
    // active display (scanline 0 → unsafe), then spins:
    //   $8000: LDA #$01 ; STA $4300   (mode 1: 2 regs write-twice)
    //          LDA #$18 ; STA $4301   (B-bus $2118 VMDATA)
    //          STZ $4302 ; LDA #$80 ; STA $4303 ; STZ $4304  (A1T=00:8000)
    //          LDA #$10 ; STA $4305 ; STZ $4306              (DAS=16)
    //          LDA #$01 ; STA $420B                          (fire ch0)
    //          BRA *
    synthetic_rom(
        &dir.join("dma.sfc"),
        &[
            // Screen ON first (INIDISP = $0F) — the power-on state is
            // forced blank, under which any DMA is display-safe.
            0xA9, 0x0F, 0x8D, 0x00, 0x21, // LDA #$0F, STA $2100
            0xA9, 0x01, 0x8D, 0x00, 0x43, // LDA #$01, STA $4300
            0xA9, 0x18, 0x8D, 0x01, 0x43, // LDA #$18, STA $4301
            0x9C, 0x02, 0x43, // STZ $4302
            0xA9, 0x80, 0x8D, 0x03, 0x43, // LDA #$80, STA $4303
            0x9C, 0x04, 0x43, // STZ $4304
            0xA9, 0x10, 0x8D, 0x05, 0x43, // LDA #$10, STA $4305
            0x9C, 0x06, 0x43, // STZ $4306
            0xA9, 0x01, 0x8D, 0x0B, 0x42, // LDA #$01, STA $420B
            0x80, 0xFE, // BRA *
        ],
    );
    // DSP regs + footprint + dma ceilings + a mouse/scope script leg.
    std::fs::write(
        dir.join("caps.toml"),
        r#"
rom = "dma.sfc"
force_mapper = "lorom"
frames = 3
mouse = "1:5,5,1"
superscope = "2:100,80,1"

[asserts.dsp]
FLG = { le = 0xFF }           # named register, byte range
"7D" = { ge = 0 }             # raw hex index (EDL)

[asserts.dma]
max_vblank_bytes = 4096
"#,
    )
    .unwrap();
    let out = run(&["caps.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // The failing directions: the boot DMA runs during active display,
    // so unsafe_writes = 0 must fail; an absurd footprint floor fails;
    // a wrong DSP exact fails naming the register.
    std::fs::write(
        dir.join("caps_fail.toml"),
        r#"
rom = "dma.sfc"
force_mapper = "lorom"
frames = 3

[asserts.dsp]
FLG = { eq = 0x1FF }

[asserts.footprint]
vram = { nonzero_min = 60000 }

[asserts.dma]
unsafe_writes = 0
"#,
    )
    .unwrap();
    let out = run(&["caps_fail.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
    for needle in ["dsp.FLG", "footprint.vram", "dma.unsafe_writes"] {
        assert!(stdout.contains(needle), "missing `{needle}` in: {stdout}");
    }

    // Unknown DSP register / footprint space are usage errors.
    std::fs::write(
        dir.join("caps_bad.toml"),
        "rom = \"dma.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\n[asserts.dsp]\nWARP = 1\n",
    )
    .unwrap();
    assert_eq!(run(&["caps_bad.toml"], &dir).status.code(), Some(2));
}

#[test]
fn dma_classification_matches_the_probe() {
    // Issue #217: [asserts.dma] must bucket exactly like the probes'
    // `--dma-trace` CSV parse — VRAM ports only, forced-blank bytes
    // excluded from the per-frame budget.
    let dir = fresh_dir("dma_probe");

    // 16-byte DMA ch0 ROM→(B-bus port) with the given mode/target; the
    // caller prepends any INIDISP setup.
    let dma_prog = |setup: &[u8], mode: u8, b_port: u8| {
        let mut p = setup.to_vec();
        p.extend_from_slice(&[
            0xA9, mode, 0x8D, 0x00, 0x43, // LDA #mode, STA $4300
            0xA9, b_port, 0x8D, 0x01, 0x43, // LDA #port, STA $4301
            0x9C, 0x02, 0x43, // STZ $4302
            0xA9, 0x80, 0x8D, 0x03, 0x43, // LDA #$80, STA $4303
            0x9C, 0x04, 0x43, // STZ $4304
            0xA9, 0x10, 0x8D, 0x05, 0x43, // LDA #$10, STA $4305
            0x9C, 0x06, 0x43, // STZ $4306
            0xA9, 0x01, 0x8D, 0x0B, 0x42, // LDA #$01, STA $420B
            0x80, 0xFE, // BRA *
        ]);
        p
    };

    // 1. Boot upload under power-on forced blank: no VBlank deadline,
    //    so BOTH ceilings hold at 0 (the probe's dynamic_map/tiled case).
    synthetic_rom(&dir.join("fblank.sfc"), &dma_prog(&[], 0x01, 0x18));
    std::fs::write(
        dir.join("a_fblank.toml"),
        "rom = \"fblank.sfc\"\nforce_mapper = \"lorom\"\nframes = 3\n\
         [asserts.dma]\nunsafe_writes = 0\nmax_vblank_bytes = 0\n",
    )
    .unwrap();

    // 2. Screen-on DMA to CGRAM ($2122) during active display: not a
    //    VRAM byte — invisible to both ceilings (the parallax_scroll /
    //    hdma_helpers regression: register (H)DMA is not "unsafe").
    let screen_on: &[u8] = &[0xA9, 0x0F, 0x8D, 0x00, 0x21]; // LDA #$0F, STA $2100
    synthetic_rom(&dir.join("cgram.sfc"), &dma_prog(screen_on, 0x00, 0x22));
    std::fs::write(
        dir.join("b_cgram.toml"),
        "rom = \"cgram.sfc\"\nforce_mapper = \"lorom\"\nframes = 3\n\
         [asserts.dma]\nunsafe_writes = 0\nmax_vblank_bytes = 0\n",
    )
    .unwrap();
    let out = run(&["a_fblank.toml", "b_cgram.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "stdout: {stdout}");
    assert!(stdout.contains("2 passed, 0 failed"));

    // 3. Screen-on DMA→VRAM still counts against the budget: 16 bytes
    //    with the screen on must break an 8-byte ceiling, and the
    //    unsafe report names the first offending write.
    synthetic_rom(&dir.join("vram.sfc"), &dma_prog(screen_on, 0x01, 0x18));
    std::fs::write(
        dir.join("vram.toml"),
        "rom = \"vram.sfc\"\nforce_mapper = \"lorom\"\nframes = 3\n\
         [asserts.dma]\nunsafe_writes = 0\nmax_vblank_bytes = 8\n",
    )
    .unwrap();
    let out = run(&["vram.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
    assert!(stdout.contains("dma.unsafe_writes"), "stdout: {stdout}");
    assert!(stdout.contains("first: frame"), "stdout: {stdout}");
    assert!(stdout.contains("dma.max_vblank_bytes"), "stdout: {stdout}");
}

#[test]
fn oam_asserts_decode_sprites_and_visible_count() {
    // Issue #218: [asserts.oam] — decoded sprite fields + the on-screen
    // count (the oam_struct probe's checks, e.g. simple_sprite's
    // x=112 y=95 tile=16 priority=3 32x32).
    let dir = fresh_dir("oam");
    let mut prog: Vec<u8> = vec![
        // OAMADD = 0, then park all 128 sprites off-screen: 2×256
        // writes of $F0 fill the 512-byte low table (y = 240 >= 224).
        0xA9, 0x00, 0x8D, 0x02, 0x21, // LDA #$00, STA $2102
        0x8D, 0x03, 0x21, // STA $2103
    ];
    for _ in 0..2 {
        prog.extend_from_slice(&[
            0xA2, 0x00, // LDX #$00
            0xA9, 0xF0, // loop: LDA #$F0
            0x8D, 0x04, 0x21, // STA $2104
            0xE8, // INX
            0xD0, 0xF8, // BNE loop (-8)
        ]);
    }
    prog.extend_from_slice(&[
        // Sprite 0: OAMADD = 0; x=112, y=95, tile=16,
        // attr $30 (priority 3, palette 0, no flips, tile.8=0).
        0xA9, 0x00, 0x8D, 0x02, 0x21, // LDA #$00, STA $2102
        0x8D, 0x03, 0x21, // STA $2103
        0xA9, 0x70, 0x8D, 0x04, 0x21, // LDA #112, STA $2104
        0xA9, 0x5F, 0x8D, 0x04, 0x21, // LDA #95,  STA $2104
        0xA9, 0x10, 0x8D, 0x04, 0x21, // LDA #16,  STA $2104
        0xA9, 0x30, 0x8D, 0x04, 0x21, // LDA #$30, STA $2104
        // High table (word $0100): sprite 0 x8=0, size=large; the
        // second byte keeps sprites 4-7 small at x8=0.
        0xA9, 0x00, 0x8D, 0x02, 0x21, // LDA #$00, STA $2102
        0xA9, 0x01, 0x8D, 0x03, 0x21, // LDA #$01, STA $2103
        0xA9, 0x02, 0x8D, 0x04, 0x21, // LDA #$02, STA $2104
        0xA9, 0x00, 0x8D, 0x04, 0x21, // LDA #$00, STA $2104
        // OBSEL size select 1: small 8x8 / large 32x32 → sprite 0 is 32x32.
        0xA9, 0x20, 0x8D, 0x01, 0x21, // LDA #$20, STA $2101
        0x80, 0xFE, // BRA *
    ]);
    synthetic_rom(&dir.join("oam.sfc"), &prog);
    std::fs::write(
        dir.join("oam.toml"),
        r#"
rom = "oam.sfc"
force_mapper = "lorom"
frames = 3

[asserts.oam]
visible = 1

[asserts.oam.sprites.0]
x = 112
y = 95
tile = 16
palette = 0
priority = 3
hflip = false
vflip = false
w = 32
h = 32
"#,
    )
    .unwrap();
    let out = run(&["oam.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Failing direction: wrong tile, a visible floor of 2, a flipped
    // flag — each failure names its field.
    std::fs::write(
        dir.join("oam_fail.toml"),
        r#"
rom = "oam.sfc"
force_mapper = "lorom"
frames = 3

[asserts.oam]
visible = { ge = 2 }

[asserts.oam.sprites.0]
tile = 17
hflip = true
"#,
    )
    .unwrap();
    let out = run(&["oam_fail.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "stdout: {stdout}");
    for needle in ["oam.visible", "oam.sprites.0.tile", "oam.sprites.0.hflip"] {
        assert!(stdout.contains(needle), "missing `{needle}` in: {stdout}");
    }

    // Unknown field / out-of-range index are usage errors (exit 2).
    std::fs::write(
        dir.join("oam_bad.toml"),
        "rom = \"oam.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\n[asserts.oam.sprites.0]\nwarp = 1\n",
    )
    .unwrap();
    assert_eq!(run(&["oam_bad.toml"], &dir).status.code(), Some(2));
    std::fs::write(
        dir.join("oam_idx.toml"),
        "rom = \"oam.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\n[asserts.oam.sprites.128]\nx = 0\n",
    )
    .unwrap();
    assert_eq!(run(&["oam_idx.toml"], &dir).status.code(), Some(2));
}

#[test]
fn sram_round_trip_across_two_manifests() {
    let dir = fresh_dir("sram");
    // LDA #$5A ; STA $70:0000 (long) ; BRA * — writes battery SRAM.
    let mut rom = vec![0u8; 0x1_0000];
    let prog: &[u8] = &[0xA9, 0x5A, 0x8F, 0x00, 0x00, 0x70, 0x80, 0xFE];
    rom[..prog.len()].copy_from_slice(prog);
    rom[0x7FC0..0x7FD5].copy_from_slice(b"LUNA SRAM TEST       ".as_ref());
    rom[0x7FD5] = 0x20;
    rom[0x7FD7] = 0x07;
    rom[0x7FD8] = 0x03; // 8 KB SRAM
    rom[0x7FFC] = 0x00;
    rom[0x7FFD] = 0x80;
    std::fs::write(dir.join("game.sfc"), &rom).unwrap();

    // Sorted order runs a_write before b_read (the power-cycle pattern).
    std::fs::write(
        dir.join("a_write.toml"),
        "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nsteps = 100\nsrm_out = \"save.srm\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b_read.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
steps = 1
srm_in = "save.srm"

[asserts.values]
"70:0000" = 0x5A
"#,
    )
    .unwrap();
    let out = run(&["."], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("PASS a_write") && stdout.contains("PASS b_read"));
    assert_eq!(std::fs::read(dir.join("save.srm")).unwrap()[0], 0x5A);
}

#[test]
fn firmware_gate_skips_when_blob_absent() {
    let dir = fresh_dir("fw_skip");
    synthetic_rom(&dir.join("game.sfc"), &[]);
    std::fs::write(
        dir.join("dsp1.toml"),
        "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\nfirmware = \"definitely_absent_luna_test.rom\"\n",
    )
    .unwrap();
    let out = run(&["dsp1.toml", "--report", "json"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "a skip is not a failure: {stdout}");
    assert!(stdout.contains("SKIP dsp1"), "stdout: {stdout}");
    assert!(stdout.contains("0 passed, 0 failed, 1 skipped, 1 total"));
    let json_start = stdout.find('{').unwrap();
    let report: serde_json::Value = serde_json::from_str(&stdout[json_start..]).unwrap();
    assert_eq!(report["skipped"], 1);
    assert!(report["tests"][0]["skipped"].is_string());
}

#[test]
fn update_regenerates_the_fbhash_golden() {
    let dir = fresh_dir("update");
    synthetic_rom(&dir.join("game.sfc"), &[]);
    let manifest = dir.join("golden.toml");
    std::fs::write(
        &manifest,
        r#"# golden comment survives --update
rom = "game.sfc"
force_mapper = "lorom"
frames = 3

[asserts]
fbhash = "0000000000000000"
"#,
    )
    .unwrap();

    // Wrong golden → exit 1.
    let out = run(&["golden.toml"], &dir);
    assert_eq!(out.status.code(), Some(1));

    // --update rewrites it (comments preserved) and exits 0…
    let out = run(&["golden.toml", "--update"], &dir);
    assert!(out.status.success());
    // …and says UPDATED, not FAIL: the line that failed is the one it
    // just rewrote (`OpenSNES` 2026-10-10).
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("UPDATED golden"), "{stdout}");
    assert!(stdout.contains("     updated: fbhash -> "), "{stdout}");
    assert!(!stdout.contains("FAIL"), "{stdout}");
    assert!(
        stdout.contains("0 passed, 1 updated, 0 failed, 0 skipped, 1 total"),
        "{stdout}"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("rewrote 1 manifest(s), 0 block(s)"),
        "{out:?}"
    );
    // A second --update has nothing to rewrite, and passes.
    let again = run(&["golden.toml", "--update"], &dir);
    let stdout = String::from_utf8_lossy(&again.stdout);
    assert!(stdout.contains("PASS golden"), "{stdout}");
    assert!(
        String::from_utf8_lossy(&again.stderr).contains("rewrote 0 manifest(s)"),
        "{again:?}"
    );
    let text = std::fs::read_to_string(&manifest).unwrap();
    assert!(text.contains("# golden comment survives --update"));
    assert!(!text.contains("0000000000000000"));

    // …after which a plain run passes.
    let out = run(&["golden.toml"], &dir);
    assert!(out.status.success());
}

/// `--update` rewrites the frame hash; a value assert that fails is not
/// something it can rewrite, and the test stays a FAIL with that line only.
#[test]
fn update_leaves_what_it_cannot_rewrite_as_a_failure() {
    let dir = fresh_dir("update_mixed");
    synthetic_rom(&dir.join("game.sfc"), &[]);
    std::fs::write(
        dir.join("mixed.toml"),
        r#"rom = "game.sfc"
force_mapper = "lorom"
frames = 3

[asserts]
fbhash = "0000000000000000"

[asserts.values]
"7E:0000" = 99
"#,
    )
    .unwrap();
    let out = run(&["mixed.toml", "--update"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("FAIL mixed"), "{stdout}");
    assert!(stdout.contains("values.7E:0000"), "{stdout}");
    assert!(!stdout.contains("fbhash: expected"), "{stdout}");
    assert!(stdout.contains("     updated: fbhash -> "), "{stdout}");
    assert!(
        stdout.contains("0 passed, 0 updated, 1 failed, 0 skipped, 1 total"),
        "{stdout}"
    );
}

/// `--update` recaptures a block that did not match (`OpenSNES`
/// 2026-10-08: 64 runs to remeasure a table one byte at a time). The hex
/// keeps its layout and its comment; the block that matched is untouched;
/// the JSON report carries the bytes without rewriting anything.
#[test]
fn update_recaptures_the_blocks_that_did_not_match() {
    let dir = fresh_dir("update_blocks");
    synthetic_rom(&dir.join("game.sfc"), &[]);
    let manifest = dir.join("blocks.toml");
    let text = r#"rom = "game.sfc"
force_mapper = "lorom"
frames = 3

[asserts.blocks]
"00:FFFC" = "FF FF"   # the reset vector
vector = { space = "wram", offset = "00:FFFC", hex = "0080" }
"#;
    std::fs::write(&manifest, text).unwrap();

    let out = run(&["blocks.toml", "--report", "json"], &dir);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let json: serde_json::Value =
        serde_json::from_str(&stdout[stdout.find("\n{").unwrap()..]).unwrap();
    let blocks = json["tests"][0]["block_mismatches"].as_array().unwrap();
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    assert_eq!(blocks[0]["assert"], "blocks.00:FFFC");
    assert_eq!(blocks[0]["expected_hex"], "ffff");
    assert_eq!(blocks[0]["actual_hex"], "0080");
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), text);

    let out = run(&["blocks.toml", "--update"], &dir);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("UPDATED blocks"), "{stdout}");
    assert!(
        stdout.contains("     updated: blocks.00:FFFC -> 0080 (2 byte(s))"),
        "{stdout}"
    );
    assert_eq!(
        std::fs::read_to_string(&manifest).unwrap(),
        text.replace("FF FF", "00 80")
    );
    assert!(run(&["blocks.toml"], &dir).status.success());
}

/// `power_on = "random"` (+ `seed`) fills RAM before the ROM boots, so a
/// footprint floor on WRAM that the all-zero default fails now passes,
/// and two runs with the same seed agree byte for byte (issue #224).
#[test]
fn power_on_random_manifest_fills_ram_reproducibly() {
    let dir = fresh_dir("power_on");
    // LDA #$0F ; STA $2100 (display on) ; LDA #$01 ; STA $212C (BG1 on
    // main) ; BRA -2 — Mode 0 over whatever VRAM/CGRAM hold, so a
    // garbage-RAM machine draws a garbage picture instead of black.
    synthetic_rom(
        &dir.join("game.sfc"),
        &[
            0xA9, 0x0F, 0x8D, 0x00, 0x21, 0xA9, 0x01, 0x8D, 0x2C, 0x21, 0x80, 0xFE,
        ],
    );
    let manifest = |name: &str, power: &str| {
        std::fs::write(
            dir.join(name),
            format!(
                r#"
rom = "game.sfc"
force_mapper = "lorom"
frames = 1
{power}

[asserts.footprint]
wram = {{ nonzero_min = 100000 }}
"#
            ),
        )
        .unwrap();
    };
    manifest("zero.toml", "");
    manifest("rnd.toml", "power_on = \"random\"\nseed = 7");
    let zero = run(&["zero.toml"], &dir);
    assert_eq!(
        zero.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&zero.stdout)
    );
    let rnd = run(&["rnd.toml"], &dir);
    assert!(
        rnd.status.success(),
        "{}",
        String::from_utf8_lossy(&rnd.stdout)
    );

    // Reproducible: the same seeded machine hashes the same frame twice,
    // a different seed makes a different one — proven through `--update`
    // writing the measured fbhash of a garbage-VRAM frame.
    manifest(
        "a.toml",
        "power_on = \"random\"\nseed = 7\n[asserts]\nfbhash = \"0\"",
    );
    manifest(
        "b.toml",
        "power_on = \"random\"\nseed = 8\n[asserts]\nfbhash = \"0\"",
    );
    let _ = run(&["--update", "a.toml", "b.toml"], &dir);
    let a = std::fs::read_to_string(dir.join("a.toml")).unwrap();
    let b = std::fs::read_to_string(dir.join("b.toml")).unwrap();
    let hash = |s: &str| {
        s.lines()
            .find_map(|l| l.trim().strip_prefix("fbhash = "))
            .unwrap()
            .to_string()
    };
    assert_ne!(hash(&a), "\"0\"");
    assert_ne!(hash(&a), hash(&b));
    manifest(
        "c.toml",
        "power_on = \"random\"\nseed = 7\n[asserts]\nfbhash = \"0\"",
    );
    let _ = run(&["--update", "c.toml"], &dir);
    assert_eq!(
        hash(&std::fs::read_to_string(dir.join("c.toml")).unwrap()),
        hash(&a)
    );
}

/// `region = "pal"` runs the ROM as a PAL cartridge whatever its header
/// says (the CLI's `--force-region`), `force_region` is the older spelling
/// of the same key, and the JSON report echoes it. The run is asserted on
/// `$213F`, whose bit 4 is the console's PAL flag (`$03` NTSC, `$13` PAL).
#[test]
fn region_key_forces_the_video_standard_and_is_echoed() {
    let dir = fresh_dir("region");
    synthetic_rom(&dir.join("game.sfc"), &[]);
    let manifest = |name: &str, region: &str, stat78: u8| {
        std::fs::write(
            dir.join(name),
            format!(
                "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 2\n{region}\n\
                 [asserts.ppu]\nstat78 = {stat78}\n"
            ),
        )
        .unwrap();
    };
    manifest("header.toml", "", 0x03);
    manifest("pal.toml", "region = \"pal\"", 0x13);
    manifest("ntsc.toml", "region = \"NTSC\"", 0x03);
    manifest("old_name.toml", "force_region = \"pal\"", 0x13);
    let out = run(
        &[
            "header.toml",
            "pal.toml",
            "ntsc.toml",
            "old_name.toml",
            "--report",
            "json",
        ],
        &dir,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    let json_start = stdout.find('{').expect("json report");
    let report: serde_json::Value = serde_json::from_str(&stdout[json_start..]).unwrap();
    let region = |n: &str| {
        report["tests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == n)
            .unwrap_or_else(|| panic!("{n} missing from {report}"))["region"]
            .clone()
    };
    assert!(region("header").is_null());
    assert_eq!(region("pal"), "pal");
    assert_eq!(region("ntsc"), "ntsc");
    assert_eq!(region("old_name"), "pal");

    // An unknown standard is a manifest error (exit 2), not a silent NTSC run.
    std::fs::write(
        dir.join("bad.toml"),
        "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\nregion = \"secam\"\n",
    )
    .unwrap();
    let bad = run(&["bad.toml"], &dir);
    assert_eq!(bad.status.code(), Some(2));
    // The message names the manifest key, not the CLI flag behind it.
    let err = String::from_utf8_lossy(&bad.stderr).into_owned();
    assert!(
        err.contains("unknown `region` 'secam' (ntsc, pal)"),
        "{err}"
    );
    assert!(!err.contains("--force-region"), "{err}");

    // `render = false` runs the same machine without the picture, and is
    // refused with a key that reads it.
    std::fs::write(
        dir.join("blind.toml"),
        "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 2\nrender = false\n",
    )
    .unwrap();
    let blind = run(&["blind.toml"], &dir);
    assert!(
        blind.status.success(),
        "{}",
        String::from_utf8_lossy(&blind.stdout)
    );
    std::fs::write(
        dir.join("blind_hash.toml"),
        "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 2\nrender = false\n\
         [asserts]\nfbhash = \"0000000000000000\"\n",
    )
    .unwrap();
    let blind_hash = run(&["blind_hash.toml"], &dir);
    assert_eq!(blind_hash.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&blind_hash.stderr).contains("remove `asserts.fbhash`"),
        "{}",
        String::from_utf8_lossy(&blind_hash.stderr)
    );

    // Both spellings at once: TOML reports a duplicate `region`, which the
    // author of `force_region` cannot place without the alias being named.
    std::fs::write(
        dir.join("both.toml"),
        "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\n\
         region = \"pal\"\nforce_region = \"pal\"\n",
    )
    .unwrap();
    let both = run(&["both.toml"], &dir);
    assert_eq!(both.status.code(), Some(2));
    let err = String::from_utf8_lossy(&both.stderr).into_owned();
    assert!(err.contains("duplicate field `region`"), "{err}");
    assert!(err.contains("`force_region` is the older name"), "{err}");
}

/// The JSON report echoes the `power_on` / `seed` pair each test ran with
/// (`OpenSNES` R-A), so a red `random` run is reproducible from the report
/// alone; a deterministic run reports `"zero"` and a null seed.
#[test]
fn report_json_echoes_the_power_on_pair() {
    let dir = fresh_dir("report_seed");
    synthetic_rom(&dir.join("game.sfc"), &[]);
    let manifest = |name: &str, power: &str| {
        std::fs::write(
            dir.join(name),
            format!("rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\n{power}\n"),
        )
        .unwrap();
    };
    manifest("zero.toml", "");
    manifest("seeded.toml", "power_on = \"random\"\nseed = 12345");
    manifest("default_seed.toml", "power_on = \"random\"");
    let out = run(
        &[
            "zero.toml",
            "seeded.toml",
            "default_seed.toml",
            "--report",
            "json",
        ],
        &dir,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    let json_start = stdout.find('{').expect("json report");
    let report: serde_json::Value = serde_json::from_str(&stdout[json_start..]).unwrap();
    let tests = report["tests"].as_array().unwrap();
    let by_name = |n: &str| {
        tests
            .iter()
            .find(|t| t["name"] == n)
            .unwrap_or_else(|| panic!("{n} missing from {report}"))
    };
    assert_eq!(by_name("zero")["power_on"], "zero");
    assert!(by_name("zero")["seed"].is_null());
    assert_eq!(by_name("seeded")["power_on"], "random");
    assert_eq!(by_name("seeded")["seed"], 12345);
    assert_eq!(by_name("default_seed")["power_on"], "random");
    assert_eq!(
        by_name("default_seed")["seed"],
        1,
        "random defaults to seed 1"
    );
}

/// `input2` in a manifest drives joypad 2 with the `input` grammar
/// (`OpenSNES` R-D), at the top level and per checkpoint leg.
#[test]
fn manifest_input2_drives_joypad_2() {
    let dir = fresh_dir("input2");
    // LDA #$01 ; STA $4200 (auto-joypad) ; loop: LDA $421A ; STA $10 ;
    // LDA $421B ; STA $11 ; LDA $4218 ; STA $12 ; BRA loop — the latched
    // pad-2 word is mirrored to WRAM $10/$11 and pad 1's low byte to $12.
    synthetic_rom(
        &dir.join("game.sfc"),
        &[
            0xA9, 0x01, 0x8D, 0x00, 0x42, 0xAD, 0x1A, 0x42, 0x85, 0x10, 0xAD, 0x1B, 0x42, 0x85,
            0x11, 0xAD, 0x18, 0x42, 0x85, 0x12, 0x80, 0xEF,
        ],
    );
    std::fs::write(
        dir.join("top.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
frames = 20
input = "5:0x0040"
input2 = "5:0x8000"

[asserts.blocks]
"7E:0010" = "008040"
"#,
    )
    .unwrap();
    let out = run(&["top.toml"], &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );

    std::fs::write(
        dir.join("legs.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"

[[checkpoint]]
at_frame = 12
input2 = "5:0x8000"
[checkpoint.values]
"7E:0011" = 0x80

[[checkpoint]]
at_frame = 24
input2 = "14:0"
[checkpoint.values]
"7E:0011" = 0
"#,
    )
    .unwrap();
    let out = run(&["legs.toml"], &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

/// Set the PPU registers an `[asserts.ppu]` test reads back: INIDISP,
/// BGMODE, TM, W12SEL, WH0, BG1SC and M7A (written twice, `$FFFF` = −1,
/// the field the state JSON prints signed).
fn ppu_register_rom(path: &Path) {
    synthetic_rom(
        path,
        &[
            0x78, 0x18, 0xFB, 0xE2, 0x20, // SEI ; CLC ; XCE ; SEP #$20
            0xA9, 0x0F, 0x8D, 0x00, 0x21, // INIDISP = $0F
            0xA9, 0x05, 0x8D, 0x05, 0x21, // BGMODE  = $05
            0xA9, 0x13, 0x8D, 0x2C, 0x21, // TM      = $13
            0xA9, 0x33, 0x8D, 0x23, 0x21, // W12SEL  = $33
            0xA9, 0x20, 0x8D, 0x26, 0x21, // WH0     = $20
            0xA9, 0x40, 0x8D, 0x07, 0x21, // BG1SC   = $40
            0xA9, 0xFF, 0x8D, 0x1B, 0x21, 0x8D, 0x1B, 0x21, // M7A = $FFFF
            0x80, 0xFE, // BRA *
        ],
    );
}

/// `[asserts.ppu]` (`OpenSNES` ask, 2026-09-17): the PPU registers by the
/// names the state JSON prints, with `.` indexing arrays and nested
/// tables — the handle for an example whose only frame-boundary
/// observable is a register (an HDMA gradient's `inidisp`, a Mode-7
/// matrix with no RAM shadow, raw window programming).
#[test]
fn manifest_asserts_ppu_registers_by_their_state_json_names() {
    let dir = fresh_dir("asserts_ppu");
    ppu_register_rom(&dir.join("game.sfc"));
    std::fs::write(
        dir.join("ppu.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
frames = 2

[asserts.ppu]
inidisp = 0x0F
bgmode = 5
tm = { eq = 0x13 }
w12sel = 0x33
"windows.0" = 0x20                   # WH0, the array the JSON prints
"windows.1" = 0
m7a = -1                             # signed: no 16-bit bound clamp here
"bgs.0.tilemap_addr_words" = 16384    # nested table

[[checkpoint]]
at_frame = 1
[checkpoint.ppu]
bgmode = 5
"#,
    )
    .unwrap();
    let out = run(&["ppu.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");

    // A wrong value fails, naming the field and both numbers; a leg's
    // table is labelled with its checkpoint.
    std::fs::write(
        dir.join("ppu_fail.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
frames = 2

[asserts.ppu]
bgmode = 7

[[checkpoint]]
at_frame = 1
[checkpoint.ppu]
"windows.0" = 0x21
"#,
    )
    .unwrap();
    let out = run(&["ppu_fail.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains("ppu.bgmode: 0x5 violates `eq 0x7`"),
        "{stdout}"
    );
    assert!(
        stdout.contains("checkpoint@1 ppu.windows.0: 0x20 violates `eq 0x21`"),
        "{stdout}"
    );
}

/// The `[asserts.ppu]` key errors point at the authority (`luna state`)
/// instead of guessing: an unknown field, the near-miss a `BGMODE` typo
/// makes, a container asked for as a scalar, and an out-of-range index.
#[test]
fn asserts_ppu_key_errors_name_the_state_json() {
    let dir = fresh_dir("asserts_ppu_err");
    ppu_register_rom(&dir.join("game.sfc"));
    let manifest = |name: &str, body: &str| {
        std::fs::write(
            dir.join(name),
            format!(
                "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\n[asserts.ppu]\n{body}\n"
            ),
        )
        .unwrap();
        let out = run(&[name], &dir);
        assert_eq!(
            out.status.code(),
            Some(1),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert!(
        manifest("a.toml", "BGMODE = 5").contains("did you mean `bgmode`?"),
        "a near-miss should be named"
    );
    let unknown = manifest("b.toml", "nosuch = 1");
    assert!(unknown.contains("has no field `nosuch`"), "{unknown}");
    assert!(unknown.contains("luna state --out -"), "{unknown}");
    assert!(
        manifest("c.toml", "windows = 3").contains("4-element array — index it, e.g. `windows.0`")
    );
    assert!(manifest("d.toml", "bgs = 1").contains("index it, e.g. `bgs.0`"));
    assert!(
        manifest("e.toml", "\"windows.9\" = 1").contains("index 9 is past the end"),
        "an index past the end says so"
    );
    assert!(
        manifest("f.toml", "m7a = { ge = 0, width = 2 }").contains("`width` is meaningless here"),
        "a PPU field carries the width the JSON gives it"
    );
}

/// `[asserts.dsp]` names the two per-voice READ-BACK registers, ENVX
/// (`$x8`) and OUTX (`$x9`) — "is this voice sounding?" (`OpenSNES` ask,
/// 2026-09-17). The rest of the vocabulary is unchanged.
#[test]
fn asserts_dsp_names_the_per_voice_readback_registers() {
    let dir = fresh_dir("dsp_readback");
    synthetic_rom(&dir.join("game.sfc"), &[]);
    std::fs::write(
        dir.join("dsp.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
frames = 2

[asserts.dsp]
V0_ENVX = 0          # $08 — envelope readback, silent at power-on
V7_OUTX = 0          # $79 — output readback
"08" = 0             # the raw index still works, and agrees
"#,
    )
    .unwrap();
    let out = run(&["dsp.toml"], &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );

    // An unknown per-voice register is still a usage error (exit 2),
    // and the hint now advertises a readback name.
    std::fs::write(
        dir.join("bad.toml"),
        "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\n[asserts.dsp]\nV0_NOPE = 0\n",
    )
    .unwrap();
    let out = run(&["bad.toml"], &dir);
    assert_eq!(out.status.code(), Some(2));
    // A usage error is a stderr diagnostic, not a test result.
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("unknown S-DSP register"), "{stderr}");
    assert!(stderr.contains("V0_ENVX"), "{stderr}");
}

/// A hex block with a multi-byte character is a reported manifest error,
/// like any other malformed block — not a crash. `"aéb"` is four bytes, so
/// it passed the even-length check and was then sliced inside the `é`,
/// which aborted the whole `luna test` run (exit 101) and lost the verdict
/// of every other manifest with it.
#[test]
fn non_ascii_hex_block_is_reported_not_a_panic() {
    let dir = fresh_dir("hex_non_ascii");
    synthetic_rom(&dir.join("game.sfc"), &[]);
    for (name, block) in [
        ("plain", r#""7E:0000" = "aéb""#),
        (
            "spec",
            r#"font = { space = "vram", offset = "0000", hex = "aé b" }"#,
        ),
    ] {
        std::fs::write(
            dir.join(format!("{name}.toml")),
            format!(
                "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\n\n[asserts.blocks]\n{block}\n"
            ),
        )
        .unwrap();
        let out = run(&[&format!("{name}.toml")], &dir);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!stderr.contains("panicked"), "{name}: {stderr}");
        // The exit code of every other malformed hex block (odd length, a
        // non-hex digit): the block is a failed assert of that manifest.
        assert_eq!(out.status.code(), Some(1), "{name}: {stdout}\n{stderr}");
        assert!(stdout.contains(&format!("FAIL {name}")), "{stdout}");
        assert!(stdout.contains("expected ASCII hex digits"), "{stdout}");
        assert!(stdout.contains("1 failed"), "the run finished: {stdout}");
    }

    // What the block accepted before is still accepted: whitespace anywhere
    // between the digits.
    std::fs::write(
        dir.join("spaced.toml"),
        "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 1\n\n[asserts.blocks]\n\"00:8000\" = \" 8 0\\tfe \"\n",
    )
    .unwrap();
    let out = run(&["spaced.toml"], &dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

/// `[asserts.dsp]` takes the names the `--dsp-trace` CSV prints: a pitch
/// register copied out of a trace (`V3_PL`) used to be an unknown register,
/// only the longer `V3_PITCHL` was known.
#[test]
fn dsp_asserts_take_the_trace_csv_spelling() {
    let dir = fresh_dir("dsp_csv_names");
    synthetic_rom(&dir.join("game.sfc"), &[]);
    std::fs::write(
        dir.join("dsp.toml"),
        r#"
rom = "game.sfc"
force_mapper = "lorom"
frames = 2

[asserts.dsp]
V3_PL = 0            # $32, as the CSV prints it
V3_PITCHL = 0        # the same register, the longer spelling
V3_PH = 0            # $33
"32" = 0
"#,
    )
    .unwrap();
    let out = run(&["dsp.toml"], &dir);
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `luna state --vram-writers` says which routine wrote each VRAM word,
/// and which words two routines both wrote.
#[test]
fn state_reports_who_wrote_vram_and_what_two_sources_share() {
    let dir = fresh_dir("vram_writers");
    synthetic_rom(
        &dir.join("game.sfc"),
        &[
            0xA9, 0x80, 0x8D, 0x00, 0x21, // 8000 first: forced blank
            0xA9, 0x80, 0x8D, 0x15, 0x21, // 8005 step on the high byte
            0xA9, 0x40, 0x8D, 0x16, 0x21, // 800A
            0xA9, 0x73, 0x8D, 0x17, 0x21, // 800F VMADD = $7340
            0xA9, 0x15, 0x8D, 0x18, 0x21, // 8014
            0xA9, 0x34, 0x8D, 0x19, 0x21, // 8019 word $7340
            0xA9, 0x22, 0x8D, 0x18, 0x21, // 801E
            0xA9, 0x11, 0x8D, 0x19, 0x21, // 8023 word $7341
            0xA9, 0x41, 0x8D, 0x16, 0x21, // 8028 second: VMADD = $7341
            0xA9, 0x73, 0x8D, 0x17, 0x21, // 802D
            0xA9, 0x33, 0x8D, 0x18, 0x21, // 8032
            0xA9, 0x44, 0x8D, 0x19, 0x21, // 8037 word $7341 again
            0xA9, 0x05, 0x8D, 0x21, 0x21, // 803C CGADD = 5
            0xA9, 0x1F, 0x8D, 0x22, 0x21, // 8041
            0xA9, 0x00, 0x8D, 0x22, 0x21, // 8046 colour 5
            0xA9, 0xFF, 0x8D, 0x22, 0x21, // 804B
            0xA9, 0x7F, 0x8D, 0x22, 0x21, // 8050 colour 6
            0x80, 0xFE, // 8055 BRA $8055
        ],
    );
    std::fs::write(
        dir.join("game.sym"),
        "[labels]\n00:8000 first\n00:8028 second\n",
    )
    .unwrap();
    let state = |args: &[&str]| {
        Command::new(luna_bin())
            .args(["state", "game.sfc", "--force-mapper", "lorom", "--out", "-"])
            .args(["--until-frame", "3", "--vram-writers", "writers.txt"])
            .args(args)
            .current_dir(&dir)
            .output()
            .expect("run luna state")
    };
    let out = state(&[]);
    assert!(out.status.success(), "{out:?}");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let report = &json["vram_writers"];
    let rows = report["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{report:#}");
    assert_eq!(rows[0]["source"], "first");
    assert_eq!(rows[0]["how"], "cpu");
    assert_eq!(rows[0]["first_word"], 0x7340);
    assert_eq!(rows[0]["last_word"], 0x7341);
    assert_eq!(rows[0]["bytes"], 4);
    assert_eq!(rows[1]["source"], "second");
    assert_eq!(rows[1]["first_word"], 0x7341);
    let overlaps = report["overlaps"].as_array().unwrap();
    assert_eq!(overlaps.len(), 1, "{report:#}");
    assert_eq!(overlaps[0]["first"], "first");
    assert_eq!(overlaps[0]["then"], "second");
    assert_eq!(overlaps[0]["words"], 1);
    assert_eq!(overlaps[0]["first_word"], 0x7341);
    let cgram = report["cgram_rows"].as_array().unwrap();
    assert_eq!(cgram.len(), 1, "{report:#}");
    assert_eq!(cgram[0]["source"], "second");
    assert_eq!(cgram[0]["first_entry"], 5);
    assert_eq!(cgram[0]["last_entry"], 6);
    assert_eq!(cgram[0]["bytes"], 4);
    assert_eq!(report["totals"]["vram_words"], 2);
    assert_eq!(report["totals"]["vram_bytes"], 6);
    assert_eq!(report["totals"]["cgram_entries"], 2);
    assert_eq!(report["totals"]["cgram_bytes"], 4);
    let text = std::fs::read_to_string(dir.join("writers.txt")).unwrap();
    assert!(text.contains("$7340-$7341        4  first "), "{text}");
    assert!(
        text.contains("$7341-$7341      1 word(s)  first (frame 0)  then  second (frame 0)"),
        "{text}"
    );
    assert!(text.contains("cgram: 2 colour(s)"), "{text}");
    assert!(text.contains("#05-#06"), "{text}");

    // A window that starts after the writes holds nothing.
    let out = state(&["--vram-writers-from", "2"]);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["vram_writers"]["rows"].as_array().unwrap().len(), 0);
    assert_eq!(json["vram_writers"]["from_frame"], 2);
}

/// `luna state --screenshot-frames` writes, in one run, the picture a
/// run to each frame would write.
#[test]
fn state_captures_a_range_of_frames_in_one_run() {
    let dir = fresh_dir("shot_range");
    // The backdrop colour follows a counter: no two frames look alike.
    synthetic_rom(
        &dir.join("game.sfc"),
        &[
            0xA9, 0x0F, 0x8D, 0x00, 0x21, // 8000 LDA #$0F : STA $2100  display on
            0xE6, 0x10, // 8005 INC $10
            0x9C, 0x21, 0x21, // 8007 STZ $2121
            0xA5, 0x10, 0x8D, 0x22, 0x21, // 800A LDA $10 : STA $2122
            0x9C, 0x22, 0x21, // 800F STZ $2122
            0x80, 0xF1, // 8012 BRA $8005
        ],
    );
    let state = |args: &[&str]| {
        Command::new(luna_bin())
            .args(["state", "game.sfc", "--force-mapper", "lorom", "--out", "-"])
            .args(args)
            .current_dir(&dir)
            .output()
            .expect("run luna state")
    };
    let out = state(&[
        "--until-frame",
        "9",
        "--screenshot-frames",
        "3..7/2",
        "--screenshot-frames",
        "8..9",
        "--screenshot-dir",
        "shots",
    ]);
    assert!(out.status.success(), "{out:?}");
    let mut names: Vec<String> = std::fs::read_dir(dir.join("shots"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [3, 5, 7, 8, 9].map(|f| format!("frame_{f:06}.png")),
        "{out:?}"
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("5 screenshot(s) written to shots"),
        "{out:?}"
    );
    let shot = |name: &str| std::fs::read(dir.join(name)).unwrap();
    for frame in ["5", "9"] {
        let alone = state(&["--until-frame", frame, "--screenshot", "alone.png"]);
        assert!(alone.status.success(), "{alone:?}");
        assert_eq!(
            shot(&format!("shots/frame_00000{frame}.png")),
            shot("alone.png"),
            "frame {frame}"
        );
    }
    assert_ne!(
        shot("shots/frame_000005.png"),
        shot("shots/frame_000007.png")
    );

    // A range past the end of the run, a malformed one, no directory.
    for args in [
        &[
            "--until-frame",
            "9",
            "--screenshot-frames",
            "3..12",
            "--screenshot-dir",
            "s",
        ][..],
        &[
            "--until-frame",
            "9",
            "--screenshot-frames",
            "7..3",
            "--screenshot-dir",
            "s",
        ],
        &[
            "--until-frame",
            "9",
            "--screenshot-frames",
            "3..7/0",
            "--screenshot-dir",
            "s",
        ],
        &["--until-frame", "9", "--screenshot-frames", "3..7"],
        &["--screenshot-frames", "3..7", "--screenshot-dir", "s"],
    ] {
        assert_eq!(state(args).status.code(), Some(2), "{args:?}");
    }
}

/// `luna state --peek CGRAM:COLOR:COUNT` reads the palette from a colour
/// index, low byte first, and stops at the last colour.
#[test]
fn state_peeks_the_palette_from_a_colour_index() {
    let dir = fresh_dir("cgram_peek");
    synthetic_rom(
        &dir.join("game.sfc"),
        &[
            0xA9, 0x80, 0x8D, 0x00, 0x21, // 8000 LDA #$80 : STA $2100  forced blank
            0xA9, 0x11, 0x8D, 0x21, 0x21, // 8005 LDA #$11 : STA $2121  CGADD = $11
            0xA9, 0xE0, 0x8D, 0x22, 0x21, // 800A LDA #$E0 : STA $2122
            0xA9, 0x03, 0x8D, 0x22, 0x21, // 800F LDA #$03 : STA $2122  colour $03E0
            0x80, 0xFE, // 8014 BRA $8014
        ],
    );
    let out = Command::new(luna_bin())
        .args([
            "state",
            "game.sfc",
            "--force-mapper",
            "lorom",
            "--until-frame",
            "3",
            "--peek",
            "CGRAM:10:4",
            "--peek",
            "cgram:FF:#8",
            "--peek",
            "CGRAM:100:2",
            "--out",
            "-",
        ])
        .current_dir(&dir)
        .output()
        .expect("run luna state");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let peek = &json["peeks"][0];
    assert_eq!(peek["bytes_hex"], "0000e003", "{peek}");
    assert_eq!(peek["space"], "cgram", "{peek}");
    assert_eq!(peek["addr"], 0x10, "{peek}");
    assert_eq!(json["peeks"][1]["bytes_hex"], "0000", "{json:#}");
    assert!(json["peeks"][2]["error"].is_string(), "{json:#}");
}

/// A program that writes the tilemap word `$3415` at VRAM word `$7340`,
/// then counts in `$10` for ever from `$801E`.
fn vram_word_rom(path: &Path) {
    synthetic_rom(
        path,
        &[
            0xA9, 0x80, 0x8D, 0x00, 0x21, // 8000 LDA #$80 : STA $2100  forced blank
            0xA9, 0x80, 0x8D, 0x15, 0x21, // 8005 LDA #$80 : STA $2115  step on the high byte
            0xA9, 0x40, 0x8D, 0x16, 0x21, // 800A LDA #$40 : STA $2116
            0xA9, 0x73, 0x8D, 0x17, 0x21, // 800F LDA #$73 : STA $2117  VMADD = $7340
            0xA9, 0x15, 0x8D, 0x18, 0x21, // 8014 LDA #$15 : STA $2118
            0xA9, 0x34, 0x8D, 0x19, 0x21, // 8019 LDA #$34 : STA $2119  word $3415
            0xE6, 0x10, // 801E INC $10
            0x80, 0xFC, // 8020 BRA $801E
        ],
    );
}

/// A `vram:WORD` key reads a VRAM word in a value assert and in a delta,
/// at the end of the run and at an arrival on a routine: what is on
/// screen, asserted without a frame hash.
#[test]
fn a_vram_word_is_asserted_by_its_word_address() {
    let dir = fresh_dir("vram_word");
    vram_word_rom(&dir.join("game.sfc"));
    std::fs::write(
        dir.join("hud.toml"),
        r#"rom = "game.sfc"
force_mapper = "lorom"
frames = 3

[[checkpoint]]
at_symbol = "00:801E"
hit = 2
[checkpoint.values]
"vram:7340" = 0x3415
"VRAM:$7341" = 0
[checkpoint.delta]
"vram:7340" = "changed"

[asserts.values]
"vram:7340" = { eq = 0x15, width = 1 }
"vram:0x7340" = 0x3415
"#,
    )
    .unwrap();
    let out = run(&["hud.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");

    // A wrong word fails on the whole word, although 0x16 fits in a byte.
    std::fs::write(
        dir.join("wrong.toml"),
        r#"rom = "game.sfc"
force_mapper = "lorom"
frames = 3

[asserts.values]
"vram:7340" = 0x16
"vram:8000" = 0
"#,
    )
    .unwrap();
    let out = run(&["wrong.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("values.vram:7340"), "{stdout}");
    assert!(stdout.contains("0x3415"), "{stdout}");
    assert!(stdout.contains("past the 32 K words of VRAM"), "{stdout}");
}

/// A screen whose backdrop colour changes on every turn of a loop: no
/// two frames show the same picture.
fn moving_backdrop_rom(path: &Path) {
    synthetic_rom(
        path,
        &[
            0xA9, 0x0F, 0x8D, 0x00, 0x21, // 8000 LDA #$0F : STA $2100  screen on
            0x9C, 0x21, 0x21, // 8005 STZ $2121
            0xA5, 0x10, // 8008 LDA $10
            0x8D, 0x22, 0x21, // 800A STA $2122
            0x9C, 0x22, 0x21, // 800D STZ $2122
            0xE6, 0x10, // 8010 INC $10
            0x80, 0xF1, // 8012 BRA $8005
        ],
    );
}

/// The `tests[0]` object of a `--report json` run.
fn first_test_report(args: &[&str], dir: &Path) -> serde_json::Value {
    let out = run(args, dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let json: serde_json::Value =
        serde_json::from_str(&stdout[stdout.find("\n{").unwrap()..]).unwrap();
    json["tests"][0].clone()
}

/// `fbhash` in a checkpoint on a routine is the picture of the first
/// frame that begins after the arrival, read while the run goes on;
/// `--update` records it.
#[test]
fn a_checkpoint_on_a_routine_hashes_the_first_frame_begun_after_it() {
    let dir = fresh_dir("checkpoint_fbhash");
    moving_backdrop_rom(&dir.join("game.sfc"));
    let manifest = dir.join("tick.toml");
    std::fs::write(
        &manifest,
        r#"rom = "game.sfc"
force_mapper = "lorom"
frames = 12

[[checkpoint]]
at_symbol = "00:8010"
hit = 7000
fbhash = "0000000000000000"   # at the arrival

[[checkpoint]]
at_symbol = "00:8010"
hit = 7001
[checkpoint.values]
"7E:0010" = { ne = 0x100 }
"#,
    )
    .unwrap();
    let test = first_test_report(&["tick.toml", "--report", "json"], &dir);
    // The second checkpoint, one turn of the loop later, is reached in the
    // same frame: reading the hash did not run the machine past it.
    let at = &test["symbol_checkpoints"];
    assert_eq!(at[1]["reached"], true, "{test}");
    assert_eq!(at[0]["frame"], at[1]["frame"], "{test}");
    let frame = at[0]["frame"].as_u64().unwrap();
    let hash = test["checkpoint_fbhashes"][0]["fbhash"]
        .as_str()
        .unwrap()
        .to_string();

    // The same picture as a run that ends when the frame after the
    // arrival's is complete, and not the one before it.
    let at_frame = |n: u64| {
        std::fs::write(
            dir.join("frame.toml"),
            format!("rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = {n}\n"),
        )
        .unwrap();
        first_test_report(&["frame.toml", "--report", "json"], &dir)["fbhash"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(hash, at_frame(frame + 2));
    assert_ne!(hash, at_frame(frame + 1));

    // --update records it, keeps the comment, and the test then passes.
    let out = run(&["tick.toml", "--update"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("UPDATED tick"), "{stdout}");
    assert!(stdout.contains(&format!("fbhash -> {hash}")), "{stdout}");
    let text = std::fs::read_to_string(&manifest).unwrap();
    assert!(
        text.contains(&format!("fbhash = \"{hash}\"   # at the arrival")),
        "{text}"
    );
    assert!(run(&["tick.toml"], &dir).status.success());

    // A horizon that ends before that frame is complete fails, saying so.
    std::fs::write(
        &manifest,
        text.replace("frames = 12", &format!("frames = {}", frame + 1)),
    )
    .unwrap();
    let out = run(&["tick.toml"], &dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("raise `frames`"), "{stdout}");

    // And the picture is not computed under `render = false`.
    std::fs::write(&manifest, format!("render = false\n{text}")).unwrap();
    let out = run(&["tick.toml"], &dir);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("checkpoint.fbhash"),
        "{out:?}"
    );
}

/// `luna state --peek VRAM:WORD:COUNT` reads bytes from a word address,
/// low byte first, and reports the space.
#[test]
fn state_peeks_vram_from_a_word_address() {
    let dir = fresh_dir("vram_peek");
    vram_word_rom(&dir.join("game.sfc"));
    let out = Command::new(luna_bin())
        .args([
            "state",
            "game.sfc",
            "--force-mapper",
            "lorom",
            "--until-frame",
            "3",
            "--peek",
            "VRAM:7340:4",
            "--out",
            "-",
        ])
        .current_dir(&dir)
        .output()
        .expect("run luna state");
    assert!(out.status.success(), "{out:?}");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let peek = &json["peeks"][0];
    assert_eq!(peek["bytes_hex"], "15340000", "{peek}");
    assert_eq!(peek["space"], "vram", "{peek}");
}

/// Three manifests in `dir`: `a_pass` passes, `b_fail` fails an assert (and
/// carries a stale `fbhash` for `--update`), `c_err` pokes a symbol the
/// ROM has none of: a manifest-level error.
fn error_suite(dir: &Path) {
    synthetic_rom(&dir.join("game.sfc"), &[]);
    let head = "rom = \"game.sfc\"\nforce_mapper = \"lorom\"\nframes = 3\n";
    std::fs::write(
        dir.join("a_pass.toml"),
        format!("{head}[asserts.values]\n\"7E:0000\" = 0\n"),
    )
    .unwrap();
    std::fs::write(
        dir.join("b_fail.toml"),
        format!(
            "{head}[asserts]\nfbhash = \"0000000000000000\"\n[asserts.values]\n\"7E:0000\" = 9\n"
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("c_err.toml"),
        format!("{head}[[poke]]\nat_symbol = \"00:8000\"\n[poke.values]\nNO_SUCH_SYMBOL = 1\n"),
    )
    .unwrap();
}

fn json_of(stdout: &str) -> serde_json::Value {
    let start = stdout.find('{').expect("json report");
    serde_json::from_str(&stdout[start..]).expect("valid json")
}

#[test]
fn a_manifest_error_does_not_hide_the_other_results() {
    for jobs in ["1", "4"] {
        let dir = fresh_dir(&format!("err_keeps_{jobs}"));
        error_suite(&dir);
        let out = run(&[".", "--report", "json", "--jobs", jobs], &dir);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        // 2 wins over the assert failure of b_fail.
        assert_eq!(out.status.code(), Some(2), "jobs {jobs}: {stdout}{stderr}");
        assert!(stdout.contains("PASS a_pass"), "jobs {jobs}: {stdout}");
        assert!(stdout.contains("FAIL b_fail"), "jobs {jobs}: {stdout}");
        assert!(
            stderr.contains("c_err.toml") && stderr.contains("NO_SUCH_SYMBOL"),
            "jobs {jobs}: {stderr}"
        );
        let report = json_of(&stdout);
        assert_eq!(report["passed"], 1);
        assert_eq!(report["failed"], 1);
        assert_eq!(report["errored"], 1);
        assert_eq!(report["not_run"], 0);
        assert_eq!(report["total"], 3);
        let tests = report["tests"].as_array().unwrap();
        assert_eq!(tests.len(), 2, "errors are not tests");
        let errors = report["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1);
        assert!(
            errors[0]["manifest"]
                .as_str()
                .unwrap()
                .ends_with("c_err.toml")
        );
        assert!(
            errors[0]["error"]
                .as_str()
                .unwrap()
                .contains("NO_SUCH_SYMBOL")
        );
    }
}

#[test]
fn a_serial_run_stops_at_the_error_and_says_what_it_did_not_run() {
    let dir = fresh_dir("err_serial_stop");
    error_suite(&dir);
    // Sorted: a_pass, aa_err, b_fail. The error stops the serial run.
    std::fs::copy(dir.join("c_err.toml"), dir.join("aa_err.toml")).unwrap();
    let out = run(
        &[
            "a_pass.toml",
            "aa_err.toml",
            "b_fail.toml",
            "--report",
            "json",
        ],
        &dir,
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(2), "{stdout}");
    assert!(stdout.contains("PASS a_pass"), "{stdout}");
    assert!(!stdout.contains("b_fail"), "b_fail was not run: {stdout}");
    let report = json_of(&stdout);
    assert_eq!(report["errored"], 1);
    assert_eq!(report["not_run"], 1);
    assert_eq!(report["total"], 3);
}

#[test]
fn update_rewrites_the_valid_manifests_and_never_the_errored_one() {
    let dir = fresh_dir("err_update");
    error_suite(&dir);
    let before = std::fs::read(dir.join("c_err.toml")).unwrap();
    let out = run(&[".", "--update", "--jobs", "4"], &dir);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(std::fs::read(dir.join("c_err.toml")).unwrap(), before);
    let b = std::fs::read_to_string(dir.join("b_fail.toml")).unwrap();
    assert!(
        !b.contains("0000000000000000"),
        "b_fail's hash was updated: {b}"
    );
}
