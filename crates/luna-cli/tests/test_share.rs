//! `luna test` shares the common beginning of manifests that start from the
//! same machine and press the same buttons for a while: the report is the
//! same, byte for byte, with or without `--no-share`, whatever `--jobs`.
//!
//! The ROM is built here: `WDM` hits and VRAM DMA during the active display
//! on both sides of every cut, so a verdict that counts them from frame 0
//! (`wdm_empty`, `dma.unsafe_writes`, `nocash_contains`) depends on what
//! happened before the shared state was taken.

use std::path::{Path, PathBuf};
use std::process::Command;

fn luna_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_luna"))
}

/// A 32 KB `LoROM`: the NMI counts frames at `$10`; the main loop reacts to
/// the counter. `WDM #1` at counters 30 and 100, `WDM #3` at 50 and 140 when
/// a button is held, a VRAM DMA in the middle of the active display at 40
/// and 110, a `$21FC` byte at 20 and 120.
fn synthetic_rom() -> Vec<u8> {
    // One reaction: when the counter (`$11`) equals `n`, run `then`.
    fn at(n: u8, then: &[u8]) -> Vec<u8> {
        let mut v = vec![
            0xAD,
            0x11,
            0x00,
            0xC9,
            n,
            0xD0,
            u8::try_from(then.len()).unwrap(),
        ];
        v.extend_from_slice(then);
        v
    }
    let init: Vec<u8> = vec![
        0x78, 0x18, 0xFB, // SEI CLC XCE
        0xC2, 0x10, // REP #$10 (X 16 bit, A stays 8 bit)
        0xA2, 0xFF, 0x1F, 0x9A, // LDX #$1FFF TXS
        0x9C, 0x00, 0x42, // STZ $4200
        0xA9, 0x8F, 0x8D, 0x00, 0x21, // forced blank
        0x9C, 0x10, 0x00, 0x9C, 0x11, 0x00, // counters
        0xA9, 0x0F, 0x8D, 0x00, 0x21, // screen on
        0xA9, 0x81, 0x8D, 0x00, 0x42, // NMI + auto-read
    ];
    let main = 0x8000 + u16::try_from(init.len()).unwrap();
    let dma: Vec<u8> = vec![
        0xA2, 0x00, 0x0C, 0xCA, 0xD0, 0xFD, // wait into the active display
        0xA9, 0x80, 0x8D, 0x15, 0x21, // VMAIN
        0x9C, 0x16, 0x21, 0x9C, 0x17, 0x21, // VMADD 0
        0xA9, 0x01, 0x8D, 0x00, 0x43, // DMAP0 = 1 (two registers)
        0xA9, 0x18, 0x8D, 0x01, 0x43, // BBAD0 = $18
        0xA9, 0x00, 0x8D, 0x02, 0x43, 0xA9, 0x80, 0x8D, 0x03, 0x43, // A1T0 = $8000
        0xA9, 0x00, 0x8D, 0x04, 0x43, // A1B0 = 0
        0xA9, 0x40, 0x8D, 0x05, 0x43, 0x9C, 0x06, 0x43, // DAS0 = $40
        0xA9, 0x01, 0x8D, 0x0B, 0x42, // MDMAEN
    ];
    let held_wdm: Vec<u8> = vec![0xAD, 0x18, 0x42, 0x0D, 0x19, 0x42, 0xF0, 0x02, 0x42, 0x03];
    let tty = |b: u8| vec![0xA9, b, 0x8D, 0xFC, 0x21];

    let mut code = init;
    // The loop head: wait for the NMI counter to move, then note it.
    code.extend_from_slice(&[
        0xAD, 0x10, 0x00, 0xCD, 0x11, 0x00, 0xF0, 0xF8, 0x8D, 0x11, 0x00,
    ]);
    code.extend(at(20, &tty(b'a')));
    code.extend(at(30, &[0x42, 0x01]));
    code.extend(at(40, &dma));
    code.extend(at(50, &held_wdm));
    code.extend(at(100, &[0x42, 0x01]));
    code.extend(at(110, &dma));
    code.extend(at(120, &tty(b'b')));
    code.extend(at(140, &held_wdm));
    code.extend_from_slice(&[0x4C, main as u8, (main >> 8) as u8]);
    assert!(code.len() < 0x400, "the main code overlaps the handler");

    let mut rom = vec![0u8; 0x8000];
    rom[..code.len()].copy_from_slice(&code);
    // The NMI handler at $8400: ack, count, return.
    let nmi = [0x48, 0xAD, 0x10, 0x42, 0xEE, 0x10, 0x00, 0x68, 0x40];
    rom[0x400..0x400 + nmi.len()].copy_from_slice(&nmi);
    for off in [0x7FEA, 0x7FFA] {
        rom[off] = 0x00;
        rom[off + 1] = 0x84;
    }
    rom[0x7FFC] = 0x00;
    rom[0x7FFD] = 0x80;
    let title = b"LUNA OBSERVERS PROOF ";
    rom[0x7FC0..0x7FC0 + title.len()].copy_from_slice(title);
    rom[0x7FD5] = 0x20;
    rom[0x7FD7] = 0x07;
    let sum: u32 = rom
        .iter()
        .enumerate()
        .filter(|(i, _)| !(0x7FDC..=0x7FDF).contains(i))
        .map(|(_, &b)| u32::from(b))
        .sum();
    let checksum = (sum & 0xFFFF) as u16;
    let complement = !checksum;
    rom[0x7FDC..0x7FE0].copy_from_slice(&[
        complement as u8,
        (complement >> 8) as u8,
        checksum as u8,
        (checksum >> 8) as u8,
    ]);
    rom
}

/// The manifests: the same inputs with different tails, checkpoints and
/// asserts, and two that always run alone.
fn manifests() -> Vec<(&'static str, String)> {
    let base = "rom = \"synth.sfc\"\n";
    let pad = "40:0x8000,80:0,130:0x8000";
    vec![
        (
            "m0",
            format!(
                "{base}frames = 150\ninput = \"{pad}\"\n[asserts]\nwdm_empty = true\n\
                 [asserts.dma]\nunsafe_writes = 0\n"
            ),
        ),
        (
            "m1",
            format!(
                "{base}frames = 150\ninput = \"{pad}\"\n[asserts]\nfbhash = \"0000000000000000\"\n\
                 nocash_contains = \"ab\"\naudio_rms_min = 0.0\n[asserts.dma]\nunsafe_writes = 200\n"
            ),
        ),
        (
            "m2",
            format!(
                "{base}frames = 150\ninput = \"40:0x8000,80:0\"\n[asserts]\nwdm_empty = true\n\
                 [[checkpoint]]\nat_frame = 60\nfbhash = \"0000000000000000\"\n\
                 [[checkpoint]]\nat_frame = 100\nfbhash = \"0000000000000000\"\n"
            ),
        ),
        (
            "m3",
            format!(
                "{base}frames = 160\ninput = \"40:0x8000,80:0,130:0x4000\"\n[asserts]\n\
                 fbhash = \"0000000000000000\"\n[asserts.dma]\nunsafe_writes = 0\n\
                 max_vblank_bytes = 10\n"
            ),
        ),
        (
            "m4",
            format!(
                "{base}frames = 150\ninput = \"40:0x8000\"\n[asserts]\nnocash_contains = \"ab\"\n\
                 wdm_empty = true\n"
            ),
        ),
        (
            "m5",
            format!(
                "{base}frames = 150\n[asserts]\nwdm_empty = true\n[[checkpoint]]\nat_frame = 5\n\
                 fbhash = \"0000000000000000\"\n"
            ),
        ),
        // Alone: a second joypad, and a bound in instructions.
        (
            "m6",
            format!("{base}frames = 100\ninput2 = \"40:0x8000\"\n[asserts]\nwdm_empty = true\n"),
        ),
        (
            "m7",
            format!("{base}steps = 300000\ninput = \"{pad}\"\n[asserts]\nwdm_empty = true\n"),
        ),
    ]
}

fn setup(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("luna-share-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    std::fs::write(dir.join("synth.sfc"), synthetic_rom()).expect("rom");
    for (name, body) in manifests() {
        std::fs::write(dir.join(format!("{name}.toml")), body).expect("manifest");
    }
    dir
}

struct Run {
    stdout: String,
    stderr: String,
    code: i32,
}

fn luna_test(dir: &Path, args: &[&str]) -> Run {
    let o = Command::new(luna_bin())
        .arg("test")
        .args(args)
        .arg(dir)
        .output()
        .expect("run luna test");
    Run {
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        code: o.status.code().unwrap_or(-1),
    }
}

/// stderr without the line sharing adds.
fn stderr_without_sharing_line(r: &Run) -> String {
    r.stderr
        .lines()
        .filter(|l| !l.starts_with("prefix sharing:"))
        .fold(String::new(), |mut out, l| {
            out.push_str(l);
            out.push('\n');
            out
        })
}

/// The sharing line: `(resumed, frames)`.
fn sharing_line(r: &Run) -> Option<(u64, u64)> {
    let l = r
        .stderr
        .lines()
        .find(|l| l.starts_with("prefix sharing:"))?;
    let n: Vec<u64> = l
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|t| t.parse().ok())
        .collect();
    Some((n[0], n[1]))
}

/// The same report with and without sharing, for each `--jobs`.
fn assert_same(dir: &Path, what: &str) -> (Run, Run) {
    let mut last = None;
    for jobs in ["1", "4"] {
        let args = ["--report", "json", "--jobs", jobs];
        let alone = luna_test(dir, &[&args[..], &["--no-share"]].concat());
        let shared = luna_test(dir, &args);
        assert_eq!(alone.stdout, shared.stdout, "{what}: stdout, jobs {jobs}");
        // With several workers the lines the loader prints interleave as the
        // threads run, with or without sharing: the same lines, any order.
        let lines = |r: &Run| {
            let mut v: Vec<String> = stderr_without_sharing_line(r)
                .lines()
                .map(str::to_string)
                .collect();
            if jobs != "1" {
                v.sort();
            }
            v
        };
        assert_eq!(lines(&alone), lines(&shared), "{what}: stderr, jobs {jobs}");
        assert_eq!(alone.code, shared.code, "{what}: exit code, jobs {jobs}");
        assert!(sharing_line(&alone).is_none(), "--no-share says nothing");
        last = Some((alone, shared));
    }
    last.expect("a run")
}

#[test]
fn sharing_the_beginning_does_not_change_the_report() {
    let dir = setup("same");
    // The baseline hashes, from runs alone.
    let u = luna_test(&dir, &["--update", "--no-share"]);
    assert_eq!(u.code, 0, "{}{}", u.stdout, u.stderr);

    let (alone, shared) = assert_same(&dir, "baseline");
    // The verdicts that count from frame 0 are not vacuous: a failing
    // `wdm_empty` (4 hits, both sides of the cuts), a failing DMA ceiling
    // (128 bytes), passing ones.
    assert!(alone.stdout.contains("FAIL m0"), "{}", alone.stdout);
    assert!(
        alone.stdout.contains("wdm_empty: 4 assertion(s) fired"),
        "{}",
        alone.stdout
    );
    assert!(
        alone.stdout.contains("dma.unsafe_writes: 128"),
        "{}",
        alone.stdout
    );
    assert!(alone.stdout.contains("PASS m1"), "{}", alone.stdout);
    // And something was shared.
    let (resumed, frames) = sharing_line(&shared).expect("a sharing line");
    assert!(resumed >= 3 && frames >= 100, "{}", shared.stderr);
}

#[test]
fn a_wrong_hash_fails_the_same_in_a_leader_and_in_a_member_that_resumes() {
    let dir = setup("mutation");
    let u = luna_test(&dir, &["--update", "--no-share"]);
    assert_eq!(u.code, 0, "{}{}", u.stdout, u.stderr);
    let mut corrupted = 0;
    for (name, _) in manifests() {
        let path = dir.join(format!("{name}.toml"));
        let text = std::fs::read_to_string(&path).expect("manifest");
        let Some(at) = text.find("fbhash = \"") else {
            continue;
        };
        let start = at + "fbhash = \"".len();
        let mut bad = text.clone();
        bad.replace_range(
            start..=start,
            if &text[start..=start] == "0" {
                "1"
            } else {
                "0"
            },
        );
        std::fs::write(&path, bad).expect("corrupt");
        let (alone, _) = assert_same(&dir, &format!("{name} corrupted"));
        assert!(
            alone.stdout.contains(&format!("FAIL {name}")),
            "{}",
            alone.stdout
        );
        assert!(alone.stdout.contains("fbhash"), "{}", alone.stdout);
        std::fs::write(&path, text).expect("restore");
        corrupted += 1;
    }
    assert!(corrupted >= 4, "{corrupted}");
}

#[test]
fn a_run_without_a_shared_part_prints_no_sharing_line() {
    let dir = setup("alone");
    for (name, _) in manifests() {
        if name != "m0" && name != "m6" {
            std::fs::remove_file(dir.join(format!("{name}.toml"))).expect("remove");
        }
    }
    let r = luna_test(&dir, &[]);
    assert!(sharing_line(&r).is_none(), "{}", r.stderr);
}
