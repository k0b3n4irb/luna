//! A `luna state` trace covers the same span with and without scripted
//! input.
//!
//! The defect (2026-12-02): `--input` is replayed up to its last event
//! before the rest of the run, and the CPU, memory and DMA traces were
//! switched on after that replay. Everything before the last press was
//! missing from them, with exit 0; a `--*-trace-from N` inside the replay
//! started at the last press instead.
//!
//! These drive the built `luna` binary on a synthetic `LoROM` image that
//! ignores the pad, so a run with input must write the same files, byte for
//! byte, as the same run without.

use std::path::{Path, PathBuf};
use std::process::Command;

fn luna_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_luna"))
}

/// A `LoROM` that, once per `VBlank`, writes `$2100` and sends two bytes to
/// VRAM by DMA. It never reads the pad.
fn vblank_rom(path: &Path) {
    #[rustfmt::skip]
    let prog = [
        0xAD, 0x12, 0x42, 0x10, 0xFB,       // $8000: wait for VBlank
        0xA9, 0x0F, 0x8D, 0x00, 0x21,       // INIDISP = $0F
        0xA9, 0x01, 0x8D, 0x00, 0x43,       // DMAP  = $01
        0xA9, 0x18, 0x8D, 0x01, 0x43,       // BBAD  = $18
        0x9C, 0x02, 0x43,                   // A1TL  = $00
        0xA9, 0x80, 0x8D, 0x03, 0x43,       // A1TH  = $80
        0x9C, 0x04, 0x43,                   // A1B   = $00
        0xA9, 0x02, 0x8D, 0x05, 0x43,       // DAS   low  = $02
        0x9C, 0x06, 0x43,                   // DAS   high = $00
        0xA9, 0x01, 0x8D, 0x0B, 0x42,       // MDMAEN bit 0
        0xAD, 0x12, 0x42, 0x30, 0xFB,       // wait for the picture
        0x4C, 0x00, 0x80,                   // JMP $8000
    ];
    let mut rom = vec![0u8; 0x1_0000];
    rom[..prog.len()].copy_from_slice(&prog);
    rom[0x7FC0..0x7FD5].copy_from_slice(b"LUNA TRACE INPUT     ".as_ref());
    rom[0x7FD5] = 0x20; // LoROM, slow
    rom[0x7FD7] = 0x07; // size code
    rom[0x7FFC] = 0x00; // reset vector -> $8000
    rom[0x7FFD] = 0x80;
    std::fs::write(path, &rom).expect("write vblank rom");
}

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("luna-trace-input-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        vblank_rom(&dir.join("game.sfc"));
        Self(dir)
    }

    /// Run `luna state` in this directory (output paths are relative to it).
    fn run(&self, extra: &[&str]) {
        let out = Command::new(luna_bin())
            .current_dir(&self.0)
            .args(["state", "game.sfc", "--force-mapper", "lorom"])
            .args(["--out", "state.json"])
            .args(extra)
            .output()
            .expect("run luna state");
        assert!(
            out.status.success(),
            "luna state {extra:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// Run `args` plus the trace options without then with `input`, and
    /// require every file in `files` to be the same. Returns them.
    fn same_with_input(&self, args: &[&str], input: &[&str], files: &[&str]) -> Vec<String> {
        self.run(args);
        let without: Vec<String> = files.iter().map(|f| self.read(f)).collect();
        for f in files {
            std::fs::remove_file(self.0.join(f)).unwrap();
        }
        let with_input: Vec<&str> = args.iter().chain(input).copied().collect();
        self.run(&with_input);
        for (f, want) in files.iter().zip(&without) {
            let got = self.read(f);
            assert!(
                got == *want,
                "{f} differs with {input:?}: {} rows / first {:?}, without: {} rows / first {:?}",
                got.lines().count(),
                got.lines().nth(1),
                want.lines().count(),
                want.lines().nth(1),
            );
        }
        without
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The `frame` column (second) of the first data row of a trace CSV.
fn first_frame(csv: &str, column: usize) -> u64 {
    let row = csv.lines().nth(1).expect("a trace row");
    row.split(',').nth(column).unwrap().parse().unwrap()
}

/// The presses end on frame 8 of a 12-frame run.
const INPUT: [&str; 2] = ["--input", "5:0x1000,8:0"];

#[test]
fn traces_from_the_start_include_the_input_replay() {
    let d = Dir::new("start");
    let files = ["mem.csv", "cpu.csv", "dma.csv"];
    for bound in [["--until-frame", "12"], ["-n", "150000"]] {
        let mut args = vec![
            "--mem-trace",
            "mem.csv",
            "--trace-writes",
            "2100",
            "--cpu-trace",
            "cpu.csv",
            "--dma-trace",
            "dma.csv",
        ];
        args.extend(bound);
        let out = d.same_with_input(&args, &INPUT, &files);
        assert_eq!(
            first_frame(&out[0], 1),
            0,
            "{bound:?}: mem trace from the start"
        );
        assert_eq!(
            first_frame(&out[2], 1),
            0,
            "{bound:?}: DMA trace from the start"
        );
    }
}

#[test]
fn a_trace_start_inside_the_input_replay_is_honoured() {
    let d = Dir::new("from");
    // Instruction 30000 is in the first few frames, before the last press.
    let args = [
        "--until-frame",
        "12",
        "--mem-trace",
        "mem.csv",
        "--mem-trace-from",
        "30000",
        "--trace-writes",
        "2100",
        "--cpu-trace",
        "cpu.csv",
        "--cpu-trace-from",
        "20000",
        "--cpu-trace-max",
        "500",
        "--dma-trace",
        "dma.csv",
        "--dma-trace-from",
        "40000",
    ];
    // Two events: one before and one after the trace starts.
    let input = ["--input", "1:0x8000,5:0x1000,8:0"];
    let out = d.same_with_input(&args, &input, &["mem.csv", "cpu.csv", "dma.csv"]);
    let frame = first_frame(&out[0], 1);
    assert!((1..5).contains(&frame), "mem trace starts at frame {frame}");
}

#[test]
fn the_other_traces_include_the_input_replay() {
    let d = Dir::new("other");
    let args = [
        "--until-frame",
        "12",
        "--trace-log",
        "log.txt",
        "--spc-trace",
        "spc.csv",
    ];
    d.same_with_input(&args, &INPUT, &["log.txt", "spc.csv"]);
}

/// `--vram-writers` replays the script along the whole run: a `-from`
/// bridge beside it must neither skip the script nor lose the writes made
/// before the trace starts.
#[test]
fn a_trace_start_beside_vram_writers_keeps_every_write() {
    let d = Dir::new("writers");
    d.run(&["--until-frame", "12", "--vram-writers", "writers.txt"]);
    let want = d.read("writers.txt");
    d.run(&[
        "--until-frame",
        "12",
        "--vram-writers",
        "writers.txt",
        "--cpu-trace",
        "cpu.csv",
        "--cpu-trace-from",
        "40000",
        "--input",
        "5:0x1000,8:0",
    ]);
    assert_eq!(d.read("writers.txt"), want);
}

/// Each trace starts where it was asked, whatever the others ask: a later
/// `--cpu-trace-from` used to restart the memory trace at its own start and
/// to switch the DMA trace on there.
#[test]
fn a_later_start_on_one_trace_leaves_the_others_alone() {
    let d = Dir::new("others-from");
    let run = ["--until-frame", "12"];
    let mem = ["--mem-trace", "mem.csv", "--trace-writes", "2100"];
    let dma = ["--dma-trace", "dma.csv"];
    d.run(&[&run[..], &mem].concat());
    let mem_alone = d.read("mem.csv");
    d.run(&[&run[..], &dma].concat());
    let dma_alone = d.read("dma.csv");
    let cpu = ["--cpu-trace", "cpu.csv", "--cpu-trace-from", "40000"];
    d.run(&[&run[..], &mem, &dma, &cpu].concat());
    assert_eq!(d.read("mem.csv"), mem_alone);
    assert_eq!(d.read("dma.csv"), dma_alone);
}
