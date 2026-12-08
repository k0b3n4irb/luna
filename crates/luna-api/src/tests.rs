//! Unit tests (moved out of the parent file to keep it navigable).

use super::*;

/// Build a minimal 32 KB `LoROM` cart for tests. Has a valid reset
/// vector + cartridge-checksum so the parser accepts it.
fn demo_lorom() -> Vec<u8> {
    demo_lorom_with(&[], None)
}

/// [`demo_lorom`] with `code` placed at `$8000` and, when given, the
/// NMI vectors (native `$FFEA` + emulation `$FFFA`) pointed at `nmi`.
fn demo_lorom_with(code: &[u8], nmi: Option<u16>) -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[..code.len()].copy_from_slice(code);
    if let Some(v) = nmi {
        for off in [0x7FEA, 0x7FFA] {
            rom[off] = v as u8;
            rom[off + 1] = (v >> 8) as u8;
        }
    }
    // Reset vector at LoROM $00:FFFC = ROM offset $7FFC → $8000.
    rom[0x7FFC] = 0x00;
    rom[0x7FFD] = 0x80;
    // Title at $7FC0..$7FD4 (21 bytes ASCII, space-padded).
    let title = b"LUNA API TEST DEMO   ";
    rom[0x7FC0..0x7FC0 + title.len()].copy_from_slice(title);
    // Map mode byte at $7FD5 = $20 (LoROM, slow).
    rom[0x7FD5] = 0x20;
    // ROM size byte at $7FD7 = $07 (1 << 7 = 128 KB).
    rom[0x7FD7] = 0x07;
    // SRAM byte at $7FD8 = 0 (no SRAM).
    rom[0x7FD8] = 0x00;
    // Compute checksum + complement.
    let mut sum = 0u32;
    for (i, b) in rom.iter().enumerate() {
        if !(0x7FDC..=0x7FDF).contains(&i) {
            sum += u32::from(*b);
        }
    }
    let checksum = (sum & 0xFFFF) as u16;
    let complement = !checksum;
    rom[0x7FDC] = complement as u8;
    rom[0x7FDD] = (complement >> 8) as u8;
    rom[0x7FDE] = checksum as u8;
    rom[0x7FDF] = (checksum >> 8) as u8;
    rom
}

/// Every stepping entry point is the same loop (`run_core`): they all
/// count instructions, track the call stack, and honour the interrupt
/// flag. `run_until_pc` used to do none of the three.
#[test]
fn every_run_entry_point_gives_the_same_service_level() {
    // $8000: JSR $8010 ; $8003: BRA $8003 …… $8010: NOP NOP NOP RTS
    let mut code = vec![0x20, 0x10, 0x80, 0x80, 0xFE];
    code.resize(0x10, 0xEA);
    code.extend_from_slice(&[0xEA, 0xEA, 0xEA, 0x60]);
    let boot = |e: &mut Emulator| {
        e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
        e.enable_call_stack(true);
    };

    // run_until_pc: reaches $8012 inside the subroutine — JSR + 2 NOPs.
    let mut e = Emulator::new();
    boot(&mut e);
    let before = e.instructions_executed();
    assert!(e.run_until_pc(0x00_8012, 100).unwrap());
    assert_eq!(
        e.instructions_executed(),
        before + 3,
        "instructions are counted"
    );
    assert_eq!(e.call_stack().len(), 1, "the JSR was tracked");

    // …the same point reached by `step` reports the same bookkeeping.
    let mut s = Emulator::new();
    boot(&mut s);
    s.step(3).unwrap();
    assert_eq!(s.instructions_executed(), e.instructions_executed());
    assert_eq!(s.call_stack().len(), e.call_stack().len());
    assert_eq!(s.state().cpu.pc, e.state().cpu.pc);

    // A target never reached: the budget bounds it, and says so.
    assert!(!e.run_until_pc(0x00_9999, 50).unwrap());

    // A raised interrupt flag stops every interruptible variant at once.
    let raised = std::sync::atomic::AtomicBool::new(true);
    let mut i = Emulator::new();
    boot(&mut i);
    let before = i.instructions_executed();
    assert!(
        !i.run_until_pc_interruptible(0x00_8012, 100, &raised)
            .unwrap()
    );
    assert_eq!(
        i.step_until_frame_interruptible(1_000_000, &raised)
            .unwrap(),
        0
    );
    assert_eq!(i.step_interruptible(100, &raised).unwrap(), 0);
    assert!(
        i.run_until_break_interruptible(100, &raised)
            .unwrap()
            .interrupted
    );
    assert_eq!(i.instructions_executed(), before);
}

/// [`demo_lorom`] on a board with 8 KB of battery SRAM — a mapper whose
/// save-state blob carries a RAM the loader must size-check.
fn demo_lorom_sram() -> Vec<u8> {
    let mut rom = demo_lorom();
    rom[0x7FD8] = 0x03;
    let sum: u32 = rom
        .iter()
        .enumerate()
        .filter(|(i, _)| !(0x7FDC..=0x7FDF).contains(i))
        .map(|(_, b)| u32::from(*b))
        .sum();
    let checksum = (sum & 0xFFFF) as u16;
    rom[0x7FDC..0x7FDE].copy_from_slice(&(!checksum).to_le_bytes());
    rom[0x7FDE..0x7FE0].copy_from_slice(&checksum.to_le_bytes());
    rom
}

/// Re-wrap a good state's core with a different mapper blob.
fn state_with_mapper_blob(good: &[u8], mapper: Vec<u8>) -> Vec<u8> {
    let (mut bundle, _): (SaveStateBundle, usize) =
        bincode::serde::decode_from_slice(good, bincode::config::standard()).unwrap();
    bundle.mapper = mapper;
    bincode::serde::encode_to_vec(&bundle, bincode::config::standard()).unwrap()
}

#[test]
fn load_state_refuses_a_bad_mapper_blob_and_leaves_the_machine_untouched() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_sram()).unwrap();
    e.step(2_000).unwrap();
    e.load_sram(&[0xA5; 64]).unwrap();
    let good = e.save_state().unwrap();
    e.step(2_000).unwrap();
    let before = e.save_state().unwrap();

    let cfg = bincode::config::standard();
    let cases = [
        ("undecodable", vec![0xFF; 7]),
        (
            "SRAM too short",
            bincode::serde::encode_to_vec(vec![0u8; 16], cfg).unwrap(),
        ),
        (
            "SRAM empty",
            bincode::serde::encode_to_vec(Vec::<u8>::new(), cfg).unwrap(),
        ),
    ];
    for (what, blob) in cases {
        let forged = state_with_mapper_blob(&good, blob);
        match e.load_state(&forged) {
            Err(ApiError::SaveState(msg)) => assert!(msg.contains("mapper"), "{what}: {msg}"),
            other => panic!("{what}: expected a SaveState error, got {other:?}"),
        }
        // Refused ⇒ nothing moved: not the core, not the mapper.
        assert_eq!(
            e.save_state().unwrap(),
            before,
            "{what}: machine was modified"
        );
        // …and the SRAM keeps its size and contents.
        assert_eq!(e.sram().len(), 8 * 1024, "{what}");
        assert_eq!(e.sram()[..64], [0xA5; 64], "{what}");
    }
    // The genuine state still loads.
    e.load_state(&good).unwrap();
}

/// `run_until_gsu` watches the GO/STOP *transition*, not the level, and
/// refuses a cartridge that has no Super FX rather than reporting a miss.
#[test]
fn run_until_gsu_needs_a_super_fx_and_watches_the_edge() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    // A plain LoROM has no GSU: a silent `false` would read as "the job
    // never finished", sending the caller after the wrong thing.
    match e.run_until_gsu(false, 1000) {
        Err(ApiError::BadArg(m)) => assert!(m.contains("no Super FX"), "{m}"),
        other => panic!("expected a BadArg, got {other:?}"),
    }
}

/// The stack watermark is the deepest `S` a run actually reached, not the
/// value it started at — and it ignores emulation mode, where the hardware
/// pins `S` to page 1 and the figure would say nothing about the program.
#[test]
fn the_stack_watermark_is_the_deepest_native_reach() {
    // CLC, XCE            → native
    // LDX #$1FFF, TXS     → stack at $1FFF
    // PHA, PHA, PHA       → three bytes deep (A is 16-bit? no: M defaults
    //                        to 8-bit after reset, so one byte each)
    // BRA -2              → park
    let code = [
        0x18, 0xFB, // CLC, XCE       → native, S still $01FF from reset
        0xC2, 0x10, // REP #$10       → 16-bit X (A stays 8-bit, so PHA is 1 byte)
        0xA2, 0xFF, 0x1F, // LDX #$1FFF
        0x9A, // TXS            → the real stack
        0x48, 0x48, 0x48, // PHA PHA PHA
        0x80, 0xFE, // BRA -2
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();

    // Nothing has run: no native instruction, so nothing to report.
    assert!(e.stack_low().is_none());

    // CLC, XCE, REP, LDX, TXS: native for four of them, and S was $01FF
    // for three — but nothing pushed, so there is still nothing to report.
    // This is the case that makes the figure usable: an inherited $01FF
    // would otherwise sit below every floor worth checking, for ever.
    e.step(5).unwrap();
    assert!(
        e.stack_low().is_none(),
        "S was $01FF in native mode, but no instruction pushed"
    );

    // Each PHA takes it one byte lower.
    e.step(3).unwrap();
    let low = e.stack_low().expect("three pushes happened");
    assert_eq!(low.sp, 0x1FFC, "three pushes from $1FFF");
    assert_eq!(
        low.pc, 0x00_800A,
        "the third PHA is the instruction that got there"
    );

    // The mark is a low-WATER mark: pulling back up does not raise it.
    let before = e.stack_low().unwrap().sp;
    e.step(1).unwrap(); // BRA, no stack traffic
    assert_eq!(e.stack_low().unwrap().sp, before);

    // A reset starts a new measurement.
    e.reset().unwrap();
    assert!(e.stack_low().is_none());
}

/// A firmware dump cannot be re-downloaded, so installing one must never
/// be able to destroy a working install. The source is vetted before the
/// destination is touched at all.
#[test]
fn install_firmware_vets_the_source_before_touching_anything() {
    let dir = std::env::temp_dir().join(format!("luna_fw_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    // An existing-but-empty file: exactly the case that replaced a valid
    // 8 KB dump with 0 bytes and reported success.
    let empty = dir.join("empty.rom");
    std::fs::write(&empty, b"").unwrap();
    let err = Emulator::install_firmware(&empty, "dsp1b.rom").unwrap_err();
    assert!(matches!(err, ApiError::Firmware(_)), "{err:?}");
    assert!(err.to_string().contains("8192"), "{err}");

    // Truncated, and absent, are refused the same way.
    let short = dir.join("short.rom");
    std::fs::write(&short, vec![0u8; 4096]).unwrap();
    assert!(matches!(
        Emulator::install_firmware(&short, "dsp1b.rom"),
        Err(ApiError::Firmware(_))
    ));
    assert!(matches!(
        Emulator::install_firmware(&dir.join("absent.rom"), "dsp1b.rom"),
        Err(ApiError::Firmware(_))
    ));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn firmware_size_is_known_only_for_names_luna_recognises() {
    assert_eq!(Emulator::expected_firmware_len("dsp1b.rom"), Some(8192));
    assert_eq!(Emulator::expected_firmware_len("dsp1.rom"), Some(8192));
    // An unknown name carries no expectation, so it is not silently
    // rejected — only names luna knows the shape of are enforced.
    assert_eq!(Emulator::expected_firmware_len("st010.rom"), None);
}

/// `(core, mapper)` blob lengths of the state `e` saves right now.
fn state_shape(e: &Emulator) -> (usize, usize) {
    let (bundle, _): (SaveStateBundle, usize) =
        bincode::serde::decode_from_slice(&e.save_state().unwrap(), bincode::config::standard())
            .unwrap();
    (bundle.core.len(), bundle.mapper.len())
}

/// A blank cart of `size` bytes for a board forced by kind, with 2 KB of
/// cartridge RAM declared at header offset `ram_size_at`: all the shape
/// pin needs is the mapper, at power-on.
fn blank_cart(size: usize, ram_size_at: usize) -> Vec<u8> {
    let mut rom = vec![0u8; size];
    rom[0x7FFD] = 0x80;
    rom[ram_size_at] = 0x01;
    rom
}

/// The serialized shape of the machine is part of the save-state
/// format. bincode is positional: adding, removing or reordering a
/// serialized field silently mis-decodes every older state, and
/// `#[serde(default)]` does NOT help. If this test fails you changed
/// that shape — bump [`SAVE_STATE_VERSION`] (documenting why), then
/// update the lengths below. (The lengths are of a freshly built
/// machine; a changed power-on *value* can move them too, through the
/// varint encoding — then only the lengths need updating.)
///
/// One row per mapper that encodes its own blob: the core is shared, but
/// a field added to or dropped from a coprocessor moves only that
/// coprocessor's blob, which a `LoROM` machine alone never shows.
#[test]
fn save_state_shape_is_pinned_to_the_version() {
    use luna_core::MapperKind::{Sa1, Sdd1, SuperFx};
    let machine = |rom: Vec<u8>, forced: Option<luna_core::MapperKind>| {
        let mut e = Emulator::new();
        match forced {
            Some(kind) => e.load_rom_bytes_forced(rom, kind),
            None => e.load_rom_bytes(rom),
        }
        .unwrap();
        state_shape(&e)
    };
    let shapes = [
        ("LoROM", machine(demo_lorom_sram(), None)),
        ("SA-1", machine(blank_cart(0x8000, 0x7FD8), Some(Sa1))),
        (
            "Super FX",
            machine(blank_cart(0x8000, 0x7FBD), Some(SuperFx)),
        ),
        ("S-DD1", machine(blank_cart(0x1_0000, 0xFFD8), Some(Sdd1))),
        ("DSP-1", machine(demo_dsp1(), None)),
    ];
    assert_eq!(
        (SAVE_STATE_VERSION, shapes),
        (
            12,
            [
                ("LoROM", (447_758, 8_195)),
                ("SA-1", (447_758, 4_723)),
                ("Super FX", (447_758, 2_671)),
                ("S-DD1", (447_758, 2_171)),
                ("DSP-1", (447_758, 2_129)),
            ]
        ),
        "serialized machine shape changed — see this test's doc comment"
    );
}

#[test]
fn mclk_buckets_partition_total_and_wai_is_idle() {
    // SEI ; LDA #$80 ; STA $4200 (NMI on) ; loop: WAI ; BRA loop ;
    // nmi: RTI — the canonical "wait for VBlank" idle ROM.
    let code = [0x78, 0xA9, 0x80, 0x8D, 0x00, 0x42, 0xCB, 0x80, 0xFD, 0x40];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, Some(0x8009)))
        .unwrap();
    for _ in 0..3 {
        e.step_until_frame(1_000_000).unwrap();
    }
    let st = e.state();
    let s = &st.stats;
    // Exact partition of the master clock, cumulative and per frame.
    assert_eq!(s.mclk.total, s.total_mclk, "{:?}", s.mclk);
    assert_eq!(
        s.mclk.cpu_active
            + s.mclk.cpu_wai
            + s.mclk.cpu_stp
            + s.mclk.dma
            + s.mclk.hdma
            + s.mclk.refresh,
        s.mclk.total
    );
    // An idle ROM: WAI dominates, the CPU did very little, no DMA/HDMA.
    assert!(s.mclk.cpu_wai > s.mclk.cpu_active * 10, "{:?}", s.mclk);
    assert_eq!(s.mclk.dma, 0);
    assert_eq!(s.mclk.hdma, 0);
    assert_eq!(s.mclk.cpu_stp, 0);
    // DRAM refresh: 40 mclk once per scanline, every line of every frame.
    let lines = st.scheduler.frame_count * 262 + u64::from(st.scheduler.ppu_line);
    assert!(
        (s.mclk.refresh / 40).abs_diff(lines) <= 1,
        "refresh {} lines {lines}",
        s.mclk.refresh
    );
    // The last frame's buckets add up to one NTSC frame, give or take
    // the bus access the boundary fell inside.
    let frame = 262 * 1364;
    assert!(
        s.last_frame.total.abs_diff(frame) <= 48,
        "last_frame {:?}",
        s.last_frame
    );
    assert!(
        s.last_frame.cpu_wai * 10 > s.last_frame.total * 9,
        "{:?}",
        s.last_frame
    );
    // Parked WAI ticks are steps but not instructions.
    assert!(s.instructions_active < s.instructions_executed / 10);
    assert!(s.instructions_active >= 4);
}

#[test]
fn mclk_dma_burst_lands_in_the_dma_bucket() {
    // Fixed-source DMA of $1000 bytes from $00:8000 to $2118 (VRAM):
    // LDA #$01 ; STA $4300 (mode 1, A→B) ; LDA #$18 ; STA $4301 ;
    // LDX #$8000 ; STX $4302 ; LDA #$00 ; STA $4304 ;
    // LDX #$1000 ; STX $4305 ; LDA #$01 ; STA $420B ; STP
    let code = [
        0x18, 0xFB, 0xC2, 0x10, // CLC ; XCE (native) ; REP #$10 (16-bit X)
        0xA9, 0x01, 0x8D, 0x00, 0x43, 0xA9, 0x18, 0x8D, 0x01, 0x43, 0xA2, 0x00, 0x80, 0x8E, 0x02,
        0x43, 0xA9, 0x00, 0x8D, 0x04, 0x43, 0xA2, 0x00, 0x10, 0x8E, 0x05, 0x43, 0xA9, 0x01, 0x8D,
        0x0B, 0x42, 0xDB,
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.step(200).unwrap();
    let s = e.state().stats;
    assert_eq!(s.mclk.total, s.total_mclk);
    // 8 mclk per byte, plus the burst's fixed overhead.
    assert!(s.mclk.dma >= 0x1000 * 8, "{:?}", s.mclk);
    assert!(s.mclk.dma < 0x1000 * 8 + 200, "{:?}", s.mclk);
    // A CPU halted by STP charges no clocks at all (`Cpu::step` returns
    // before any bus access), so its bucket stays empty; the parked
    // steps are still idle steps.
    assert_eq!(s.mclk.cpu_stp, 0);
}

#[test]
fn power_on_state_applies_on_load_and_is_reproducible() {
    let mut e = Emulator::new();
    assert_eq!(e.power_on(), PowerOnState::Zero);
    e.load_rom_bytes(demo_lorom()).unwrap();
    assert!(
        e.peek_memory(0x7E, 0x1000, 64)
            .unwrap()
            .iter()
            .all(|&b| b == 0)
    );

    e.set_power_on(PowerOnState::Random { seed: 0x00C0_FFEE });
    e.load_rom_bytes(demo_lorom()).unwrap();
    let wram_a = e.peek_memory(0x7E, 0x1000, 64).unwrap();
    let aram_a = e.peek_aram(0x2000, 64).unwrap();
    let vram_a = e.peek_vram(0x4000, 64).unwrap();
    assert!(wram_a.iter().any(|&b| b != 0));
    assert!(aram_a.iter().any(|&b| b != 0));
    assert!(vram_a.iter().any(|&b| b != 0));
    // Same seed, same machine.
    e.load_rom_bytes(demo_lorom()).unwrap();
    assert_eq!(e.peek_memory(0x7E, 0x1000, 64).unwrap(), wram_a);
    assert_eq!(e.peek_aram(0x2000, 64).unwrap(), aram_a);
    assert_eq!(e.peek_vram(0x4000, 64).unwrap(), vram_a);
    // Different seed, different machine.
    e.set_power_on(PowerOnState::Random { seed: 0x00C0_FFEF });
    e.load_rom_bytes(demo_lorom()).unwrap();
    assert_ne!(e.peek_memory(0x7E, 0x1000, 64).unwrap(), wram_a);
    // Ones.
    e.set_power_on(PowerOnState::Ones);
    e.load_rom_bytes(demo_lorom()).unwrap();
    assert!(
        e.peek_memory(0x7E, 0x1000, 64)
            .unwrap()
            .iter()
            .all(|&b| b == 0xFF)
    );
    // CGRAM stays 15-bit.
    assert!(e.peek_cgram().unwrap().iter().all(|&w| w & 0x8000 == 0));
}

#[test]
fn a_super_multitap_serves_players_2_to_5() {
    // The multitap protocol as a game drives it: auto-read with iobit
    // high gives pads A/B on port 2's d0/d1 ($421A / $421E), then iobit
    // low and 16 manual $4017 reads give pads C/D on d0/d1.
    let code = [
        0xA9, 0x01, 0x8D, 0x00, 0x42, // LDA #$01 : STA $4200 (auto-read)
        0xAD, 0x12, 0x42, 0x10, 0xFB, // wait: LDA $4212 : BPL wait (vblank)
        // The auto-read starts a few dots after VBlank does (H130-H384):
        // wait for busy to rise, then to fall.
        0xAD, 0x12, 0x42, 0x4A, 0x90, 0xFA, // rise: LDA $4212 : LSR : BCC
        0xAD, 0x12, 0x42, 0x29, 0x01, 0xD0, 0xF9, // busy: AND #1 : BNE
        0xAD, 0x1A, 0x42, 0x8D, 0x00, 0x00, // JOY2L -> $00
        0xAD, 0x1B, 0x42, 0x8D, 0x01, 0x00, // JOY2H -> $01
        0xAD, 0x1E, 0x42, 0x8D, 0x02, 0x00, // JOY4L -> $02
        0xAD, 0x1F, 0x42, 0x8D, 0x03, 0x00, // JOY4H -> $03
        0xA9, 0x00, 0x8D, 0x01, 0x42, // LDA #0 : STA $4201 (iobit low)
        0xA2, 0x10, // LDX #16
        0xAD, 0x17, 0x40, 0x9D, 0x0F, 0x00, 0xCA, 0xD0, 0xF7, // LDA $4017 : STA $0F,X
        0x80, 0xFE, // BRA *
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.set_port_device(1, PortDevice::Multitap).unwrap();
    for (port, mask) in [(1, 0x8000), (2, 0x4000), (3, 0x2000), (4, 0x1000)] {
        e.set_joypad(port, mask).unwrap(); // B, Y, Select, Start
    }
    e.step(200_000).unwrap();
    let auto = e.peek_memory(0x7E, 0x0000, 4).unwrap();
    assert_eq!(auto, [0x00, 0x80, 0x00, 0x40], "player 2 = B, player 3 = Y");
    let raw: Vec<u8> = e
        .peek_memory(0x7E, 0x0010, 16)
        .unwrap()
        .into_iter()
        .rev()
        .collect();
    // Only bits 0-1 are the controller; $4017's bits 2-4 are tied high and
    // the rest is open bus (ares `cpu/io.cpp:19-22`, Mesen2 `|= 0x1C`).
    assert!(
        raw.iter().all(|b| b & 0x1C == 0x1C),
        "$4017 bits 2-4 read high on every clock: {raw:02X?}"
    );
    let manual: Vec<u8> = raw.iter().map(|b| b & 0x03).collect();
    assert_eq!(
        manual[..5],
        [0, 0, 1, 2, 0],
        "player 4 Select on d0 at bit 2, player 5 Start on d1 at bit 3"
    );
    assert_eq!(luna_api_parse("multitap"), Ok(PortDevice::Multitap));
}

fn luna_api_parse(s: &str) -> Result<PortDevice, String> {
    super::parse_port_device(s)
}

#[test]
fn a_dma_to_the_apu_ports_reaches_the_spc700() {
    // $2140-$2143 are on the B-bus: a DMA reaches them like the CPU
    // does (ares routes both through `bus.write(0x2100 | addr)`). The
    // DMA path used to drop them. Mode 4 = 4 registers B, B+1, B+2, B+3.
    let code = [
        0xA9, 0x40, 0x8D, 0x01, 0x43, // LDA #$40 : STA $4301 (BBAD $2140)
        0xA9, 0x00, 0x8D, 0x02, 0x43, // LDA #$00 : STA $4302
        0xA9, 0x20, 0x8D, 0x03, 0x43, // LDA #$20 : STA $4303
        0xA9, 0x7E, 0x8D, 0x04, 0x43, // LDA #$7E : STA $4304 ($7E:2000)
        0xA9, 0x04, 0x8D, 0x05, 0x43, // LDA #$04 : STA $4305 (4 bytes)
        0xA9, 0x00, 0x8D, 0x06, 0x43, // LDA #$00 : STA $4306
        0xA9, 0x04, 0x8D, 0x00, 0x43, // LDA #$04 : STA $4300 (mode 4)
        0xA9, 0x01, 0x8D, 0x0B, 0x42, // LDA #$01 : STA $420B
        0x80, 0xFE, // BRA * (keep the SPC clocked)
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.poke_memory(0x7E, 0x2000, &[0x11, 0x22, 0x33, 0x44])
        .unwrap();
    e.step(200).unwrap();
    assert_eq!(e.state().apu.to_spc_ports, [0x11, 0x22, 0x33, 0x44]);
}

#[test]
fn run_until_mem_write_fires_on_a_dma_write_and_the_trace_says_dma() {
    // Channel 0: 4 bytes from $7E:2000 to $2122, triggered by $420B —
    // no CPU instruction ever writes $2122 (issue #226). Both DAS bytes
    // are written, as a real game must: the channel registers power up
    // at $FF (issue #224's second lot), so leaving $4306 alone would
    // ask for $FF04 bytes.
    let code = [
        0xA9, 0x22, 0x8D, 0x01, 0x43, // LDA #$22 : STA $4301
        0xA9, 0x00, 0x8D, 0x02, 0x43, // LDA #$00 : STA $4302
        0xA9, 0x20, 0x8D, 0x03, 0x43, // LDA #$20 : STA $4303
        0xA9, 0x7E, 0x8D, 0x04, 0x43, // LDA #$7E : STA $4304
        0xA9, 0x04, 0x8D, 0x05, 0x43, // LDA #$04 : STA $4305 (DAS low)
        0xA9, 0x00, 0x8D, 0x06, 0x43, // LDA #$00 : STA $4306 (DAS high)
        0xA9, 0x00, 0x8D, 0x00, 0x43, // LDA #$00 : STA $4300
        0xA9, 0x01, 0x8D, 0x0B, 0x42, // LDA #$01 : STA $420B
        0xDB, // STP
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.enable_mem_trace_filtered(
        100,
        MemTraceFilter {
            only_offsets: Some(vec![0x2122]),
            writes_only: true,
            ..MemTraceFilter::default()
        },
    )
    .unwrap();
    let hit = e.run_until_mem_write(0x00_2122, 1000).unwrap();
    assert!(hit.is_some(), "the DMA write must trip the watchpoint");
    e.step(100).ok();
    let ev = e.take_mem_trace_log().unwrap();
    assert_eq!(ev.len(), 4, "{ev:?}");
    assert!(ev.iter().all(|x| x.origin == MemOrigin::Dma(0)), "{ev:?}");
}

#[test]
fn profile_folds_pcs_onto_symbols_and_pages() {
    // main: SEI ; LDA #$80 ; STA $4200 ; loop: WAI ; BRA loop ;
    // nmi (at $8009): RTI — the canonical idle ROM, labelled.
    let code = [0x78, 0xA9, 0x80, 0x8D, 0x00, 0x42, 0xCB, 0x80, 0xFD, 0x40];
    let mut e = Emulator::new();
    assert!(matches!(e.enable_profile(), Err(ApiError::NoRom)));
    e.load_rom_bytes(demo_lorom_with(&code, Some(0x8009)))
        .unwrap();
    e.load_symbols_str("[labels]\n00:8000 main\n00:8006 wait_vblank\n00:8009 nmi_handler\n");
    e.enable_profile().unwrap();
    for _ in 0..3 {
        e.step_until_frame(1_000_000).unwrap();
    }
    let r = e.take_profile().unwrap();
    assert!(r.total_mclk > 0);
    let by_name = |n: &str| r.entries.iter().find(|x| x.symbol == n).cloned();
    let wait = by_name("wait_vblank").expect("wait_vblank row");
    let main = by_name("main").expect("main row");
    let nmi = by_name("nmi_handler").expect("nmi row");
    // The parked WAI dominates and is idle time; main ran three
    // instructions once; the handler ran once per frame.
    assert!(wait.mclk * 10 > r.total_mclk * 9, "{r:?}");
    assert!(wait.idle_mclk * 10 > wait.mclk * 9, "{r:?}");
    assert_eq!(main.instructions, 3);
    assert_eq!(main.idle_mclk, 0);
    assert!(nmi.instructions >= 2, "{r:?}");
    assert_eq!(wait.pcs, 2, "WAI + BRA");
    // Heaviest first, percentages sum to ~100.
    assert_eq!(r.entries[0].symbol, "wait_vblank");
    let pct: f64 = r.entries.iter().map(|x| x.pct).sum();
    assert!((pct - 100.0).abs() < 1e-6, "{pct}");
    // Without symbols, PCs fold onto their page.
    e.clear_symbols();
    e.enable_profile().unwrap();
    e.step_until_frame(1_000_000).unwrap();
    let r = e.take_profile().unwrap();
    assert_eq!(r.entries.len(), 1, "{r:?}");
    assert_eq!(r.entries[0].symbol, "$00:8000 (no symbol)");
    assert_eq!(r.entries[0].addr, 0x00_8000);
}

#[test]
fn profile_names_code_running_in_ram_apart_from_the_data_label_beside_it() {
    // A routine copied to WRAM (what a `memcpy` built on MVN does) runs in
    // bank $7E; a data label sits at the same address. The row must say
    // "code in RAM", not borrow the variable's name.
    let mut code = vec![0x78, 0x18, 0xFB]; // sei ; clc ; xce
    for (i, b) in [0xEA, 0xEA, 0x4C, 0x00, 0x0E].iter().enumerate() {
        // lda #b ; sta $7E:0E0i
        code.extend([0xA9, *b, 0x8F, i as u8, 0x0E, 0x7E]);
    }
    code.extend([0x5C, 0x00, 0x0E, 0x7E]); // jml $7E:0E00: NOP ; NOP ; JMP $0E00
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.load_symbols_str("[labels]\n00:8000 main\n7E:0E00 data_var\n");
    e.enable_profile().unwrap();
    e.step(300).unwrap();
    let r = e.take_profile().unwrap();
    let ram = r
        .entries
        .iter()
        .find(|x| x.symbol == "[code in RAM] $7E:0E00")
        .unwrap_or_else(|| panic!("no RAM row: {r:?}"));
    assert!(ram.wram && ram.mclk > 0 && ram.addr == 0x7E_0E00, "{ram:?}");
    assert!(
        r.entries.iter().all(|x| x.symbol != "data_var"),
        "the data label took code: {r:?}"
    );
    let main = r.entries.iter().find(|x| x.symbol == "main").unwrap();
    assert!(!main.wram);
    // The low-RAM mirror in bank $00 is the same page.
    assert_eq!(super::ram_page(0x00_0E80), Some(0x7E_0E00));
    assert_eq!(super::ram_page(0x80_1FFF), Some(0x7E_1F00));
    assert_eq!(super::ram_page(0x00_8000), None);
    assert_eq!(super::ram_page(0x7F_FF00), Some(0x7F_FF00));
}

#[test]
fn profile_names_a_routine_the_sym_links_to_run_from_ram() {
    // The same program as above, but its `.sym` says the page is a RAM
    // section of its own (code linked to run from RAM, as a Super FX
    // game's present routine is): the row keeps the routine's name instead
    // of the page's, and a local label inside it folds onto it.
    let mut code = vec![0x78, 0x18, 0xFB]; // sei ; clc ; xce
    for (i, b) in [0xEA, 0xEA, 0x4C, 0x00, 0x0E].iter().enumerate() {
        code.extend([0xA9, *b, 0x8F, i as u8, 0x0E, 0x7E]);
    }
    code.extend([0x5C, 0x00, 0x0E, 0x7E]);
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.load_symbols_str(
        "[labels]\n00:8000 main\n7E:0D00 data_var\n7E:0E00 ram_routine\n\
         [ramsections]\n7e:0c00 0e00 00000100 .ram_code_space\n",
    );
    e.enable_profile().unwrap();
    e.step(300).unwrap();
    let r = e.take_profile().unwrap();
    let ram = r
        .entries
        .iter()
        .find(|x| x.symbol == "ram_routine")
        .unwrap_or_else(|| panic!("the RAM routine lost its name: {r:?}"));
    assert!(ram.wram && ram.mclk > 0 && ram.addr == 0x7E_0E00, "{ram:?}");
    assert!(
        r.entries
            .iter()
            .all(|x| !x.symbol.starts_with("[code in RAM]")),
        "a page row stands where a routine is named: {r:?}"
    );
}

#[test]
fn profile_reports_the_cost_per_frame() {
    // `OpenSNES` R-B: each row's worst / mean completed frame. On the
    // idle ROM `main` runs once, in the first frame; the handler and
    // the wait loop run every frame.
    let code = [0x78, 0xA9, 0x80, 0x8D, 0x00, 0x42, 0xCB, 0x80, 0xFD, 0x40];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, Some(0x8009)))
        .unwrap();
    e.load_symbols_str("[labels]\n00:8000 main\n00:8006 wait_vblank\n00:8009 nmi_handler\n");
    e.enable_profile().unwrap();
    for _ in 0..4 {
        e.step_until_frame(1_000_000).unwrap();
    }
    // A few instructions into frame 4: that partial frame must not
    // count anywhere.
    e.step(3).unwrap();
    let r = e.take_profile().unwrap();
    assert_eq!(r.frames, 4, "{r:?}");
    let by_name = |n: &str| r.entries.iter().find(|x| x.symbol == n).cloned().unwrap();
    let main = by_name("main").per_frame.expect("main ran in frame 0");
    assert_eq!(main.frames, 1);
    assert_eq!(main.max_frame, 0);
    assert_eq!(main.max, by_name("main").mclk);
    assert_eq!(
        main.mean,
        by_name("main").mclk / 4,
        "mean over every completed frame"
    );
    let nmi = by_name("nmi_handler")
        .per_frame
        .expect("handler ran every frame");
    assert_eq!(nmi.frames, 4);
    assert!(nmi.max > 0 && nmi.max >= nmi.mean, "{nmi:?}");
    let wait = by_name("wait_vblank")
        .per_frame
        .expect("wait loop ran every frame");
    assert_eq!(wait.frames, 4);
    assert!(wait.max >= wait.mean && wait.mean > 0, "{wait:?}");
    // The rows' per-frame totals add up to the window's whole frames,
    // give or take the boundary steps: sum of means × frames ≈ the
    // total less the partial frame.
    let sum_means: u64 = r
        .entries
        .iter()
        .filter_map(|x| x.per_frame)
        .map(|p| p.mean)
        .sum();
    assert!(sum_means * 4 <= r.total_mclk, "{r:?}");

    // Taking empties the per-frame figures too; a window with no
    // completed frame reports none.
    e.step(10).unwrap();
    let r = e.take_profile().unwrap();
    assert_eq!(r.frames, 0);
    assert!(r.entries.iter().all(|x| x.per_frame.is_none()), "{r:?}");
}

#[test]
fn wram_page_hashes_bad_page_size_is_err_not_panic() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();

    // Valid: default (0 → 4 KiB) and an explicit power of two.
    assert_eq!(e.wram_page_hashes(0).unwrap().len(), 32);
    assert_eq!(e.wram_page_hashes(0x8000).unwrap().len(), 4);

    // Invalid sizes must come back as BadArg — a bad argument from an
    // MCP client must never panic the transport.
    for bad in [3usize, 0x1001, 0x4_0000] {
        match e.wram_page_hashes(bad) {
            Err(ApiError::BadArg(_)) => {}
            other => panic!("expected BadArg for {bad:#x}, got {other:?}"),
        }
    }
}

/// Save-state v5 (#167): the stable FNV-1a rom hash matches the
/// published test vectors (i.e. the algorithm can never drift with the
/// toolchain), a v5 blob round-trips, and stale or foreign blobs are
/// rejected with a clean error.
#[test]
fn save_state_v5_stable_hash_roundtrip_and_rejections() {
    // FNV-1a 64 reference vectors — if these move, every persisted
    // rom_hash breaks, so they are pinned here.
    assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);

    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();

    // Current-version round-trip.
    let blob = e.save_state().unwrap();
    e.load_state(&blob).unwrap();

    // A stale-version bundle is rejected by the version gate.
    let stale = SaveStateBundle {
        version: SAVE_STATE_VERSION - 1,
        rom_hash: 0,
        core: Vec::new(),
        mapper: Vec::new(),
    };
    let bytes = bincode::serde::encode_to_vec(&stale, bincode::config::standard()).unwrap();
    match e.load_state(&bytes) {
        Err(ApiError::SaveState(msg)) => assert_eq!(
            msg,
            format!(
                "format version mismatch: state is v{}, this build expects v{SAVE_STATE_VERSION}",
                SAVE_STATE_VERSION - 1
            )
        ),
        other => panic!("expected SaveState version error, got {other:?}"),
    }

    // Garbage (e.g. an old bincode-1 blob) errors cleanly, never panics.
    assert!(matches!(
        e.load_state(&[0xFF; 16]),
        Err(ApiError::SaveState(_))
    ));
}

#[test]
fn call_stack_tracks_nested_calls_and_returns() {
    let mut rom = demo_lorom();
    // $8000: JSR $8010 ; then spin. $8010: JSL $008020 ; RTS.
    // $8020: RTL.
    let prog: &[(usize, &[u8])] = &[
        (0x0000, &[0x20, 0x10, 0x80, 0x80, 0xFE]),
        (0x0010, &[0x22, 0x20, 0x80, 0x00, 0x60]),
        (0x0020, &[0x6B]),
    ];
    for &(off, bytes) in prog {
        rom[off..off + bytes.len()].copy_from_slice(bytes);
    }
    let mut e = Emulator::new();
    e.load_rom_bytes_forced(rom, luna_core::MapperKind::LoRom)
        .unwrap();
    e.load_symbols_str("[labels]\n00:8010 sub1\n00:8020 sub2\n");

    // Off by default: empty and free.
    e.step(1).unwrap();
    assert!(e.call_stack().is_empty());

    // Reset to the entry point and track from the top.
    e.reset().unwrap();
    e.enable_call_stack(true);
    e.step(2).unwrap(); // JSR, then JSL
    let stack = e.call_stack();
    assert_eq!(stack.len(), 2);
    assert_eq!((stack[0].from, stack[0].pc), (0x00_8000, 0x00_8010));
    assert_eq!(stack[0].kind, CallKind::Jsr);
    assert_eq!(stack[0].symbol.as_deref(), Some("sub1"));
    assert_eq!((stack[1].from, stack[1].pc), (0x00_8010, 0x00_8020));
    assert_eq!(stack[1].kind, CallKind::Jsl);
    assert_eq!(stack[1].symbol.as_deref(), Some("sub2"));

    // RTL then RTS unwind to empty.
    e.step(2).unwrap();
    assert!(e.call_stack().is_empty());

    // state() embeds it only while tracking.
    assert!(e.state().call_stack.is_some());
    e.enable_call_stack(false);
    assert!(e.state().call_stack.is_none());
}

#[test]
fn pokes_reach_all_memory_spaces() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();

    e.poke_vram(0x1000, &[0xAB, 0xCD]).unwrap();
    assert_eq!(e.peek_vram(0x1000, 2).unwrap(), vec![0xAB, 0xCD]);

    e.poke_cgram(0x0002, &[0x1F, 0x00]).unwrap(); // entry 1 = red
    assert_eq!(e.peek_cgram().unwrap()[1], 0x001F);

    e.poke_oam(0x0004, &[0x77]).unwrap();
    assert_eq!(e.peek_oam().unwrap()[4], 0x77);

    e.poke_aram(0x4000, &[0x99]).unwrap();
    assert_eq!(e.peek_aram(0x4000, 1).unwrap(), vec![0x99]);
}

#[test]
fn freezes_reapply_on_every_run_path() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();

    // Non-WRAM addresses are rejected; low-mirror folds to $7E.
    assert!(e.freeze_add(0x00_8000, 1).is_err());
    e.freeze_add(0x00_0180, 0x11).unwrap();
    assert_eq!(e.freeze_list()[0].addr, 0x7E_0180);

    // freeze_add applies immediately.
    e.freeze_add(0x7E_0300, 0x55).unwrap();
    assert_eq!(e.peek_memory(0x7E, 0x0300, 1).unwrap(), vec![0x55]);

    // Simulate the game clobbering it, then cross a frame boundary
    // through the INTERRUPTIBLE run loop — the GUI's drive path
    // (the API-first coherence requirement of issue #178).
    e.poke_memory(0x7E, 0x0300, &[0x00]).unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    e.run_until_break_interruptible(50_000, &stop).unwrap();
    assert_eq!(
        e.peek_memory(0x7E, 0x0300, 1).unwrap(),
        vec![0x55],
        "freeze re-applied at the frame edge inside run_until_break_interruptible"
    );

    // Same through plain step().
    e.poke_memory(0x7E, 0x0300, &[0x00]).unwrap();
    e.step(50_000).unwrap();
    assert_eq!(e.peek_memory(0x7E, 0x0300, 1).unwrap(), vec![0x55]);

    // Remove: the value stops being pinned.
    assert!(e.freeze_remove(0x7E_0300).unwrap());
    assert!(!e.freeze_remove(0x7E_0300).unwrap());
    e.poke_memory(0x7E, 0x0300, &[0x00]).unwrap();
    e.step(50_000).unwrap();
    assert_eq!(e.peek_memory(0x7E, 0x0300, 1).unwrap(), vec![0x00]);
}

#[test]
fn search_memory_reports_7f_hits_in_bank_7f() {
    // Issue #177's opening bug: hits in the WRAM high half surfaced
    // as impossible `$7E:1xxxx` addresses.
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.poke_memory(0x7F, 0x0123, &[0xCA, 0xFE]).unwrap();
    let hits = e.search_memory(&[0xCA, 0xFE]).unwrap();
    assert_eq!(hits, vec![0x7F_0123]);
}

#[test]
fn narrowing_search_session_converges() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();

    // No session yet → refine/results are usage errors.
    assert!(e.search_refine(SearchOp::Changed, None).is_err());
    assert!(e.search_results(10).is_err());

    // Plant a "player HP" u16 variable and begin.
    e.poke_memory(0x7E, 0x0300, &[0x64, 0x00]).unwrap(); // 100
    let n = e.search_begin(SearchWidth::U16).unwrap();
    assert_eq!(n, 0x1FFFF);

    // Round 1: value == 100 — the variable (plus coincidences) survive.
    let n = e.search_refine(SearchOp::Eq, Some(100)).unwrap();
    assert!(n >= 1);

    // "Take damage": 100 → 73, everything else untouched.
    e.poke_memory(0x7E, 0x0300, &[0x49, 0x00]).unwrap();
    let n = e.search_refine(SearchOp::Changed, None).unwrap();
    assert!(n >= 1);
    let n = e.search_refine(SearchOp::Eq, Some(73)).unwrap();
    assert_eq!(n, 1, "converged to exactly the planted variable");
    let hits = e.search_results(10).unwrap();
    assert_eq!(hits[0].addr, 0x7E_0300);
    assert_eq!(hits[0].value, 73);

    // Ops that need a value reject its absence.
    assert!(e.search_refine(SearchOp::Lt, None).is_err());
}

#[test]
fn debug_poke_search_run_until_set_register() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();

    // L8 poke + L9 search round-trip through WRAM.
    assert_eq!(
        e.poke_memory(0x7E, 0x0100, &[0xDE, 0xAD, 0xBE, 0xEF])
            .unwrap(),
        4
    );
    assert_eq!(
        e.peek_memory(0x7E, 0x0100, 4).unwrap(),
        vec![0xDE, 0xAD, 0xBE, 0xEF]
    );
    // low-RAM mirror writes the same bytes ($00:0100 → $7E:0100).
    assert_eq!(e.peek_memory(0x00, 0x0100, 2).unwrap(), vec![0xDE, 0xAD]);
    assert!(
        e.search_memory(&[0xDE, 0xAD, 0xBE, 0xEF])
            .unwrap()
            .contains(&0x7E_0100)
    );
    assert!(e.search_memory(&[]).unwrap().is_empty());

    // L10 set_cpu_register + run_until_pc.
    e.set_cpu_register("pb", 0x00).unwrap();
    e.set_cpu_register("pc", 0x9000).unwrap();
    e.set_cpu_register("a", 0x1234).unwrap();
    assert!(e.set_cpu_register("bogus", 0).is_err());
    // Already at $00:9000 → run_until returns immediately.
    assert!(e.run_until_pc(0x00_9000, 10).unwrap());
    // A PC we won't reach within 1 step from here is not hit.
    assert!(!e.run_until_pc(0x12_3456, 1).unwrap());

    // L7: a memory-write breakpoint on an address the boot code never
    // touches returns None within the step budget (no panic, no hang).
    assert_eq!(e.run_until_mem_write(0x7E_FFFE, 50).unwrap(), None);
    assert_eq!(e.run_until_mem_read(0x7E_FFFE, 50).unwrap(), None);
}

/// The legacy L7 run-until paths ride the breakpoint registry now: the
/// hit is reported exactly as before, a mem trace the caller enabled
/// survives the call (the old implementation silently replaced it), and
/// the temporary watchpoint never leaks into the registry.
#[test]
fn run_until_mem_write_hits_and_preserves_the_mem_trace() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();

    // Same injected loop as the breakpoint test:
    //   0100: A9 42     LDA #$42
    //   0102: 8D 00 02  STA $0200
    //   0105: 4C 00 01  JMP $0100
    e.poke_memory(
        0x7E,
        0x0100,
        &[0xA9, 0x42, 0x8D, 0x00, 0x02, 0x4C, 0x00, 0x01],
    )
    .unwrap();
    e.set_cpu_register("pb", 0x00).unwrap();
    e.set_cpu_register("pc", 0x0100).unwrap();
    e.set_cpu_register("db", 0x00).unwrap();

    // A mem trace the caller enabled before the run...
    e.enable_mem_trace(10_000, None, Some((0x0100, 0x02FF)))
        .unwrap();

    // The write is found and reported with the accessing PC + value.
    let hit = e.run_until_mem_write(0x00_0200, 100).unwrap();
    assert_eq!(hit, Some((0x00_0102, 0x42)));

    // ...is still live and captured the run's accesses.
    let events = e.take_mem_trace_log().unwrap();
    assert!(
        events.iter().any(|ev| ev.addr_full == 0x00_0200),
        "caller's mem trace was clobbered by run_until_mem_write"
    );

    // The temporary watchpoint did not leak into the registry.
    assert!(e.bp_list().unwrap().is_empty());

    // Unhit address: still None within budget.
    assert_eq!(e.run_until_mem_write(0x7E_FFFE, 50).unwrap(), None);
}

/// WLA-DX symbols (issue #67): parse, resolve, annotate the
/// disassembly, and drive the address-taking APIs by name.
#[test]
fn symbol_table_resolves_and_annotates() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();

    // Same injected loop as the breakpoint test, now with names.
    e.poke_memory(
        0x7E,
        0x0100,
        &[0xA9, 0x42, 0x8D, 0x00, 0x02, 0x4C, 0x00, 0x01],
    )
    .unwrap();
    let n = e.load_symbols_str("[labels]\n00:0100 main\n00:0105 main_jump\n00:0200 monster_x\n");
    assert_eq!(n, 3);
    assert_eq!(e.resolve_symbol("main"), Some(0x00_0100));
    assert_eq!(e.resolve_symbol("nope"), None);
    assert_eq!(e.symbol_for_addr(0x00_0102).as_deref(), Some("main+0x02"));

    // Disassembly lines carry the nearest label.
    e.set_cpu_register("pb", 0x00).unwrap();
    e.set_cpu_register("pc", 0x0100).unwrap();
    let lines = e.disassemble_cpu(0x00_0100, 3, true, true).unwrap();
    assert_eq!(lines[0].symbol.as_deref(), Some("main"));
    assert_eq!(lines[1].symbol.as_deref(), Some("main+0x02"));
    assert_eq!(lines[2].symbol.as_deref(), Some("main_jump"));

    // Symbol-driven control flow: resolve + the existing typed APIs.
    let target = e.resolve_symbol("main_jump").unwrap();
    assert!(e.run_until_pc(target, 10).unwrap());

    // A watchpoint at a named WRAM address reports the write.
    let wp_addr = e.resolve_symbol("monster_x").unwrap();
    e.bp_add_mem(wp_addr, wp_addr, false, true, true, None)
        .unwrap();
    let out = e.run_until_break(20).unwrap();
    assert_eq!(out.hit.unwrap().addr, Some(0x00_0200));

    e.clear_symbols();
    assert_eq!(e.resolve_symbol("main"), None);
    let lines = e.disassemble_cpu(0x00_0100, 1, true, true).unwrap();
    assert!(lines[0].symbol.is_none());
}

/// Breakpoint registry (issue #66): exec breakpoints halt-at-speed
/// with resume semantics, watchpoints report the exact accessing
/// instruction, and the registry lifecycle works end-to-end.
#[test]
fn breakpoint_registry_halts_at_speed() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();

    // Inject a tiny loop at $00:0100 (WRAM mirror):
    //   0100: A9 42     LDA #$42
    //   0102: 8D 00 02  STA $0200
    //   0105: 4C 00 01  JMP $0100
    e.poke_memory(
        0x7E,
        0x0100,
        &[0xA9, 0x42, 0x8D, 0x00, 0x02, 0x4C, 0x00, 0x01],
    )
    .unwrap();
    e.set_cpu_register("pb", 0x00).unwrap();
    e.set_cpu_register("pc", 0x0100).unwrap();
    e.set_cpu_register("db", 0x00).unwrap();

    // No registry installed: the run completes its budget, hit = None,
    // and the instructions count into the cumulative stats (same
    // service level as `step` — the GUI loop depends on this).
    let before = e.instructions_executed();
    let out = e.run_until_break(6).unwrap();
    assert_eq!((out.steps, out.hit.is_none()), (6, true));
    assert_eq!(e.instructions_executed(), before + 6);

    // --- exec breakpoint: halts BEFORE the instruction at the target.
    e.set_cpu_register("pc", 0x0100).unwrap();
    let bp_jmp = e.bp_add_exec(0x00_0105, None).unwrap();
    let out = e.run_until_break(100).unwrap();
    let hit = out.hit.expect("exec bp hit");
    assert_eq!(hit.kind, BreakKind::Exec);
    assert_eq!((hit.id, hit.pc), (bp_jmp, 0x00_0105));
    assert_eq!(out.steps, 2, "LDA + STA executed, JMP not yet");
    assert_eq!(e.cpu_state().unwrap().pc, 0x0105);

    // Resume semantics: calling again moves PAST the breakpoint and
    // comes back around the loop to hit it again.
    let out = e.run_until_break(100).unwrap();
    assert_eq!(out.hit.unwrap().pc, 0x00_0105);
    assert_eq!(out.steps, 3, "JMP + LDA + STA this time");

    // --- memory watchpoint: exact accessing instruction reported.
    assert!(e.bp_remove(bp_jmp).unwrap());
    let bp_w = e
        .bp_add_mem(0x00_0200, 0x00_0200, false, true, true, None)
        .unwrap();
    e.set_cpu_register("pc", 0x0100).unwrap();
    let out = e.run_until_break(100).unwrap();
    let hit = out.hit.expect("watchpoint hit");
    assert_eq!(hit.kind, BreakKind::Write);
    assert_eq!(hit.id, bp_w);
    assert_eq!(hit.addr, Some(0x00_0200));
    assert_eq!(hit.value, Some(0x42));
    assert_eq!(hit.pc, 0x00_0102, "the STA instruction did the write");
    assert_eq!(out.steps, 2, "halts after the accessing instruction");

    // --- registry lifecycle + argument validation.
    assert_eq!(e.bp_list().unwrap().len(), 1);
    assert!(
        e.bp_add_mem(0x10, 0x00, true, true, true, None).is_err(),
        "lo > hi"
    );
    assert!(
        e.bp_add_mem(0x00, 0x10, false, false, true, None).is_err(),
        "neither read nor write"
    );
    e.bp_clear().unwrap();
    assert!(e.bp_list().unwrap().is_empty());
    // Cleared registry: the loop runs to its budget again.
    let out = e.run_until_break(10).unwrap();
    assert!(out.hit.is_none());
}

#[test]
fn mem_trace_offset_filter_and_frame_blank_columns() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    // L14: capture only the stack page ($0100-$01FF). The boot BRK loop
    // pushes to the stack, so this catches real accesses while skipping
    // the ROM code fetches.
    e.enable_mem_trace(10_000, None, Some((0x0100, 0x01FF)))
        .unwrap();
    e.step(4_000).unwrap();
    let evs = e.take_mem_trace_log().unwrap();
    assert!(
        !evs.is_empty(),
        "offset filter should still capture stack accesses"
    );
    for ev in &evs {
        // L14: every captured offset is inside the filter window.
        let off = (ev.addr_full & 0xFFFF) as u16;
        assert!(
            (0x0100..=0x01FF).contains(&off),
            "offset {off:#06X} escaped the filter"
        );
        // L13: the per-access line is a valid scanline and `blank` agrees
        // with it (NTSC vblank starts at line 225).
        assert!(ev.line < 262, "scanline {} out of range", ev.line);
        assert_eq!(ev.blank, ev.line >= 225, "blank flag must track vblank");
    }
}

#[test]
fn fresh_emulator_has_no_rom() {
    let e = Emulator::new();
    assert!(!e.has_rom());
}

#[test]
fn save_state_requires_a_rom() {
    let e = Emulator::new();
    assert!(matches!(e.save_state(), Err(ApiError::NoRom)));
    let mut e2 = Emulator::new();
    assert!(matches!(e2.load_state(&[]), Err(ApiError::NoRom)));
}

#[test]
fn load_state_rejects_a_wrong_rom() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.step_until_frame(200_000).unwrap();
    let saved = e.save_state().expect("save");

    // Fresh emulator with the SAME ROM accepts it.
    let mut ok = Emulator::new();
    ok.load_rom_bytes(demo_lorom()).unwrap();
    assert!(ok.load_state(&saved).is_ok());

    // A garbage blob is refused, not panicked on.
    assert!(matches!(
        ok.load_state(&[1, 2, 3, 4]),
        Err(ApiError::SaveState(_))
    ));
}

#[test]
fn save_state_round_trip_rewinds_and_stays_deterministic() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();

    // Run a few frames, then snapshot.
    for _ in 0..3 {
        e.step_until_frame(1_000_000).unwrap();
    }
    let saved = e.save_state().expect("save");
    let hash_at_save = e.framebuffer_hash().expect("hash");
    let cpu_at_save = e.cpu_state().expect("cpu");

    // Run further so the machine has visibly advanced past the save.
    for _ in 0..3 {
        e.step_until_frame(1_000_000).unwrap();
    }
    let hash_after_more = e.framebuffer_hash().expect("hash");
    let cpu_after_more = e.cpu_state().expect("cpu");

    // Loading the state rewinds to exactly the save point.
    e.load_state(&saved).expect("load");
    assert_eq!(
        e.framebuffer_hash().expect("hash"),
        hash_at_save,
        "loading a state must restore the framebuffer hash captured at save time"
    );
    assert_eq!(
        e.cpu_state().expect("cpu").pc,
        cpu_at_save.pc,
        "loading a state must restore the CPU PC captured at save time"
    );

    // Determinism: re-running the same number of frames from the restored
    // point reproduces the post-save run bit-for-bit.
    for _ in 0..3 {
        e.step_until_frame(1_000_000).unwrap();
    }
    assert_eq!(
        e.framebuffer_hash().expect("hash"),
        hash_after_more,
        "replaying from a restored state must reproduce the same frame"
    );
    assert_eq!(e.cpu_state().expect("cpu").pc, cpu_after_more.pc);
}

#[test]
fn load_rom_bytes_populates_rom_info() {
    let mut e = Emulator::new();
    let info = e.load_rom_bytes(demo_lorom()).expect("load");
    assert_eq!(info.title.trim_end(), "LUNA API TEST DEMO");
    assert_eq!(info.mapper, "LoRom");
    assert!(e.has_rom());
}

#[test]
fn step_advances_instruction_count() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    let n = e.step(50).expect("step");
    assert!(n > 0, "should execute at least one instruction");
    assert_eq!(e.state().stats.instructions_executed, n);
}

#[test]
fn export_spc_has_valid_header_and_embeds_aram_dsp_iplrom() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.step(2000).expect("step");
    let spc = e.export_spc().expect("export_spc");

    // Exact v0.30 file size and signature.
    assert_eq!(spc.len(), 0x1_0200);
    assert_eq!(&spc[0x00..0x21], b"SNES-SPC700 Sound File Data v0.30");
    assert_eq!(&spc[0x21..0x23], &[0x1A, 0x1A]);
    assert_eq!(spc[0x23], 0x1A, "ID666 tag present");

    // SPC700 register block matches the live state.
    let s = e.spc700_state().expect("spc700");
    assert_eq!(u16::from_le_bytes([spc[0x25], spc[0x26]]), s.pc);
    assert_eq!(spc[0x27], s.a);
    assert_eq!(spc[0x2B], s.sp);

    // Game-title ID666 field carries the cartridge title.
    assert!(spc[0x4E..0x6E].starts_with(b"LUNA API TEST DEMO"));

    // Payload regions match the dedicated accessors / the IPL ROM.
    assert_eq!(&spc[0x100..0x1_0100], e.aram_bytes().unwrap().as_slice());
    assert_eq!(&spc[0x1_01C0..0x1_0200], &luna_cpu_spc700::IPL_ROM);
}

#[test]
fn step_until_frame_returns_when_frame_count_changes_or_caps() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    let n = e.step_until_frame(1_000_000).expect("step_until_frame");
    let s = e.state();
    assert!(n > 0);
    assert!(s.scheduler.frame_count >= 1 || n == 1_000_000);
}

#[test]
fn a_stopped_cpu_ends_instruction_runs_but_not_frame_runs() {
    // The ROM is `LDA #$42 ; STA $0000 ; STP`. The S-CPU dies
    // there, the machine does not (ares loops `idle()`): a run bounded by
    // a FRAME finishes its frame, one bounded by a COUNT has nothing to
    // count and ends, unless the host (the GUI) asked to go through.
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&[0xA9, 0x42, 0x8D, 0x00, 0x00, 0xDB], None))
        .unwrap();
    assert_eq!(e.step(100).unwrap(), 3, "LDA, STA, STP");
    assert!(e.cpu_state().unwrap().stopped);
    assert_eq!(e.step(100).unwrap(), 0, "a count-bounded run ends on STP");
    let f0 = e.state().scheduler.frame_count;
    let n = e.step_until_frame(1_000_000).unwrap();
    assert!(n > 1000, "idle ticks are steps: {n}");
    assert_eq!(e.state().scheduler.frame_count, f0 + 1);
    assert!(e.cpu_state().unwrap().stopped);
    // A frame-or-PC run takes the frame too.
    let stop = e
        .run_to_pc_or_frame(&[0x00_9000], 1_000_000, false)
        .unwrap();
    assert_eq!(stop, PcStop::Frame);
    // The GUI's batches go through.
    e.set_run_through_stp(true);
    let f1 = e.state().scheduler.frame_count;
    assert_eq!(e.step(200_000).unwrap(), 200_000);
    assert!(e.state().scheduler.frame_count > f1);
}

#[test]
fn state_serialises_to_json() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    let s = e.state();
    let json = serde_json::to_string(&s).expect("serialise");
    assert!(json.contains("\"rom\""));
    assert!(json.contains("\"cpu\""));
    assert!(json.contains("\"apu\""));
}

#[test]
fn no_rom_returns_no_rom_error() {
    let mut e = Emulator::new();
    let err = e.step(1).unwrap_err();
    assert!(matches!(err, ApiError::NoRom));
}

#[test]
fn peek_memory_reads_through_the_bus() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    // Reset vector at $00:FFFC..$FFFD should map to ROM bytes
    // $00, $80.
    let bytes = e.peek_memory(0x00, 0xFFFC, 2).unwrap();
    assert_eq!(bytes, vec![0x00, 0x80]);
}

#[test]
fn peek_memory_checked_counts_unmapped_bytes() {
    let mut e = Emulator::new();
    assert!(matches!(
        e.peek_memory_checked(0x00, 0x8000, 1),
        Err(ApiError::NoRom)
    ));
    e.load_rom_bytes(demo_lorom()).unwrap();
    // ROM and WRAM: everything mapped.
    let rom = e.peek_memory_checked(0x00, 0xFFFC, 2).unwrap();
    assert_eq!(rom.bytes, vec![0x00, 0x80]);
    assert_eq!(rom.unmapped, 0);
    assert_eq!(e.peek_memory_checked(0x7E, 0x0000, 4).unwrap().unmapped, 0);
    // The LoROM lower half of a bank ≥ $40 is open bus: `$FF` bytes AND
    // the count that tells them apart from a ROM holding `$FF`.
    let hole = e.peek_memory_checked(0x40, 0x0000, 4).unwrap();
    assert_eq!(hole.bytes, vec![0xFF; 4]);
    assert_eq!(hole.unmapped, 4);
}

#[test]
fn state_json_schema_names_the_top_level_blocks() {
    let schema: serde_json::Value = serde_json::from_str(&state_json_schema()).expect("valid JSON");
    let props = schema["properties"].as_object().expect("object schema");
    for key in ["rom", "cpu", "ppu", "dma", "scheduler", "stats"] {
        assert!(props.contains_key(key), "schema lacks `{key}`");
    }
}

#[test]
fn render_frame_png_round_trips_via_image_crate() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    let png = e.render_frame_png(false).expect("png");
    assert!(png.starts_with(b"\x89PNG"), "header should be PNG magic");
}

#[test]
fn framebuffer_hash_is_deterministic_and_matches_rgba_pixels() {
    let mut e = Emulator::new();
    assert!(matches!(e.framebuffer_hash(), Err(ApiError::NoRom)));
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.step_until_frame(1_000_000).unwrap();
    let h1 = e.framebuffer_hash().expect("hash");
    // Pure function of state: identical when nothing changed.
    assert_eq!(h1, e.framebuffer_hash().unwrap(), "hash must be stable");
    // It hashes the same displayed pixels render_frame_rgba emits: an
    // independent FNV-1a of the RGB channels of that buffer agrees.
    let rgba = e.render_frame_rgba(false).unwrap();
    let rgb: Vec<u8> = rgba
        .chunks_exact(4)
        .flat_map(|c| [c[0], c[1], c[2]])
        .collect();
    assert_eq!(h1, fnv1a_64(&rgb), "hashes the displayed RGB");
}

#[test]
fn rendering_off_changes_no_state_and_refuses_the_picture() {
    // The compositor only reads the PPU, so leaving the picture
    // uncomputed must leave the machine where it would have been.
    let run = |rendering: bool| {
        let mut e = Emulator::new();
        e.load_rom_bytes(demo_lorom()).unwrap();
        e.set_rendering(rendering).unwrap();
        for _ in 0..5 {
            e.step_until_frame(1_000_000).unwrap();
        }
        e
    };
    let (mut on, mut off) = (run(true), run(false));
    let mut a = serde_json::to_value(on.state()).unwrap();
    let mut b = serde_json::to_value(off.state()).unwrap();
    assert_eq!(a["ppu"]["rendering"], true);
    assert_eq!(b["ppu"]["rendering"], false);
    a["ppu"]["rendering"] = serde_json::Value::Null;
    b["ppu"]["rendering"] = serde_json::Value::Null;
    assert_eq!(a, b, "the same machine, picture or not");
    assert_eq!(
        on.save_state().unwrap().len(),
        off.save_state().unwrap().len()
    );

    // A stale frame is never handed out: every reader of the picture says
    // why it has none.
    let refused = |r: Result<(), ApiError>| {
        assert!(
            matches!(&r, Err(ApiError::BadArg(m)) if m.contains("rendering is off")),
            "{r:?}"
        );
    };
    refused(off.render_frame_png(false).map(drop));
    refused(off.render_frame_png(true).map(drop));
    refused(off.render_frame_rgba(false).map(drop));
    refused(off.framebuffer_hash().map(drop));
    refused(off.render_frame_png_native().map(drop));
    refused(off.frame_hash_native().map(drop));
    refused(off.render_display_rgba().map(drop));
    assert!(on.framebuffer_hash().is_ok());
}

/// The picture a screen shows is 512 columns, twice the rows, once a row
/// is drawn in pseudo-512 — the native capture itself, not its average.
#[test]
fn the_displayed_frame_is_wide_while_the_ppu_draws_hi_res() {
    // LDA #$0F ; STA $2100 (display on) ; LDA #setini ; STA $2133 ; BRA *
    let shown = |setini: u8, capture: bool| {
        let code = [
            0xA9, 0x0F, 0x8D, 0x00, 0x21, 0xA9, setini, 0x8D, 0x33, 0x21, 0x80, 0xFE,
        ];
        let mut e = Emulator::new();
        e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
        e.set_native_capture(capture).unwrap();
        for _ in 0..3 {
            e.step_until_frame(1_000_000).unwrap();
        }
        (e.render_display_rgba().unwrap(), e)
    };
    let (wide, e) = shown(0x08, true);
    assert_eq!((wide.width, wide.height), (512, 448));
    let native: Vec<u8> = e
        .render_frame_rgb_native()
        .unwrap()
        .chunks(3)
        .flat_map(|p| [p[0], p[1], p[2], 0xFF])
        .collect();
    assert_eq!(wide.rgba, native);

    let (lores, e) = shown(0x00, true);
    assert_eq!((lores.width, lores.height), (256, 224));
    assert_eq!(lores.rgba, e.render_frame_rgba(false).unwrap());

    // A state loaded keeps the capture the session asked for.
    let (_, mut e) = shown(0x08, true);
    let state = e.save_state().unwrap();
    e.load_state(&state).unwrap();
    e.step_until_frame(1_000_000).unwrap();
    assert_eq!(e.render_display_rgba().unwrap().width, 512);

    // Without the capture there is no 512-column picture to show.
    let (off, _) = shown(0x08, false);
    assert_eq!((off.width, off.height), (256, 224));
}

#[test]
fn hostile_tool_arguments_do_not_panic() {
    // Both of these used to abort the request handler outright: the
    // palette size overflowed its byte count to zero and then indexed
    // an empty buffer, and a search pattern longer than WRAM indexed
    // past the end of the slice.
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).expect("load");
    let png = e.render_palette_png(4096).expect("huge cell is clamped");
    assert!(!png.is_empty());
    let huge = vec![0u8; 0x2_0001];
    assert!(
        e.search_memory(&huge).expect("no panic").is_empty(),
        "a pattern larger than WRAM matches nothing"
    );
}

#[test]
fn a_raised_interrupt_stops_a_long_step() {
    use std::sync::atomic::AtomicBool;
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).expect("load");
    let flag = AtomicBool::new(true); // already raised, as a queued pause is
    let executed = e.step_interruptible(50_000_000, &flag).expect("step");
    assert!(
        executed < 50_000_000,
        "a pause raised before the call must still stop it (ran {executed})"
    );
}

#[test]
fn frame_hash_is_deterministic_and_matches_render_frame_rgba() {
    let mut e = Emulator::new();
    assert!(matches!(e.frame_hash(false), Err(ApiError::NoRom)));
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.step_until_frame(1_000_000).unwrap();
    let h = e.frame_hash(false).expect("hash");
    // Pure function of state — stable across calls (the property a
    // cross-arch baseline relies on).
    assert_eq!(h, e.frame_hash(false).unwrap(), "frame_hash must be stable");
    // It is exactly the pinned FNV-1a of the displayed RGBA bytes.
    let rgba = e.render_frame_rgba(false).unwrap();
    assert_eq!(h, fnv1a_64(&rgba));
}

/// fbhash v2 is a pinned function: these values must never change, or
/// every committed manifest baseline silently breaks. (The empty input
/// is the FNV offset basis; the others were computed once by hand.)
#[test]
fn fbhash_v2_is_fnv1a_with_pinned_values() {
    assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
    assert_eq!(fnv1a_64(b"luna"), fnv1a_64(b"luna"));
    // A black 256x224 RGBA frame, the fbhash of a forced-blank capture.
    let black = vec![0u8; 256 * 224 * 4];
    let mut expect: u64 = 0xcbf2_9ce4_8422_2325;
    for _ in 0..black.len() {
        expect = expect.wrapping_mul(0x0000_0100_0000_01b3);
    }
    assert_eq!(fnv1a_64(&black), expect);
}

#[test]
fn input_capture_records_only_changes_keyed_by_frame() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.step_until_frame(1_000_000).unwrap();
    let f0 = e.frame_count().unwrap();

    e.start_input_capture();
    assert!(e.is_capturing_input());

    // Idle baseline (mask 0) at f0 adds nothing; press Start (bit 12)…
    e.set_joypad(0, 0x1000).unwrap();
    // …the same mask again is de-duped (a held button = one entry).
    e.set_joypad(0, 0x1000).unwrap();

    e.step_until_frame(1_000_000).unwrap();
    let f1 = e.frame_count().unwrap();
    e.set_joypad(0, 0).unwrap(); // release P1
    e.set_joypad(1, 0x8000).unwrap(); // P2 presses B

    let entries = e.take_input_capture();
    assert!(!e.is_capturing_input(), "take stops the capture");
    assert_eq!(
        entries,
        vec![
            InputCaptureEntry {
                frame: f0,
                port: 0,
                mask: 0x1000
            },
            InputCaptureEntry {
                frame: f1,
                port: 0,
                mask: 0
            },
            InputCaptureEntry {
                frame: f1,
                port: 1,
                mask: 0x8000
            },
        ]
    );
    // Per-port scripts round-trip into the `--input` replay format.
    assert_eq!(
        input_capture_to_script(&entries, 0),
        format!("{f0}:0x1000,{f1}:0x0000")
    );
    assert_eq!(input_capture_to_script(&entries, 1), format!("{f1}:0x8000"));
}

#[test]
fn input_capture_baseline_captures_held_button_at_start() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.step_until_frame(1_000_000).unwrap();
    let f0 = e.frame_count().unwrap();
    // Hold A *before* recording — the baseline must still capture it.
    e.set_joypad(0, 0x0080).unwrap();
    e.start_input_capture();
    assert_eq!(
        e.take_input_capture(),
        vec![InputCaptureEntry {
            frame: f0,
            port: 0,
            mask: 0x0080
        }]
    );
}

#[test]
fn reset_clears_in_progress_input_capture() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.start_input_capture();
    e.set_joypad(0, 0x1000).unwrap();
    assert!(e.is_capturing_input());
    e.reset().unwrap();
    assert!(!e.is_capturing_input(), "reset drops the capture");
    assert!(e.take_input_capture().is_empty());
}

#[test]
fn a_sym_next_to_the_rom_loads_for_every_front_end() {
    // Issue #67's sidecar used to be a CLI-only nicety: the GUI and the
    // MCP `load_rom` never saw it. It is the API's now.
    let dir = std::env::temp_dir().join(format!("luna_sidecar_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("game.sfc");
    std::fs::write(&rom, demo_lorom()).unwrap();
    std::fs::write(dir.join("game.sym"), "[labels]\n00:8000 main\n").unwrap();

    let mut e = Emulator::new();
    let info = e.load_rom(&rom).unwrap();
    assert_eq!(info.symbols_loaded, Some(1));
    assert_eq!(e.resolve_symbol("main"), Some(0x00_8000));
    let info = e.load_rom_forced(&rom, MapperKind::LoRom).unwrap();
    assert_eq!(info.symbols_loaded, Some(1));

    // A broken sidecar never blocks the ROM.
    std::fs::write(dir.join("game.sym"), "[labels]\nnot a label line\n").unwrap();
    let info = e.load_rom(&rom).unwrap();
    assert!(info.symbols_loaded.is_some() || info.symbols_error.is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn load_rom_forced_from_path_bypasses_autodetect() {
    // Write a ROM to disk and load it with a forced mapper (issue #88) —
    // the path the GUI's Force-mapper menu uses. Proves read + forced
    // parse + core build end-to-end.
    let dir = std::env::temp_dir();
    let path = dir.join("luna_test_forced_load.sfc");
    std::fs::write(&path, demo_lorom()).unwrap();
    let mut e = Emulator::new();
    let info = e
        .load_rom_forced(&path, MapperKind::LoRom)
        .expect("forced LoROM load");
    let _ = std::fs::remove_file(&path);
    assert!(e.has_rom());
    assert_eq!(info.mapper, "LoRom");
    // The forced-loaded core actually runs.
    e.step_until_frame(1_000_000).unwrap();
    assert!(e.frame_count().unwrap() >= 1);
}

#[test]
fn run_until_break_interruptible_stops_on_pause_flag() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    let flag = AtomicBool::new(false);
    // The run holds `e` on this thread; a scoped thread raises the pause
    // flag mid-run (the real front-end model: pause off the emulator lock).
    let out = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            flag.store(true, Ordering::Relaxed);
        });
        e.run_until_break_interruptible(1_000_000_000, &flag)
            .unwrap()
    });
    assert!(out.interrupted, "the pause flag ended the run");
    assert!(out.hit.is_none(), "paused, not a breakpoint hit");
    assert!(
        out.steps > 0 && out.steps < 1_000_000_000,
        "stopped mid-run"
    );
}

#[test]
fn peek_oam_matches_state_oam_full() {
    let mut e = Emulator::new();
    assert!(matches!(e.peek_oam(), Err(ApiError::NoRom)));
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.step_until_frame(1_000_000).unwrap();
    let oam = e.peek_oam().unwrap();
    assert_eq!(oam.len(), 0x220, "544 OAM bytes");
    assert_eq!(oam, e.state().ppu.oam_full, "peek_oam == state oam_full");
}

/// Found by the `load_state` fuzzer: a 27-byte core blob whose length
/// prefix claims exabytes. Unbounded, the decode asked the allocator for
/// them and the process aborted — no panic to catch, so a GUI or MCP
/// server died on a 50-byte file. Every decode layer must refuse it.
#[test]
fn load_state_refuses_a_forged_length_prefix_at_every_layer() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_sram()).unwrap();
    let good = e.save_state().unwrap();
    let forged: Vec<u8> = vec![
        0, 0, 64, 42, 0, 0, 61, 0, 0, 0, 0, 0, 0, 0, 0, 253, 75, 6, 0, 0, 0, 0, 0, 50, 42, 0,
    ];
    // A huge `u64` varint length: `0xFD` then eight bytes.
    let huge = [0xFD, 0x4B, 0x06, 0, 0, 0, 0, 0, 0x32];
    let cfg = bincode::config::standard();
    let (mut bundle, _): (SaveStateBundle, usize) =
        bincode::serde::decode_from_slice(&good, cfg).unwrap();
    bundle.core = forged;
    let core = bincode::serde::encode_to_vec(&bundle, cfg).unwrap();
    let cases = [
        ("container", [&[0x02, 0x00][..], &huge].concat()),
        ("core", core),
        ("mapper", state_with_mapper_blob(&good, huge.to_vec())),
    ];
    for (what, state) in cases {
        assert!(
            matches!(e.load_state(&state), Err(ApiError::SaveState(_))),
            "{what}: a forged length must be a SaveState error"
        );
    }
    // Refused ⇒ the machine still runs, and the genuine state still loads.
    e.step(64).unwrap();
    e.load_state(&good).unwrap();
}

/// A DSP-1 cart with its firmware appended to the dump (noise: any
/// microcode clocks the chip) — a coprocessor machine with no commercial
/// ROM, whose mapper blob is `(base, chip, cycle accumulator)`.
fn demo_dsp1() -> Vec<u8> {
    let mut rom = demo_lorom();
    rom[0x7FC0..0x7FC0 + 21].copy_from_slice(b"SUPER MARIO KART     ");
    rom[0x7FD6] = 0x05;
    let sum: u32 = rom
        .iter()
        .enumerate()
        .filter(|(i, _)| !(0x7FDC..=0x7FDF).contains(i))
        .map(|(_, b)| u32::from(*b))
        .sum();
    let checksum = (sum & 0xFFFF) as u16;
    rom[0x7FDC..0x7FDE].copy_from_slice(&(!checksum).to_le_bytes());
    rom[0x7FDE..0x7FE0].copy_from_slice(&checksum.to_le_bytes());
    rom.extend((0..0x2000u32).map(|i| (i.wrapping_mul(0x9E37_79B1) >> 24) as u8));
    rom
}

/// The length checks were not the whole story: a restored *number* the
/// coprocessor loops or indexes by got in behind an `Ok` and took the
/// machine down later, in `step`. Here the DSP-1's cycle accumulator —
/// one chip instruction per `NTSC_MASTER_HZ` it holds, so a forged one is
/// a hang no `catch_unwind` ends. It must be refused at the door, with the
/// machine untouched and still running. (Each mapper's own tests forge
/// every field it checks.)
#[test]
fn load_state_refuses_a_forged_coprocessor_scalar_and_keeps_running() {
    type Dsp1Blob = (Vec<u8>, Vec<u8>, u64);
    let cfg = bincode::config::standard();
    let mut e = Emulator::new();
    let info = e.load_rom_bytes(demo_dsp1()).unwrap();
    assert_eq!(info.mapper, "Dsp1", "{info:?}");
    e.step(2_000).unwrap();
    assert!(e.dsp1_instructions().unwrap().unwrap() > 0, "chip is live");
    let good = e.save_state().unwrap();

    let (bundle, _): (SaveStateBundle, usize) =
        bincode::serde::decode_from_slice(&good, cfg).unwrap();
    let ((base, chip, acc), _): (Dsp1Blob, usize) =
        bincode::serde::decode_from_slice(&bundle.mapper, cfg).unwrap();
    assert_eq!(
        bincode::serde::encode_to_vec((&base, &chip, acc), cfg).unwrap(),
        bundle.mapper,
        "the mirror re-encodes the blob byte for byte"
    );
    let forged = bincode::serde::encode_to_vec((&base, &chip, u64::MAX / 2), cfg).unwrap();

    match e.load_state(&state_with_mapper_blob(&good, forged)) {
        Err(ApiError::SaveState(msg)) => {
            assert!(msg.contains("mapper: DSP-1 cycle accumulator"), "{msg}");
        }
        other => panic!("expected a SaveState error, got {other:?}"),
    }
    assert_eq!(e.save_state().unwrap(), good, "machine was modified");
    e.step(2_000).unwrap();
    // The genuine state still loads, and round-trips byte for byte.
    e.load_state(&good).unwrap();
    assert_eq!(e.save_state().unwrap(), good);
}

/// `OpenSNES` 2026-09-27: `luna state --input 150:0 --audio-out` kept 16 384
/// samples of the pre-roll and then jumped to frame 150 — the APU queue
/// holds ~0.5 s and drops new samples once full. The script run must hand
/// over the whole stream, whatever frames its events fall on.
#[test]
fn an_input_script_keeps_the_audio_of_its_pre_roll() {
    let run = |events: &str| {
        let mut e = Emulator::new();
        e.load_rom_bytes(demo_lorom_sram()).unwrap();
        let mut script = crate::InputScript::new();
        script.add_pad(0, events).unwrap();
        let mut audio = Vec::new();
        e.run_input_script_with_audio(&mut script, crate::ScriptBound::Frame(90), &mut audio)
            .unwrap();
        // The tail past the last event is short enough for the queue.
        e.step_to_frame_bounded(90, u64::MAX);
        audio.extend(e.drain_audio(usize::MAX).unwrap());
        audio
    };
    let late = run("80:0");
    assert!(
        late.len() > 40_000,
        "90 frames is about 48 000 samples, got {} (the queue caps at 16 384)",
        late.len()
    );
    let spread = run("20:0,85:0");
    assert_eq!(late.len(), spread.len(), "same length");
    assert!(
        late == spread,
        "same stream whatever frames the events fall on"
    );
}

/// The `--dsp-trace` timestamp counts SPC700 cycles. The live stepping
/// path never advanced it, so every event read 0 (audit 2026-10-04, A1).
///
/// The 65C816 asks the IPL to jump to `$0200` (port 1 = 0, ports 2/3 =
/// address, port 0 = `$CC`), where a hand-poked SPC700 program writes
/// MVOLL three times: `MOV $F3,#imm` is 5 cycles with the write on the
/// last one, a `NOP` is 2.
#[test]
fn dsp_trace_timestamps_count_spc_cycles() {
    let cpu = [
        0xA9, 0x00, 0x8D, 0x42, 0x21, // LDA #$00 ; STA $2142
        0xA9, 0x02, 0x8D, 0x43, 0x21, // LDA #$02 ; STA $2143
        0x9C, 0x41, 0x21, // STZ $2141 (0 = execute)
        0xA9, 0xCC, 0x8D, 0x40, 0x21, // LDA #$CC ; STA $2140
        0x80, 0xFE, // BRA self
    ];
    let spc = [
        0x8F, 0x0C, 0xF2, // MOV $F2,#$0C (MVOLL)
        0x8F, 0x11, 0xF3, // MOV $F3,#$11
        0x8F, 0x22, 0xF3, // MOV $F3,#$22   +5
        0x00, 0x00, 0x00, // NOP ×3         +6
        0x8F, 0x33, 0xF3, // MOV $F3,#$33   +5
        0x2F, 0xFE, // BRA self
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&cpu, None)).unwrap();
    e.poke_aram(0x0200, &spc).unwrap();
    e.enable_dsp_trace(16).unwrap();
    e.step(20_000).unwrap();

    let ev = e.take_dsp_trace().unwrap();
    let seen: Vec<(u8, u8)> = ev.iter().map(|w| (w.reg, w.value)).collect();
    assert_eq!(seen, [(0x0C, 0x11), (0x0C, 0x22), (0x0C, 0x33)]);
    assert!(
        ev[0].spc_cycles > 0,
        "the IPL boot alone is hundreds of cycles"
    );
    assert_eq!(ev[1].spc_cycles - ev[0].spc_cycles, 5);
    assert_eq!(ev[2].spc_cycles - ev[1].spc_cycles, 11);
}

/// A `KON` write yields one note per raised bit, with the voice registers
/// read at the write and the PPU frame number on both the note and the
/// raw write event.
#[test]
fn dsp_notes_capture_the_voice_at_key_on_with_the_frame() {
    let cpu = [
        0xA9, 0x00, 0x8D, 0x42, 0x21, // LDA #$00 ; STA $2142
        0xA9, 0x02, 0x8D, 0x43, 0x21, // LDA #$02 ; STA $2143
        0x9C, 0x41, 0x21, // STZ $2141 (0 = execute)
        0xA9, 0xCC, 0x8D, 0x40, 0x21, // LDA #$CC ; STA $2140
        0x80, 0xFE, // BRA self
    ];
    let spc = [
        0x8F, 0x34, 0xF2, 0x8F, 0xA5, 0xF3, // voice 3 SRCN ($34) = $A5
        0x8F, 0x32, 0xF2, 0x8F, 0x21, 0xF3, // PITCHL ($32) = $21
        0x8F, 0x33, 0xF2, 0x8F, 0xFF, 0xF3, // PITCHH ($33) = $FF (14 bits kept)
        0x8F, 0x30, 0xF2, 0x8F, 0x7F, 0xF3, // VOLL = 127
        0x8F, 0x31, 0xF2, 0x8F, 0x80, 0xF3, // VOLR = -128
        0x8F, 0x4C, 0xF2, 0x8F, 0x08, 0xF3, // KON voice 3
        0x2F, 0xFE, // BRA self
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&cpu, None)).unwrap();
    e.poke_aram(0x0200, &spc).unwrap();
    e.enable_dsp_trace(64).unwrap();
    e.step(20_000).unwrap();

    let notes = e.take_dsp_notes().unwrap();
    assert_eq!(notes.len(), 1);
    let n = notes[0];
    assert_eq!(
        (n.voice, n.srcn, n.pitch, n.vol_l, n.vol_r),
        (3, 0xA5, 0x3F21, 127, -128)
    );
    let writes = e.take_dsp_trace().unwrap();
    let kon = writes.iter().find(|w| w.reg == 0x4C).unwrap();
    assert_eq!((kon.frame, kon.spc_cycles), (n.frame, n.spc_cycles));
    assert!(e.take_dsp_notes().unwrap().is_empty(), "drained");
}

/// A driver that writes `PITCH` 10 SPC cycles after `KON` is seen with the
/// new pitch (the voice reads its registers when it really starts), and the
/// note carries `ADSR1`, `ADSR2` and `GAIN`.
#[test]
fn dsp_notes_read_a_pitch_written_after_key_on_and_the_envelope() {
    let cpu = [
        0xA9, 0x00, 0x8D, 0x42, 0x21, // LDA #$00 ; STA $2142
        0xA9, 0x02, 0x8D, 0x43, 0x21, // LDA #$02 ; STA $2143
        0x9C, 0x41, 0x21, // STZ $2141 (0 = execute)
        0xA9, 0xCC, 0x8D, 0x40, 0x21, // LDA #$CC ; STA $2140
        0x80, 0xFE, // BRA self
    ];
    let spc = [
        0x8F, 0x32, 0xF2, 0x8F, 0x10, 0xF3, // PITCHL = $10 (the old note)
        0x8F, 0x35, 0xF2, 0x8F, 0xFE, 0xF3, // ADSR1 = $FE
        0x8F, 0x36, 0xF2, 0x8F, 0xE1, 0xF3, // ADSR2 = $E1
        0x8F, 0x37, 0xF2, 0x8F, 0x5A, 0xF3, // GAIN = $5A
        0x8F, 0x4C, 0xF2, 0x8F, 0x08, 0xF3, // KON voice 3
        0x8F, 0x32, 0xF2, 0x8F, 0x77, 0xF3, // PITCHL = $77, 10 cycles later
        0x2F, 0xFE, // BRA self
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&cpu, None)).unwrap();
    e.poke_aram(0x0200, &spc).unwrap();
    e.enable_dsp_trace(64).unwrap();
    e.step(20_000).unwrap();

    let notes = e.take_dsp_notes().unwrap();
    assert_eq!(notes.len(), 1);
    let n = notes[0];
    assert_eq!(n.pitch, 0x77, "the pitch written after the KON");
    assert_eq!((n.adsr1, n.adsr2, n.gain), (0xFE, 0xE1, 0x5A));
    let writes = e.take_dsp_trace().unwrap();
    let kon = writes.iter().find(|w| w.reg == 0x4C).unwrap();
    let pitch = writes.iter().rfind(|w| w.reg == 0x32).unwrap();
    assert_eq!(pitch.spc_cycles - kon.spc_cycles, 10);
    assert_eq!(n.spc_cycles, kon.spc_cycles, "the KON write's cycle");
    assert!(n.start_spc_cycles > pitch.spc_cycles);
}

/// The state's DMAP of each channel, next to what the bus reads at `$43x0`.
fn dmap_exported_and_read(e: &mut Emulator) -> ([u8; 8], [u8; 8]) {
    let exported = e.state().dma.channels.map(|c| c.params);
    let read =
        std::array::from_fn(|ch| e.peek_memory(0x00, 0x4300 | ((ch as u16) << 4), 1).unwrap()[0]);
    (exported, read)
}

#[test]
fn the_exported_dmap_is_the_byte_the_bus_reads() {
    // `$43x0` is an 8-bit latch: bit 5 has no function and the two
    // increment bits are stored separately, so a value rebuilt from the
    // decoded fields is not the register (`$FF` came out as `$CF`).
    let values: [u8; 8] = [0xFF, 0x20, 0x18, 0x38, 0x00, 0xA9, 0x5F, 0x10];
    let mut code = Vec::new();
    for (ch, v) in values.iter().enumerate() {
        code.extend_from_slice(&[0xA9, *v, 0x8D, (ch as u8) << 4, 0x43]); // LDA #v, STA $43x0
    }
    code.extend_from_slice(&[0x80, 0xFE]); // BRA -2
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();

    // Power-on: every channel register comes up `$FF`.
    let (exported, read) = dmap_exported_and_read(&mut e);
    assert_eq!(read, [0xFF; 8]);
    assert_eq!(exported, read, "power-on");

    e.step(17).unwrap();
    let (exported, read) = dmap_exported_and_read(&mut e);
    assert_eq!(read, values, "the program wrote every channel");
    assert_eq!(exported, read, "after the writes");
}

#[test]
fn checksum_computed_sees_a_byte_the_header_pair_does_not() {
    let mut rom = demo_lorom_with(&[0x80, 0xFE], None);
    let load = |rom: &[u8]| {
        let mut e = Emulator::new();
        e.load_rom_bytes(rom.to_vec()).unwrap()
    };
    let before = load(&rom);
    // One byte changes, the header is left as it was.
    rom[0x100] = rom[0x100].wrapping_add(3);
    let after = load(&rom);
    assert_eq!(after.checksum, before.checksum);
    assert_eq!(after.checksum_valid, before.checksum_valid);
    assert_eq!(
        after.checksum_computed,
        before.checksum_computed.wrapping_add(3)
    );
}

/// A game whose tick takes more than two frames: wait for the NMI, work
/// for about 2.3 frames, wait again. `$8006` waits, `$8007` is the first
/// instruction of the tick, `$8013` the NMI handler.
fn demo_slow_tick() -> Vec<u8> {
    let code = [
        0x78, // 8000 SEI
        0xA9, 0x80, // 8001 LDA #$80
        0x8D, 0x00, 0x42, // 8003 STA $4200
        0xCB, // 8006 WAI
        0xA0, 0x50, // 8007 LDY #$50
        0xA2, 0x00, // 8009 LDX #$00
        0xCA, // 800B DEX
        0xD0, 0xFD, // 800C BNE $800B
        0x88, // 800E DEY
        0xD0, 0xF8, // 800F BNE $8009
        0x80, 0xF3, // 8011 BRA $8006
        0x40, // 8013 RTI
    ];
    demo_lorom_with(&code, Some(0x8013))
}

#[test]
fn the_profile_frame_series_is_the_frame_buckets_and_flags_lag() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_slow_tick()).unwrap();
    e.load_symbols_str("[labels]\n00:8000 main\n00:8006 wait\n00:8007 tick\n00:8013 nmi\n");
    // Past the boot, so every frame of the window has its NMI.
    for _ in 0..2 {
        e.step_until_frame(1_000_000).unwrap();
    }
    e.enable_profile_worst(2).unwrap();
    let mut closed = Vec::new();
    for _ in 0..12 {
        e.step_until_frame(1_000_000).unwrap();
        closed.push(e.state().stats.last_frame);
    }
    let r = e.take_profile().unwrap();
    assert_eq!(r.frame_series.len(), 12, "{:?}", r.frame_series);
    for (f, b) in r.frame_series.iter().zip(&closed) {
        // The series splits a step at the frame edge, as the scheduler's
        // own buckets do: the same numbers, frame by frame.
        assert_eq!(f.total_mclk, b.total, "frame {}", f.frame);
        assert_eq!(f.cpu_mclk, b.cpu_active, "frame {}", f.frame);
        assert_eq!(f.idle_mclk, b.cpu_wai + b.cpu_stp, "frame {}", f.frame);
        assert_eq!(f.refresh_mclk, b.refresh, "frame {}", f.frame);
        assert_eq!(
            f.active_mclk + f.idle_mclk + f.hdma_mclk + f.refresh_mclk,
            f.total_mclk
        );
        assert!(f.nmi, "the NMI is on: {f:?}");
    }
    assert_eq!(r.frame_series[0].frame, 2);
    // The tick spans three frames: two NMIs find the CPU working, the
    // third finds it parked.
    let lag: Vec<bool> = r.frame_series.iter().map(|f| f.lag).collect();
    assert!(lag.windows(3).any(|w| w == [true, true, false]), "{lag:?}");
    assert!(!lag.windows(3).any(|w| w == [true, true, true]), "{lag:?}");
    for f in r.frame_series.iter().filter(|f| !f.lag) {
        assert!(f.idle_mclk > 0, "a frame that waited has headroom: {f:?}");
        // It parked for part of the frame: part of its refresh is idle.
        assert!(
            f.refresh_in_wai_mclk > 0 && f.refresh_in_wai_mclk < f.refresh_mclk,
            "{f:?}"
        );
    }
    // The two heaviest frames, heaviest first, with what ran in them.
    assert_eq!(r.worst_frames.len(), 2);
    assert!(r.worst_frames[0].time.active_mclk >= r.worst_frames[1].time.active_mclk);
    let heaviest = r.frame_series.iter().map(|f| f.active_mclk).max().unwrap();
    assert_eq!(r.worst_frames[0].time.active_mclk, heaviest);
    assert_eq!(r.worst_frames[0].entries[0].symbol, "tick");
    // Without the request, no frame keeps its rows.
    e.enable_profile().unwrap();
    e.step_until_frame(1_000_000).unwrap();
    e.step_until_frame(1_000_000).unwrap();
    assert!(e.take_profile().unwrap().worst_frames.is_empty());
}

#[test]
fn an_interrupt_taken_on_a_watched_instruction_is_not_an_arrival() {
    // A loop that never waits, its first instruction watched, and the
    // NMI on: sooner or later the NMI is taken with the PC standing on
    // the watched instruction, which then runs after the `RTI`. That is
    // one arrival, not two (a game whose tick routine was interrupted
    // on its first instruction counted that tick twice, 2026-10-10).
    // The loop counts its own passes in `$10`/`$11`.
    let code = [
        0x78, // 8000 SEI
        0xA9, 0x80, // 8001 LDA #$80
        0x8D, 0x00, 0x42, // 8003 STA $4200
        0xE6, 0x10, // 8006 INC $10         watched
        0xD0, 0xFC, // 8008 BNE $8006
        0xE6, 0x11, // 800A INC $11
        0x80, 0xF8, // 800C BRA $8006
        0x40, // 800E RTI
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, Some(0x800E)))
        .unwrap();
    let mut arrivals = 0u32;
    e.run_script_watching(
        &mut InputScript::new(),
        ScriptBound::Frame(4),
        &[0x00_8006],
        |_, ev| {
            arrivals += u32::from(ev == WatchEvent::Pc(0));
            false
        },
    )
    .unwrap();
    let passes = e.peek_memory(0x7E, 0x0010, 2).unwrap();
    let passes = u32::from(u16::from_le_bytes([passes[0], passes[1]]));
    assert!(passes > 1000, "the loop ran: {passes}");
    // Every arrival reported was followed by its pass; the last one may
    // still be standing in front of the instruction when the frame ends.
    assert!(
        arrivals == passes || arrivals == passes + 1,
        "{arrivals} arrivals for {passes} passes"
    );
}

/// `NOP`s at `$8000..$8003` and a `BRA` back, an interrupt handler at
/// `$8010` that counts itself in `$10` and returns. `cli` starts the
/// program with `CLI` (the `IRQ` tests) instead of a `NOP`.
fn demo_interrupt_loop(cli: bool) -> Emulator {
    let mut code = vec![0xEA; 0x13];
    code[0] = if cli { 0x58 } else { 0xEA }; // 8000 CLI / NOP
    code[3] = 0x80; // 8003 BRA $8000
    code[4] = 0xFB;
    code[0x10..].copy_from_slice(&[0xE6, 0x10, 0x40]); // 8010 INC $10; 8012 RTI
    let mut rom = demo_lorom_with(&code, Some(0x8010));
    for off in [0x7FEE, 0x7FFE] {
        rom[off] = 0x10;
        rom[off + 1] = 0x80;
    }
    let mut e = Emulator::new();
    e.load_rom_bytes(rom).unwrap();
    // Park the PC on the watched instruction, nothing pending.
    assert!(e.run_until_pc(0x00_8001, 10).unwrap());
    e
}

fn handler_runs(e: &mut Emulator) -> u8 {
    e.peek_memory(0x7E, 0x0010, 1).unwrap()[0]
}

/// The deterministic form of the guard in `run_to_pc_or_frame`: with an
/// NMI latched, the PC standing on the watched instruction is not an
/// arrival; the entry and the `RTI` run first.
#[test]
fn an_interrupt_taken_before_the_watched_instruction_is_not_an_arrival() {
    let mut e = demo_interrupt_loop(false);
    e.snes.as_mut().unwrap().cpu.trigger_nmi();
    let stop = e.run_to_pc_or_frame(&[0x00_8001], 20, false).unwrap();
    assert_eq!(stop, PcStop::Pc(0));
    assert_eq!(
        handler_runs(&mut e),
        1,
        "the handler ran before the arrival"
    );
    assert_eq!(e.cpu_state().unwrap().pc, 0x8001);
}

/// Control: nothing latched, the arrival is immediate.
#[test]
fn an_interrupt_taken_control_without_a_latch_stops_at_once() {
    let mut e = demo_interrupt_loop(false);
    let stop = e.run_to_pc_or_frame(&[0x00_8001], 20, false).unwrap();
    assert_eq!(stop, PcStop::Pc(0));
    assert_eq!(handler_runs(&mut e), 0);
    assert_eq!(e.cpu_state().unwrap().pc, 0x8001);
}

/// Three laps with one NMI forced before the first call: three stops.
#[test]
fn an_interrupt_taken_does_not_add_an_arrival_over_three_laps() {
    let mut e = demo_interrupt_loop(false);
    e.snes.as_mut().unwrap().cpu.trigger_nmi();
    let mut stops = 0;
    let mut skip = false;
    for _ in 0..3 {
        let stop = e.run_to_pc_or_frame(&[0x00_8001], 20, skip).unwrap();
        assert_eq!(stop, PcStop::Pc(0));
        stops += 1;
        if stops == 1 {
            assert_eq!(handler_runs(&mut e), 1, "taken before the first arrival");
        }
        skip = true;
    }
    assert_eq!(stops, 3);
    assert_eq!(handler_runs(&mut e), 1, "the one forced NMI, taken once");
}

/// The same for a latched IRQ (`I` clear, IRQ vector to the handler).
#[test]
fn an_interrupt_taken_as_an_irq_before_the_watched_instruction_is_not_an_arrival() {
    let mut e = demo_interrupt_loop(true);
    assert!(e.cpu_state().unwrap().p & 0x04 == 0, "I is clear");
    e.snes.as_mut().unwrap().cpu.trigger_irq();
    let stop = e.run_to_pc_or_frame(&[0x00_8001], 20, false).unwrap();
    assert_eq!(stop, PcStop::Pc(0));
    assert_eq!(
        handler_runs(&mut e),
        1,
        "the handler ran before the arrival"
    );
    assert_eq!(e.cpu_state().unwrap().pc, 0x8001);
}

/// `NOP`; `NOP`; `BRA` loop at `$8006` with the NMI enabled by the program
/// and a handler at `$8010` that counts itself in `$10`.
fn demo_nmi_loop(nmi_on: bool) -> Emulator {
    let mut code = vec![0xEA; 0x13];
    code[..9].copy_from_slice(&[
        0x78, // 8000 SEI
        0xA9,
        if nmi_on { 0x80 } else { 0x00 }, // 8001 LDA #nmi
        0x8D,
        0x00,
        0x42, // 8003 STA $4200
        0xEA, // 8006 NOP     watched
        0x80,
        0xFD, // 8007 BRA $8006
    ]);
    code[0x10..].copy_from_slice(&[0xE6, 0x10, 0x40]); // 8010 INC $10; RTI
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, Some(0x8010)))
        .unwrap();
    e
}

/// An injected NMI is taken before the next instruction, once.
#[test]
fn an_injected_nmi_is_taken_at_the_next_boundary() {
    let mut e = demo_nmi_loop(true);
    assert!(e.run_until_pc(0x00_8006, 100).unwrap());
    let out = e.inject_interrupt(InterruptKind::Nmi).unwrap();
    assert!(out.delivered && out.reason.is_none(), "{out:?}");
    assert_eq!(handler_runs(&mut e), 0, "nothing runs at the injection");
    e.step(3).unwrap();
    assert_eq!(handler_runs(&mut e), 1, "taken once");
    // RDNMI is raised, as by a real edge; the liveness counters are not.
    let snes = e.snes.as_ref().unwrap();
    assert!(snes.cpu_regs.nmi_flag);
    assert_eq!(snes.nmis_serviced, 0);
}

/// With `NMITIMEN.7` clear nothing is injected, and the reason says so.
#[test]
fn an_nmi_is_refused_while_nmitimen_bit_7_is_clear() {
    let mut e = demo_nmi_loop(false);
    assert!(e.run_until_pc(0x00_8006, 100).unwrap());
    let out = e.inject_interrupt(InterruptKind::Nmi).unwrap();
    assert!(!out.delivered, "{out:?}");
    assert!(out.reason.unwrap().contains("NMITIMEN.7 clear"));
    e.step(3).unwrap();
    assert_eq!(handler_runs(&mut e), 0);
}

/// An IRQ follows the I flag.
#[test]
fn an_injected_irq_follows_the_i_flag() {
    let mut masked = demo_interrupt_loop(false);
    let out = masked.inject_interrupt(InterruptKind::Irq).unwrap();
    assert!(!out.delivered, "{out:?}");
    assert!(out.reason.unwrap().contains("I flag set"));
    masked.step(4).unwrap();
    assert_eq!(handler_runs(&mut masked), 0);

    let mut open = demo_interrupt_loop(true);
    assert!(open.cpu_state().unwrap().p & 0x04 == 0, "I is clear");
    let out = open.inject_interrupt(InterruptKind::Irq).unwrap();
    assert!(out.delivered, "{out:?}");
    open.step(3).unwrap();
    assert_eq!(handler_runs(&mut open), 1);
}

/// `inject_interrupt_at` runs to the N-th arrival and injects before it.
#[test]
fn the_interrupt_lands_before_the_nth_arrival() {
    let never = std::sync::atomic::AtomicBool::new(false);
    let mut e = demo_nmi_loop(true);
    let found = e
        .inject_interrupt_at(InterruptKind::Nmi, 0x00_8006, 3, 1, &never)
        .unwrap();
    assert!(found.reached && found.hits_seen == 3, "{found:?}");
    assert!(found.outcome.unwrap().delivered);
    assert_eq!(e.cpu_state().unwrap().pc, 0x8006, "before the instruction");
    assert_eq!(handler_runs(&mut e), 0);
    e.step(3).unwrap();
    assert_eq!(handler_runs(&mut e), 1);

    // An arrival that never comes is reported, not injected.
    let mut e = demo_nmi_loop(true);
    let found = e
        .inject_interrupt_at(InterruptKind::Nmi, 0x00_9000, 1, 1, &never)
        .unwrap();
    assert!(!found.reached && found.outcome.is_none(), "{found:?}");
}

/// A frame boundary falling exactly on the watched instruction must
/// neither lose nor double its arrival: the `Frame` stop pre-empts the
/// `Pc` stop on the same boundary, and the arrival is reported by the next
/// call. `INC $10` is watched; at the k-th arrival it has run k-1 times.
#[test]
fn a_frame_boundary_on_the_watched_instruction_neither_loses_nor_doubles_it() {
    let mut coincided = 0u32;
    for nops in 0u8..=4 {
        let mut code = vec![0xE6, 0x10]; // 8000 INC $10     watched
        code.extend(std::iter::repeat_n(0xEA, usize::from(nops)));
        code.extend([0x80, 0xFC - nops]); // BRA $8000
        let mut e = Emulator::new();
        e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
        let (mut arrivals, mut frames) = (0u32, 0u32);
        let mut failure = None;
        e.run_script_watching(
            &mut InputScript::new(),
            ScriptBound::Frame(40),
            &[0x00_8000],
            |e, ev| {
                match ev {
                    WatchEvent::Pc(_) => {
                        arrivals += 1;
                        let seen = e.peek_memory(0x7E, 0x0010, 1).unwrap()[0];
                        if u32::from(seen) != (arrivals - 1) % 256 && failure.is_none() {
                            failure = Some(format!(
                                "nops={nops}: arrival k={arrivals} saw $10={seen}, frame event {frames}"
                            ));
                        }
                    }
                    WatchEvent::Frame => {
                        frames += 1;
                        if e.cpu_state().unwrap().pc == 0x8000 {
                            coincided += 1;
                        }
                    }
                }
                false
            },
        )
        .unwrap();
        assert_eq!(failure, None);
        assert!(arrivals > 1000, "nops={nops}: the loop ran, {arrivals}");
        assert!(frames >= 39, "nops={nops}: {frames} frame events");
    }
    assert!(coincided > 0, "no frame boundary fell on the watched PC");
    eprintln!("frame boundaries on the watched PC: {coincided}");
}

#[test]
fn a_watched_pc_is_reached_once_per_pass_and_frames_keep_the_script() {
    let run = |pc: u32| {
        let mut e = Emulator::new();
        e.load_rom_bytes(demo_slow_tick()).unwrap();
        let mut script = InputScript::new();
        script.add_pad(0, "3:0x1000").unwrap();
        let (mut hits, mut frames) = (Vec::new(), 0u64);
        let stopped = e
            .run_script_watching(&mut script, ScriptBound::Frame(12), &[pc], |e, ev| {
                match ev {
                    WatchEvent::Pc(0) => {
                        let st = e.cpu_state().unwrap();
                        assert_eq!(st.pc, 0x8007, "stopped before the instruction ran");
                        hits.push(e.frame_count().unwrap());
                    }
                    WatchEvent::Pc(i) => panic!("one PC watched, got index {i}"),
                    WatchEvent::Frame => frames += 1,
                }
                false
            })
            .unwrap();
        assert!(!stopped, "the frame bound ended the run");
        assert_eq!(e.frame_count().unwrap(), 12);
        assert_eq!(frames, 12);
        assert_eq!(
            script.next_frame(),
            None,
            "the press of frame 3 was applied"
        );
        hits
    };
    let hits = run(0x00_8007);
    // The CPU parks in `WAI` right before `$8007` for most of a frame:
    // that is one arrival per tick, not one per parked step. A tick takes
    // three frames.
    assert!((3..=5).contains(&hits.len()), "{hits:?}");
    assert!(hits.windows(2).all(|w| w[1] - w[0] == 3), "{hits:?}");
    // A `FastROM` label names the same instruction through its mirror.
    assert_eq!(run(0x80_8007), hits);

    // Ending on the second arrival: the callback says stop.
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_slow_tick()).unwrap();
    let mut seen = 0;
    let stopped = e
        .run_script_watching(
            &mut InputScript::new(),
            ScriptBound::Frame(100),
            &[0x00_8007],
            |_, ev| {
                seen += u32::from(ev == WatchEvent::Pc(0));
                seen == 2
            },
        )
        .unwrap();
    assert!(stopped);
    assert_eq!(e.frame_count().unwrap(), hits[1]);
    assert_eq!(e.cpu_state().unwrap().pc, 0x8007);
    // A second call from that stop does not report the same arrival
    // again: the next one is a whole tick later.
    let stopped = e
        .run_script_watching(
            &mut InputScript::new(),
            ScriptBound::Frame(100),
            &[0x00_8007],
            |_, ev| ev == WatchEvent::Pc(0),
        )
        .unwrap();
    assert!(stopped);
    assert_eq!(e.frame_count().unwrap(), hits[2]);
    // An instruction budget bounds it too, and a PC never executed is
    // simply not reached.
    let stopped = e
        .run_script_watching(
            &mut InputScript::new(),
            ScriptBound::Steps(5_000),
            &[0x00_9999],
            |_, ev| matches!(ev, WatchEvent::Pc(_)),
        )
        .unwrap();
    assert!(!stopped);
}

#[test]
fn an_n_plus_k_press_lands_k_frames_after_its_arrival_once() {
    // `demo_slow_tick` reaches `$8007` once every three frames. `2+2`
    // presses Start two frames after the second arrival, `2+4` lets go
    // two frames later; the third arrival does not replay them.
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_slow_tick()).unwrap();
    let mut script = InputScript::new();
    script.add_pad(0, "2+2:0x1000,2+4:0").unwrap();
    script.set_clock_pc(0x00_8007);
    let (mut arrivals, mut held) = (Vec::new(), Vec::new());
    e.run_script_watching(
        &mut script,
        ScriptBound::Frame(15),
        &[0x00_8007],
        |e, ev| {
            let frame = e.frame_count().unwrap();
            match ev {
                WatchEvent::Pc(_) => arrivals.push(frame),
                WatchEvent::Frame => {
                    if e.joypad(0).unwrap() == 0x1000 {
                        held.push(frame);
                    }
                }
            }
            false
        },
    )
    .unwrap();
    assert!(arrivals.len() >= 3, "{arrivals:?}");
    // The press is set as frame `arrival + 2` starts and released as
    // `arrival + 4` starts: it is held through frames `arrival + 2` and
    // `arrival + 3`. A frame event comes once its frame is complete, the
    // counter already on the next one.
    let second = arrivals[1];
    assert_eq!(held, vec![second + 3, second + 4], "arrivals {arrivals:?}");

    // A run by frame cannot count arrivals: the script is refused.
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_slow_tick()).unwrap();
    let mut script = InputScript::new();
    script.add_pad(0, "2+2:0x1000").unwrap();
    let err = e
        .run_input_script(&mut script, ScriptBound::Frame(5))
        .unwrap_err();
    assert!(err.to_string().contains("`2+2`"), "{err}");
    assert!(
        crate::input::parse_pad_script("2+2:1").is_err(),
        "the plain grammar has no `N+K`"
    );
}

#[test]
fn a_step_longer_than_a_frame_is_split_across_the_series() {
    // A 64 KB DMA to VRAM is one CPU step of 524 288 master clocks, about
    // a frame and a half. Started two thirds into frame 0, it covers
    // frame 1 entirely and ends in frame 2. Each frame of the series must
    // still be one frame long, with its own share of the burst.
    let code = [
        0x18, 0xFB, 0xC2, 0x10, // CLC ; XCE ; REP #$10
        0xA2, 0x00, 0x1C, 0xCA, 0xD0, 0xFD, // LDX #$1C00 ; DEX ; BNE -3
        0xA9, 0x01, 0x8D, 0x00, 0x43, // LDA #$01 ; STA $4300
        0xA9, 0x18, 0x8D, 0x01, 0x43, // LDA #$18 ; STA $4301
        0xA2, 0x00, 0x80, 0x8E, 0x02, 0x43, // LDX #$8000 ; STX $4302
        0xA9, 0x00, 0x8D, 0x04, 0x43, // LDA #$00 ; STA $4304
        0xA2, 0x00, 0x00, 0x8E, 0x05, 0x43, // LDX #$0000 ; STX $4305 (64 KB)
        0xA9, 0x01, 0x8D, 0x0B, 0x42, // LDA #$01 ; STA $420B
        0x80, 0xFE, // BRA -2
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.enable_profile().unwrap();
    while e.frame_count().unwrap() < 5 {
        e.step_until_frame(1_000_000).unwrap();
    }
    let r = e.take_profile().unwrap();
    let frames: Vec<u64> = r.frame_series.iter().map(|f| f.frame).collect();
    assert_eq!(frames, [0, 1, 2, 3, 4], "no frame skipped");
    let frame_len = 262 * 1364;
    for f in &r.frame_series[1..] {
        assert!(f.total_mclk.abs_diff(frame_len) <= 48, "{f:?}");
    }
    let whole = &r.frame_series[1];
    assert_eq!(whole.cpu_mclk, 0, "the CPU is halted all frame: {whole:?}");
    assert_eq!(whole.dma_mclk, whole.total_mclk, "{whole:?}");
    assert!(r.frame_series[0].dma_mclk > 0 && r.frame_series[2].dma_mclk > 0);
    assert_eq!(r.frame_series[3].dma_mclk, 0);
    // The scheduler's own buckets agree: the last frame it closed.
    let last = e.state().stats.last_frame;
    assert_eq!(r.frame_series[4].total_mclk, last.total);
    let dma: u64 = r.frame_series.iter().map(|f| f.dma_mclk).sum();
    assert!((0x1_0000 * 8..0x1_0000 * 8 + 200).contains(&dma), "{dma}");
}

/// The 5A22 builds a product one bit per CPU cycle over eight (ares
/// `aluEdge`, Mesen2 `AluMulDiv::Run`): a read that comes too early gets
/// the value in progress, and a routine that waits too little fails here
/// as it does on the console.
#[test]
fn a_product_read_too_early_is_the_one_in_progress() {
    #[rustfmt::skip]
    let code = [
        0xA9, 0xFF, 0x8D, 0x02, 0x42,       // LDA #$FF ; STA $4202
        0x8D, 0x03, 0x42,                   // STA $4203
        0xAD, 0x16, 0x42, 0x85, 0x10,       // LDA $4216 ; STA $10   3 cycles in
        0xA9, 0xFF, 0x8D, 0x03, 0x42,       // LDA #$FF ; STA $4203
        0xEA,                               // NOP
        0xAD, 0x16, 0x42, 0x85, 0x11,       // LDA $4216 ; STA $11   5 cycles in
        0xA9, 0xFF, 0x8D, 0x03, 0x42,       // LDA #$FF ; STA $4203
        0xEA, 0xEA, 0xEA,                   // NOP x3
        0xAD, 0x16, 0x42, 0x85, 0x12,       // LDA $4216 ; STA $12   9 cycles in
        0xAD, 0x17, 0x42, 0x85, 0x13,       // LDA $4217 ; STA $13
        0xDB,                               // STP
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.step(64).unwrap();
    // 0xFF x 0xFF after 3, 5 and 8 cycles: $06F9, $1EE1, $FE01.
    assert_eq!(
        e.peek_memory(0x7E, 0x0010, 4).unwrap(),
        [0xF9, 0xE1, 0x01, 0xFE]
    );
}

#[test]
fn every_memory_kind_answers_by_name_without_side_effects() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_sram()).unwrap();
    let kinds: Vec<MemoryKind> = e
        .memory_kinds()
        .unwrap()
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    assert!(kinds.contains(&MemoryKind::SnesSaveRam) && kinds.contains(&MemoryKind::SnesPrgRom));
    assert!(
        !kinds.contains(&MemoryKind::Sa1InternalRam) && !kinds.contains(&MemoryKind::DspProgramRom)
    );
    assert_eq!(e.memory_size(MemoryKind::SnesSaveRam).unwrap(), 0x2000);
    assert_eq!(
        MemoryKind::from_name("snesWorkRam"),
        Some(MemoryKind::SnesWorkRam)
    );

    // A bus address resolves to the memory behind it.
    let at = |e: &Emulator, a: u32| e.absolute_address(a).unwrap().map(|l| (l.kind, l.offset));
    assert_eq!(at(&e, 0x80_1234), Some((MemoryKind::SnesWorkRam, 0x1234)));
    assert_eq!(at(&e, 0x7F_0010), Some((MemoryKind::SnesWorkRam, 0x1_0010)));
    assert_eq!(
        at(&e, 0x01_8000),
        Some((MemoryKind::SnesPrgRom, 0x8000 % 0x8000))
    );
    assert_eq!(at(&e, 0x00_8123), Some((MemoryKind::SnesPrgRom, 0x123)));
    assert_eq!(at(&e, 0x70_0005), Some((MemoryKind::SnesSaveRam, 5)));
    assert_eq!(at(&e, 0x00_2100), Some((MemoryKind::SnesRegister, 0x2100)));
    assert_eq!(at(&e, 0xBF_4300), Some((MemoryKind::SnesRegister, 0x4300)));
    assert_eq!(at(&e, 0x40_2100), None, "not a system bank");

    // Writes through the bus land in the memory behind it, ROM included.
    assert_eq!(
        e.write_memory(MemoryKind::SnesMemory, 0x00_0100, &[1, 2])
            .unwrap(),
        2
    );
    assert_eq!(
        e.read_memory(MemoryKind::SnesWorkRam, 0x100, 2).unwrap(),
        [1, 2]
    );
    e.write_memory(MemoryKind::SnesPrgRom, 0x10, &[0xAB])
        .unwrap();
    assert_eq!(
        e.read_memory(MemoryKind::SnesMemory, 0x80_8010, 1).unwrap(),
        [0xAB]
    );
    e.write_memory(MemoryKind::SnesMemory, 0x70_0000, &[0x5A])
        .unwrap();
    assert_eq!(e.sram()[0], 0x5A);
    // A register reads 0 and is not written; an unmapped address reads $FF.
    assert_eq!(
        e.write_memory(MemoryKind::SnesMemory, 0x00_2100, &[0x0F])
            .unwrap(),
        0
    );
    assert_eq!(
        e.read_memory(MemoryKind::SnesMemory, 0x00_2100, 1).unwrap(),
        [0]
    );
    assert_eq!(
        e.read_memory(MemoryKind::SnesMemory, 0x40_0000, 1).unwrap(),
        [0xFF]
    );

    // The PPU and APU memories.
    for kind in [
        MemoryKind::SnesVideoRam,
        MemoryKind::SnesSpriteRam,
        MemoryKind::SnesCgRam,
        MemoryKind::SpcRam,
    ] {
        e.write_memory(kind, 0x1F, &[0x3C]).unwrap();
        assert_eq!(e.read_memory(kind, 0x1F, 1).unwrap(), [0x3C], "{kind:?}");
    }
    assert_eq!(e.peek_vram(0x1F, 1).unwrap(), [0x3C]);
    // The IPL ROM covers the top page of the SPC bus at power-on, not ARAM.
    e.write_memory(MemoryKind::SpcRam, 0xFFC0, &[0x00]).unwrap();
    let ipl = e.read_memory(MemoryKind::SpcRom, 0, 1).unwrap();
    assert_eq!(
        e.read_memory(MemoryKind::SpcMemory, 0xFFC0, 1).unwrap(),
        ipl
    );
    assert_ne!(ipl, [0x00]);

    // Ranges past the end are refused; the buses wrap.
    assert!(e.read_memory(MemoryKind::SnesCgRam, 0x1FF, 2).is_err());
    assert!(e.read_memory(MemoryKind::SpcRam, 0xFFFF, 2).is_err());
    assert_eq!(
        e.read_memory(MemoryKind::SpcMemory, 0xFFFF, 2)
            .unwrap()
            .len(),
        2
    );
    assert!(e.read_memory(MemoryKind::GsuWorkRam, 0, 1).is_err());
}

#[test]
fn dsp1_memories_read_as_little_endian_words() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_dsp1()).unwrap();
    let fw: Vec<u8> = (0..6u32)
        .map(|i| (i.wrapping_mul(0x9E37_79B1) >> 24) as u8)
        .collect();
    assert_eq!(e.memory_size(MemoryKind::DspProgramRom).unwrap(), 2048 * 3);
    assert_eq!(e.memory_size(MemoryKind::DspDataRam).unwrap(), 256 * 2);
    // The firmware's first program word, 3 bytes little-endian.
    assert_eq!(
        e.read_memory(MemoryKind::DspProgramRom, 0, 3).unwrap(),
        fw[..3]
    );
    e.write_memory(MemoryKind::DspDataRam, 2, &[0x34, 0x12])
        .unwrap();
    assert_eq!(
        e.read_memory(MemoryKind::DspDataRam, 2, 2).unwrap(),
        [0x34, 0x12]
    );
}

#[test]
fn expressions_read_the_live_machine() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.set_cpu_register("a", 0x1234).unwrap();
    e.set_cpu_register("x", 7).unwrap();
    e.write_memory(MemoryKind::SnesWorkRam, 0x0107, &[0x99, 0x88])
        .unwrap();
    e.load_symbols_str("[labels]\n7e:0100 table\n00:8000 main\n");
    let snes = |t: &str| e.evaluate(t, ExprCpu::Snes).unwrap();
    assert_eq!(snes("a").value, 0x1234);
    assert_eq!(snes("[table + x]").value, 0x99);
    assert_eq!(snes("{table+x} == $8899").value, 1);
    assert_eq!(snes("{table+x} == $8899").kind, ExprKind::Boolean);
    assert_eq!(snes("main").value, 0x8000);
    assert_eq!(snes(":main").value, 0, "LoROM $00:8000 is ROM offset 0");
    assert_eq!(snes(":$7E0107").value, 0x107);
    assert_eq!(snes("[$2100]").value, 0, "a register peeks as 0");
    assert_eq!(snes("nolabel").kind, ExprKind::Invalid);
    assert_eq!(snes("oppc == pc").value, 1);
    assert!(snes("frame >= 0 && scanline < 262").holds());

    // The SPC700 sees its own registers and memory; a CPU-bus label is out
    // of its reach.
    e.write_memory(MemoryKind::SpcRam, 0x0042, &[0x5A]).unwrap();
    let spc = |t: &str| e.evaluate(t, ExprCpu::Spc).unwrap();
    assert_eq!(spc("[$42]").value, 0x5A);
    assert_eq!(spc("pc").value, i64::from(e.spc700_state().unwrap().pc));
    assert_eq!(spc("main").kind, ExprKind::OutOfScope);
    assert_eq!(
        spc("scanline").kind,
        ExprKind::Invalid,
        "no PPU token on the SPC700"
    );
    // The IPL ROM is mapped at power-on: `:$FFC0` is its first byte.
    assert_eq!(spc(":$FFC0").value, 0);
    assert_eq!(
        spc("[$FFC0]").value,
        i64::from(e.read_memory(MemoryKind::SpcRom, 0, 1).unwrap()[0])
    );
}

#[test]
fn breakpoint_conditions_and_marks_decide_the_stop() {
    // 8000 LDX #0 ; 8002 INX ; 8003 STX $10 ; 8005 BRA $8002 (8-bit X).
    let code = [0xA2, 0x00, 0xE8, 0x86, 0x10, 0x80, 0xFB];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    let x = |e: &Emulator| e.cpu_state().unwrap().x & 0xFF;

    // An exec breakpoint fires only when its condition holds, before the
    // instruction runs.
    let id = e.bp_add_exec(0x00_8003, None).unwrap();
    assert!(e.bp_set_condition(id, Some("x == 5")).unwrap());
    let out = e.run_until_break(10_000).unwrap();
    assert_eq!(out.hit.map(|h| h.id), Some(id));
    assert_eq!(x(&e), 5);
    assert_eq!(
        e.evaluate("[$10]", ExprCpu::Snes).unwrap().value,
        4,
        "STX not run yet"
    );
    let info = &e.bp_list().unwrap()[0];
    assert_eq!(
        (info.hit_count, info.condition.as_deref()),
        (1, Some("x == 5"))
    );
    e.bp_clear().unwrap();

    // A watchpoint's condition sees the byte written.
    let w = e
        .bp_add_mem(0x7E_0010, 0x7E_0010, false, true, true, None)
        .unwrap();
    e.bp_set_condition(w, Some("value == 9 && iswrite"))
        .unwrap();
    let out = e.run_until_break(10_000).unwrap();
    let hit = out.hit.unwrap();
    assert_eq!((hit.id, hit.value), (w, Some(9)));
    assert_eq!(x(&e), 9);
    e.bp_clear().unwrap();

    // A mark never stops the run but counts its firings.
    let m = e.bp_add_exec(0x00_8002, None).unwrap();
    e.bp_set_mark(m, true).unwrap();
    let out = e.run_until_break(300).unwrap();
    assert!(out.hit.is_none());
    assert_eq!(out.steps, 300);
    assert!(e.bp_list().unwrap()[0].hit_count >= 99, "{:?}", e.bp_list());
    assert!(e.bp_list().unwrap()[0].mark);
    e.bp_clear().unwrap();

    // A condition that cannot be computed never fires; one that does not
    // parse is refused.
    let z = e.bp_add_exec(0x00_8003, None).unwrap();
    e.bp_set_condition(z, Some("1 / (x - x)")).unwrap();
    assert!(e.run_until_break(2_000).unwrap().hit.is_none());
    assert!(
        e.bp_set_condition(z, Some("x ==")).is_ok(),
        "Mesen2 accepts a trailing operator"
    );
    assert!(e.bp_set_condition(z, Some("x = 1")).is_err());
    assert!(!e.bp_set_condition(999, Some("1")).unwrap(), "unknown id");
    // Clearing the condition makes it plain again.
    e.bp_set_condition(z, None).unwrap();
    assert_eq!(e.run_until_break(2_000).unwrap().hit.map(|h| h.id), Some(z));
}

#[test]
fn break_sources_stop_on_opcodes_interrupts_and_scanlines() {
    // 8000 LDA #$80 ; 8002 STA $4200 (NMI on) ; 8005 NOP ; 8006 WDM #$00 ;
    // 8008 BRA $8005 ; 8010 RTI (NMI handler).
    let mut code = vec![0xA9, 0x80, 0x8D, 0x00, 0x42, 0xEA, 0x42, 0x00, 0x80, 0xFB];
    code.resize(0x10, 0xEA);
    code.push(0x40);
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, Some(0x8010)))
        .unwrap();
    let pc = |e: &Emulator| {
        let c = e.cpu_state().unwrap();
        (u32::from(c.pb) << 16) | u32::from(c.pc)
    };

    e.set_break_sources(BreakSources {
        wdm: true,
        ..BreakSources::default()
    });
    let hit = e.run_until_break(1_000).unwrap().hit.unwrap();
    assert_eq!(
        (hit.kind, hit.id, hit.pc),
        (BreakKind::Wdm, BREAK_SOURCE_ID, 0x00_8006)
    );
    assert_eq!(pc(&e), 0x00_8006, "before the WDM runs");
    // Resuming moves past it, to the next one.
    let hit = e.run_until_break(1_000).unwrap().hit.unwrap();
    assert_eq!(hit.pc, 0x00_8006);

    e.set_break_sources(BreakSources {
        nmi: true,
        ..BreakSources::default()
    });
    let hit = e.run_until_break(2_000_000).unwrap().hit.unwrap();
    assert_eq!(hit.kind, BreakKind::Nmi);
    assert_eq!(pc(&e), 0x00_8010, "on the handler's first instruction");
    assert_eq!(e.bp_list().unwrap().len(), 0, "no registry entry was made");

    e.set_break_sources(BreakSources {
        scanline: Some(100),
        ..BreakSources::default()
    });
    let hit = e.run_until_break(2_000_000).unwrap().hit.unwrap();
    assert_eq!(hit.kind, BreakKind::Scanline);
    assert_eq!(e.beam().unwrap().0, 100);

    e.set_break_sources(BreakSources::default());
    assert!(e.run_until_break(5_000).unwrap().hit.is_none(), "all off");
}

#[test]
fn step_kinds_move_like_mesen2_steps() {
    // 8000 JSR $8010 ; 8003 NOP ; 8004 BRA $8003
    // 8010 LDA #1 ; 8012 JSR $8020 ; 8015 RTS ; 8020 RTS
    let mut code = vec![0x20, 0x10, 0x80, 0xEA, 0x80, 0xFD];
    code.resize(0x10, 0xEA);
    code.extend([0xA9, 0x01, 0x20, 0x20, 0x80, 0x60]);
    code.resize(0x20, 0xEA);
    code.push(0x60);
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    let pc = |e: &Emulator| e.cpu_state().unwrap().pc;
    let fresh = |e: &mut Emulator| {
        e.reset().unwrap();
        assert_eq!(pc(e), 0x8000);
    };

    fresh(&mut e);
    let out = e.step_kind(StepKind::Over, 1_000).unwrap();
    assert_eq!(out.hit.map(|h| h.kind), Some(BreakKind::Step));
    assert_eq!(
        (pc(&e), out.steps),
        (0x8003, 5),
        "the whole call, nested one included"
    );

    fresh(&mut e);
    e.step_kind(StepKind::Into, 1_000).unwrap();
    assert_eq!(pc(&e), 0x8010);
    let out = e.step_kind(StepKind::Out, 1_000).unwrap();
    assert_eq!(
        (pc(&e), out.steps),
        (0x8003, 4),
        "out of $8010, past the nested call"
    );
    // Over a plain instruction is one instruction.
    e.step_kind(StepKind::Over, 1_000).unwrap();
    assert_eq!(pc(&e), 0x8004);

    let out = e.step_kind(StepKind::Instructions(7), 1_000).unwrap();
    assert_eq!(out.steps, 7);
    let line = e.beam().unwrap().0;
    e.step_kind(StepKind::Scanline, 100_000).unwrap();
    assert_eq!(e.beam().unwrap().0, line + 1);
    let frame = e.frame_count().unwrap();
    e.step_kind(StepKind::Frames(2), 1_000_000).unwrap();
    assert_eq!(e.frame_count().unwrap(), frame + 2);

    // A breakpoint inside the call stops a step over first.
    fresh(&mut e);
    let id = e.bp_add_exec(0x00_8020, None).unwrap();
    let out = e.step_kind(StepKind::Over, 1_000).unwrap();
    assert_eq!(out.hit.map(|h| h.id), Some(id));
    // A budget too short ends with no hit.
    e.bp_clear().unwrap();
    fresh(&mut e);
    assert!(e.step_kind(StepKind::Frames(5), 10).unwrap().hit.is_none());
}

#[test]
fn spc700_breakpoints_freeze_it_at_the_instruction_start() {
    // The IPL ROM clears page zero with `DEC X` at $FFC6 from X = $EF,
    // then waits at $FFCF for the CPU's $CC.
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    let spc_x = |e: &Emulator| e.evaluate("x", ExprCpu::Spc).unwrap().value;

    let id = e.bp_add_spc_exec(0xFFC6, None).unwrap();
    e.bp_set_condition(id, Some("x == $80")).unwrap();
    let hit = e.run_until_break(100_000).unwrap().hit.unwrap();
    assert_eq!(
        (hit.kind, hit.cpu, hit.id, hit.pc),
        (BreakKind::Exec, BreakCpu::Spc, id, 0xFFC6)
    );
    assert_eq!(
        e.spc700_state().unwrap().pc,
        0xFFC6,
        "at the start of the instruction"
    );
    assert_eq!(spc_x(&e), 0x80);
    assert_eq!(e.bp_list().unwrap()[0].cpu, BreakCpu::Spc);
    assert_eq!(e.bp_list().unwrap()[0].hit_count, 1);
    // A plain step lets it run on: the breakpoint is not armed outside a
    // breakpoint run.
    e.step(200).unwrap();
    assert!(spc_x(&e) < 0x80, "x = {:#x}", spc_x(&e));
    // Resuming a breakpoint run moves past the stop to the next match.
    e.bp_set_condition(id, Some("x == $10")).unwrap();
    e.run_until_break(100_000).unwrap().hit.unwrap();
    assert_eq!(spc_x(&e), 0x10);
    e.bp_clear().unwrap();

    // The wait loop: a plain breakpoint fires on every pass; a condition
    // that never holds never freezes it.
    let w = e.bp_add_spc_exec(0xFFCF, Some("wait")).unwrap();
    let hit = e.run_until_break(100_000).unwrap().hit.unwrap();
    assert_eq!((hit.id, hit.pc), (w, 0xFFCF));
    let again = e.run_until_break(100_000).unwrap();
    assert_eq!(again.hit.map(|h| h.pc), Some(0xFFCF));
    assert!(again.steps > 0, "it went round the loop");
    e.bp_set_condition(w, Some("a == $77")).unwrap();
    assert!(e.run_until_break(5_000).unwrap().hit.is_none());
    // An SPC700 breakpoint halts; it cannot be a mark.
    assert!(e.bp_set_mark(w, true).is_err());
}

#[test]
fn ppu_memory_watchpoints_see_the_address_the_ppu_writes() {
    let mut code: Vec<u8> = vec![
        0xA9, 0x80, 0x8D, 0x00, 0x21, // forced blank
        0x8D, 0x15, 0x21, // VMAIN: increment after $2119
        0xA9, 0x00, 0x8D, 0x16, 0x21, 0xA9, 0x10, 0x8D, 0x17, 0x21, // word $1000
        0xA9, 0xAA, 0x8D, 0x18, 0x21, 0xA9, 0xBB, 0x8D, 0x19, 0x21, // bytes $2000, $2001
        0xA9, 0x05, 0x8D, 0x21, 0x21, // CGADD 5
        0xA9, 0x11, 0x8D, 0x22, 0x21, 0xA9, 0x22, 0x8D, 0x22, 0x21, // bytes 10, 11
        0x9C, 0x02, 0x21, 0x9C, 0x03, 0x21, // OAMADD 0
        0xA9, 0x33, 0x8D, 0x04, 0x21, 0xA9, 0x44, 0x8D, 0x04, 0x21, // bytes 0, 1
        0xA9, 0x00, 0x8D, 0x16, 0x21, 0xA9, 0x20, 0x8D, 0x17, 0x21, // word $2000
        0xA9, 0x01, 0x8D, 0x00, 0x43, 0xA9, 0x18, 0x8D, 0x01, 0x43, // DMA 0: mode 1 to $2118
        0xA9, 0x80, 0x8D, 0x02, 0x43, 0x8D, 0x03, 0x43, 0x9C, 0x04, 0x43, // from $00:8080
        0xA9, 0x04, 0x8D, 0x05, 0x43, 0x9C, 0x06, 0x43, // 4 bytes
        0xA9, 0x01, 0x8D, 0x0B, 0x42, // go
        0x80, 0xFE,
    ];
    code.resize(0x80, 0xEA);
    code.extend([0xDE, 0xAD, 0xBE, 0xEF]);
    let rom = demo_lorom_with(&code, None);
    let first_hit = |memory, addr| {
        let mut e = Emulator::new();
        e.load_rom_bytes(rom.clone()).unwrap();
        let id = e
            .bp_add_watch(memory, addr, addr, false, true, None)
            .unwrap();
        let hit = e.run_until_break(1_000).unwrap().hit.unwrap();
        assert_eq!(hit.id, id);
        (hit.addr.unwrap(), hit.value.unwrap(), hit.dma, hit.space)
    };
    assert_eq!(
        first_hit(MemoryKind::SnesVideoRam, 0x2001),
        (0x2001, 0xBB, false, WatchSpace::Vram)
    );
    assert_eq!(
        first_hit(MemoryKind::SnesCgRam, 11),
        (11, 0x22, false, WatchSpace::Cgram)
    );
    assert_eq!(
        first_hit(MemoryKind::SnesSpriteRam, 1),
        (1, 0x44, false, WatchSpace::Oam)
    );
    assert_eq!(
        first_hit(MemoryKind::SnesVideoRam, 0x4002),
        (0x4002, 0xBE, true, WatchSpace::Vram)
    );

    // A condition on a PPU watchpoint sees its address and value.
    let mut e = Emulator::new();
    e.load_rom_bytes(rom.clone()).unwrap();
    let id = e
        .bp_add_watch(MemoryKind::SnesVideoRam, 0x4000, 0x4003, false, true, None)
        .unwrap();
    e.bp_set_condition(id, Some("value == $EF && address == $4003 && isdma"))
        .unwrap();
    let hit = e.run_until_break(1_000).unwrap().hit.unwrap();
    assert_eq!(hit.addr, Some(0x4003));
    // Out-of-range ranges and memories without watchpoints are refused.
    assert!(
        e.bp_add_watch(MemoryKind::SnesCgRam, 0, 0x200, false, true, None)
            .is_err()
    );
    assert!(
        e.bp_add_watch(MemoryKind::SnesWorkRam, 0, 1, false, true, None)
            .is_err()
    );
    assert_eq!(e.bp_list().unwrap()[0].space, WatchSpace::Vram);
}

#[test]
fn ppu_memory_watchpoints_see_the_reads_through_the_ports() {
    let mut code: Vec<u8> = vec![
        0xA9, 0x80, 0x8D, 0x00, 0x21, // forced blank
        0x8D, 0x15, 0x21, // VMAIN: increment after $2119 / $213A
        0xA9, 0x00, 0x8D, 0x16, 0x21, 0xA9, 0x10, 0x8D, 0x17, 0x21, // word $1000
        0xA9, 0xAA, 0x8D, 0x18, 0x21, 0xA9, 0xBB, 0x8D, 0x19, 0x21, // bytes $2000, $2001
        0xA9, 0x00, 0x8D, 0x16, 0x21, 0xA9, 0x10, 0x8D, 0x17, 0x21, // word $1000 again
        0xAD, 0x39, 0x21, 0xAD, 0x3A, 0x21, // read the buffer, which refills
        0xA9, 0x05, 0x8D, 0x21, 0x21, // CGADD 5
        0xA9, 0x11, 0x8D, 0x22, 0x21, 0xA9, 0x22, 0x8D, 0x22, 0x21, // bytes 10, 11
        0xA9, 0x05, 0x8D, 0x21, 0x21, 0xAD, 0x3B, 0x21, 0xAD, 0x3B, 0x21, // read 10, 11
        0x9C, 0x02, 0x21, 0x9C, 0x03, 0x21, // OAMADD 0
        0xA9, 0x33, 0x8D, 0x04, 0x21, 0xA9, 0x44, 0x8D, 0x04, 0x21, // bytes 0, 1
        0x9C, 0x02, 0x21, 0x9C, 0x03, 0x21, 0xAD, 0x38, 0x21, 0xAD, 0x38, 0x21, // read 0, 1
        0x80, 0xFE,
    ];
    code.resize(0x80, 0xEA);
    let rom = demo_lorom_with(&code, None);
    let first_hit = |memory, addr, condition: Option<&str>| {
        let mut e = Emulator::new();
        e.load_rom_bytes(rom.clone()).unwrap();
        let id = e
            .bp_add_watch(memory, addr, addr, true, false, None)
            .unwrap();
        e.bp_set_condition(id, condition).unwrap();
        let hit = e.run_until_break(1_000).unwrap().hit.unwrap();
        assert_eq!(hit.id, id);
        (hit.kind, hit.pc, hit.value.unwrap())
    };
    // A VMADD write fetches the word at the new address: the first fetch
    // of $2000 (on the high byte) reads 0, before the bytes are written.
    assert_eq!(
        first_hit(MemoryKind::SnesVideoRam, 0x2000, None),
        (BreakKind::Read, 0x00_800F, 0)
    );
    // Later each VMADD byte fetches it again, and so does the `$213A` read
    // VMAIN increments on (the word at the address, before it moves).
    let mut e = Emulator::new();
    e.load_rom_bytes(rom.clone()).unwrap();
    let id = e
        .bp_add_watch(MemoryKind::SnesVideoRam, 0x2000, 0x2000, true, false, None)
        .unwrap();
    e.bp_set_condition(id, Some("value == $AA")).unwrap();
    let pcs: Vec<u32> = (0..3)
        .map(|_| e.run_until_break(1_000).unwrap().hit.unwrap().pc)
        .collect();
    assert_eq!(pcs, [0x00_801E, 0x00_8023, 0x00_8029]);
    assert_eq!(
        first_hit(MemoryKind::SnesCgRam, 11, None),
        (BreakKind::Read, 0x00_8043, 0x22)
    );
    assert_eq!(
        first_hit(MemoryKind::SnesSpriteRam, 1, None),
        (BreakKind::Read, 0x00_805F, 0x44)
    );
}

#[test]
fn spc700_watchpoints_stop_it_just_after_the_access() {
    // The IPL ROM: $FFC5 `MOV (X),A` clears page zero from $EF down, then
    // `MOV $F4,#$AA` / `MOV $F5,#$BB`, and waits reading $F4.
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    let spc_x = |e: &Emulator| e.evaluate("x", ExprCpu::Spc).unwrap().value;

    let id = e
        .bp_add_watch(MemoryKind::SpcRam, 0, 0xEF, false, true, None)
        .unwrap();
    e.bp_set_condition(id, Some("address == $80")).unwrap();
    let hit = e.run_until_break(100_000).unwrap().hit.unwrap();
    assert_eq!(
        (hit.kind, hit.pc, hit.addr, hit.value, hit.space),
        (
            BreakKind::Write,
            0xFFC5,
            Some(0x80),
            Some(0),
            WatchSpace::Aram
        )
    );
    assert_eq!(
        spc_x(&e),
        0x80,
        "stopped inside the instruction, before DEC X"
    );
    assert_eq!(e.bp_list().unwrap()[0].cpu, BreakCpu::Spc);
    // A resume goes on from the access to the next match.
    e.bp_set_condition(id, None).unwrap();
    let hit = e.run_until_break(100_000).unwrap().hit.unwrap();
    assert_eq!(hit.addr, Some(0x7F));
    e.bp_clear().unwrap();

    // The registers at $F0-$FF are on the bus, not in ARAM.
    let ram = e
        .bp_add_watch(MemoryKind::SpcRam, 0xF4, 0xF4, false, true, None)
        .unwrap();
    let bus = e
        .bp_add_watch(MemoryKind::SpcMemory, 0xF4, 0xF4, false, true, None)
        .unwrap();
    let hit = e.run_until_break(100_000).unwrap().hit.unwrap();
    assert_eq!((hit.id, hit.value), (bus, Some(0xAA)));
    assert_ne!(hit.id, ram);
    e.bp_clear().unwrap();
    let read = e
        .bp_add_watch(MemoryKind::SpcMemory, 0xF4, 0xF4, true, false, None)
        .unwrap();
    let hit = e.run_until_break(100_000).unwrap().hit.unwrap();
    assert_eq!(
        (hit.id, hit.kind, hit.cpu),
        (read, BreakKind::Read, BreakCpu::Spc)
    );
    e.bp_clear().unwrap();

    // Code fetches are not data reads: the IPL ROM runs, its watch stays
    // quiet. It cannot be watched for writes.
    e.reset().unwrap();
    e.bp_add_watch(MemoryKind::SpcRom, 0, 0x3F, true, false, None)
        .unwrap();
    assert!(e.run_until_break(20_000).unwrap().hit.is_none());
    assert!(
        e.bp_add_watch(MemoryKind::SpcRom, 0, 0, false, true, None)
            .is_err()
    );
}

/// A SA-1 cart: the S-CPU points CRV at `$8100` and releases the SA-1,
/// which loops `STA $3000 ; INC A` from A = `$42`.
fn demo_sa1() -> Vec<u8> {
    let mut rom = blank_cart(0x8000, 0x7FD8);
    rom[..15].copy_from_slice(&[
        0xA9, 0x00, 0x8D, 0x03, 0x22, // CRV low
        0xA9, 0x81, 0x8D, 0x04, 0x22, // CRV high: $8100
        0x9C, 0x00, 0x22, // CCNT = 0: the SA-1 runs
        0x80, 0xFE,
    ]);
    rom[0x100..0x108].copy_from_slice(&[0xA9, 0x42, 0x8D, 0x00, 0x30, 0x1A, 0x80, 0xFA]);
    rom
}

#[test]
fn sa1_breakpoints_freeze_it_with_its_own_registers() {
    let mut e = Emulator::new();
    e.load_rom_bytes_forced(demo_sa1(), luna_core::MapperKind::Sa1)
        .unwrap();
    let sa1_a = |e: &Emulator| e.evaluate("a & $FF", ExprCpu::Sa1).unwrap().value;

    let id = e.bp_add_exec_on(BreakCpu::Sa1, 0x00_8105, None).unwrap();
    e.bp_set_condition(id, Some("a == $45")).unwrap();
    let hit = e.run_until_break(10_000).unwrap().hit.unwrap();
    assert_eq!(
        (hit.kind, hit.cpu, hit.id, hit.pc),
        (BreakKind::Exec, BreakCpu::Sa1, id, 0x00_8105)
    );
    assert_eq!(sa1_a(&e), 0x45, "at the start of INC A");
    assert_eq!(e.evaluate("[$3000]", ExprCpu::Sa1).unwrap().value, 0x45);
    assert_eq!(
        e.read_memory(MemoryKind::Sa1Memory, 0x3000, 1).unwrap(),
        [0x45]
    );
    assert_eq!(e.bp_list().unwrap()[0].cpu, BreakCpu::Sa1);
    assert!(e.bp_set_mark(id, true).is_err(), "a SA-1 breakpoint halts");
    // A resume leaves the instruction it stands on and comes round again.
    e.bp_set_condition(id, None).unwrap();
    e.run_until_break(10_000).unwrap().hit.unwrap();
    assert_eq!(sa1_a(&e), 0x46);
    e.bp_clear().unwrap();

    // A watchpoint on its bus sees its writes, after the instruction.
    let w = e
        .bp_add_watch(MemoryKind::Sa1Memory, 0x3000, 0x3000, false, true, None)
        .unwrap();
    e.bp_set_condition(w, Some("value == $50")).unwrap();
    let hit = e.run_until_break(10_000).unwrap().hit.unwrap();
    assert_eq!(
        (hit.kind, hit.cpu, hit.pc, hit.addr, hit.value),
        (
            BreakKind::Write,
            BreakCpu::Sa1,
            0x00_8102,
            Some(0x3000),
            Some(0x50)
        )
    );
    assert_eq!(sa1_a(&e), 0x50);

    // No SA-1 on a plain cart.
    let mut plain = Emulator::new();
    plain.load_rom_bytes(demo_lorom()).unwrap();
    assert!(plain.bp_add_exec_on(BreakCpu::Sa1, 0x8000, None).is_err());
    assert_eq!(plain.memory_size(MemoryKind::Sa1Memory).unwrap(), 0);
}

/// A Super FX cart: the S-CPU starts the GSU at `$00:8100` from a stub in
/// WRAM (it loses the ROM while the GSU holds it). The GSU loops
/// `INC R1 ; STW (R2)` from R1 = `$42`, R2 = `$10`.
fn demo_superfx() -> Vec<u8> {
    let mut rom = blank_cart(0x8000, 0x7FBD);
    let cpu = [
        0x9C, 0x34, 0x30, // PBR = 0
        0x9C, 0x1E, 0x30, // R15 low = 0
        0xA2, 0x00, 0xBD, 0x20, 0x80, 0x9D, 0x00, 0x01, 0xE8, 0xE0, 0x0C, 0xD0,
        0xF5, // stub → $0100
        0x4C, 0x00, 0x01, // run it
    ];
    rom[..cpu.len()].copy_from_slice(&cpu);
    // SCMR: ROM and RAM to the GSU; R15 high = $81 starts it.
    rom[0x20..0x2C].copy_from_slice(&[
        0xA9, 0x18, 0x8D, 0x3A, 0x30, 0xA9, 0x81, 0x8D, 0x1F, 0x30, 0x80, 0xFE,
    ]);
    // IBT R1,#$42 ; IBT R2,#$10 ; INC R1 ; FROM R1 ; STW (R2) ;
    // IWT R15,#$8104 ; NOP (the delay slot)
    rom[0x100..0x10B].copy_from_slice(&[
        0xA1, 0x42, 0xA2, 0x10, 0xD1, 0xB1, 0x32, 0xFF, 0x04, 0x81, 0x01,
    ]);
    rom
}

#[test]
fn gsu_breakpoints_freeze_it_with_its_own_registers() {
    let mut e = Emulator::new();
    e.load_rom_bytes_forced(demo_superfx(), luna_core::MapperKind::SuperFx)
        .unwrap();
    let r1 = |e: &Emulator| e.evaluate("r1", ExprCpu::Gsu).unwrap().value;

    let id = e.bp_add_exec_on(BreakCpu::Gsu, 0x00_8104, None).unwrap();
    e.bp_set_condition(id, Some("r1 == $45")).unwrap();
    let hit = e.run_until_break(10_000).unwrap().hit.unwrap();
    assert_eq!(
        (hit.kind, hit.cpu, hit.id, hit.pc),
        (BreakKind::Exec, BreakCpu::Gsu, id, 0x00_8104)
    );
    assert_eq!(r1(&e), 0x45, "at the start of INC R1");
    assert_eq!(e.evaluate("r2", ExprCpu::Gsu).unwrap().value, 0x10);
    // The pass before stored the R1 it had just incremented.
    assert_eq!(e.evaluate("{$700010}", ExprCpu::Gsu).unwrap().value, 0x45);
    assert_eq!(
        e.read_memory(MemoryKind::GsuMemory, 0x70_0010, 2).unwrap(),
        [0x45, 0x00]
    );
    e.bp_set_condition(id, None).unwrap();
    e.run_until_break(10_000).unwrap().hit.unwrap();
    assert_eq!(r1(&e), 0x46, "a resume comes round again");
    e.bp_clear().unwrap();

    let w = e
        .bp_add_watch(
            MemoryKind::GsuMemory,
            0x70_0010,
            0x70_0010,
            false,
            true,
            None,
        )
        .unwrap();
    e.bp_set_condition(w, Some("value == $48")).unwrap();
    let hit = e.run_until_break(10_000).unwrap().hit.unwrap();
    assert_eq!(
        (hit.kind, hit.cpu, hit.addr, hit.value),
        (BreakKind::Write, BreakCpu::Gsu, Some(0x70_0010), Some(0x48))
    );
    // The RAM buffer lands the byte a few clocks after STW, during the
    // instruction after it.
    assert_eq!(hit.pc, 0x00_8107);
    assert!(e.bp_set_mark(w, true).is_err());

    let mut plain = Emulator::new();
    plain.load_rom_bytes(demo_lorom()).unwrap();
    assert!(plain.bp_add_exec_on(BreakCpu::Gsu, 0x8000, None).is_err());
}

/// [`demo_dsp1`] with microcode of our own: `LD #$10,DP ; LD #$1234,A`,
/// then a loop storing `$BEEF` at `[DP]` (`LD #$BEEF,[DP] ; JMP 2`).
fn demo_dsp1_loop() -> Vec<u8> {
    let mut rom = demo_dsp1();
    let fw = rom.len() - 0x2000;
    let ld = |imm: u32, dst: u32| (3 << 22) | (imm << 6) | dst;
    let words = [
        ld(0x10, 4),
        ld(0x1234, 1),
        ld(0xBEEF, 15),
        (2 << 22) | (0x100 << 13) | (2 << 2),
    ];
    for (i, w) in words.into_iter().enumerate() {
        rom[fw + i * 3..fw + i * 3 + 3].copy_from_slice(&w.to_le_bytes()[..3]);
    }
    rom
}

#[test]
fn dsp1_breakpoints_freeze_it_with_its_own_registers() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_dsp1_loop()).unwrap();
    let dsp = |e: &Emulator, t: &str| e.evaluate(t, ExprCpu::Dsp).unwrap().value;

    // Addresses are program ROM bytes: word 2 is byte 6.
    let id = e.bp_add_exec_on(BreakCpu::Dsp, 6, None).unwrap();
    e.bp_set_condition(id, Some("a == $1234 && dp == $10"))
        .unwrap();
    let hit = e.run_until_break(1_000).unwrap().hit.unwrap();
    assert_eq!(
        (hit.kind, hit.cpu, hit.id, hit.pc),
        (BreakKind::Exec, BreakCpu::Dsp, id, 6)
    );
    assert_eq!(dsp(&e, "pc"), 2, "the word index");
    assert_eq!(
        dsp(&e, "[6]"),
        0xCF,
        "memory operators read the program ROM"
    );
    e.bp_clear().unwrap();

    // A watchpoint on the data RAM's bytes: word $10 is bytes $20-$21.
    let w = e
        .bp_add_watch(MemoryKind::DspDataRam, 0x20, 0x21, false, true, None)
        .unwrap();
    e.bp_set_condition(w, Some("value == $BE")).unwrap();
    let hit = e.run_until_break(1_000).unwrap().hit.unwrap();
    assert_eq!(
        (hit.kind, hit.cpu, hit.pc, hit.addr, hit.value, hit.space),
        (
            BreakKind::Write,
            BreakCpu::Dsp,
            6,
            Some(0x21),
            Some(0xBE),
            WatchSpace::DspDataRam
        )
    );
    assert_eq!(
        e.read_memory(MemoryKind::DspDataRam, 0x20, 2).unwrap(),
        [0xEF, 0xBE]
    );

    let mut plain = Emulator::new();
    plain.load_rom_bytes(demo_lorom()).unwrap();
    assert!(plain.bp_add_exec_on(BreakCpu::Dsp, 0, None).is_err());
}

#[test]
fn forbid_ranges_stop_halts_not_marks() {
    // 8000 JSR $8008 ; 8003 STA $0011 ; 8006 BRA $8000
    // 8008 INC $0010 ; 800B RTS
    let code = [
        0x20, 0x08, 0x80, 0x8D, 0x11, 0x00, 0x80, 0xF8, 0xEE, 0x10, 0x00, 0x60,
    ];
    let rom = demo_lorom_with(&code, None);
    let fresh = || {
        let mut e = Emulator::new();
        e.load_rom_bytes(rom.clone()).unwrap();
        e.bp_add_mem(0x10, 0x11, false, true, true, None).unwrap();
        e
    };
    let first_pc = |e: &mut Emulator| e.run_until_break(1_000).unwrap().hit.map(|h| h.pc);

    // Without a forbid range, INC $0010 in the routine stops first.
    assert_eq!(first_pc(&mut fresh()), Some(0x00_8008));
    // Inside one, only the store outside the routine halts; by CPU
    // address or by the ROM bytes it runs from.
    let mut e = fresh();
    e.bp_add_forbid(
        BreakCpu::Snes,
        MemoryKind::SnesMemory,
        0x00_8008,
        0x00_800B,
        None,
    )
    .unwrap();
    assert_eq!(first_pc(&mut e), Some(0x00_8003));
    assert_eq!(first_pc(&mut e), Some(0x00_8003));
    let mut e = fresh();
    e.bp_add_forbid(BreakCpu::Snes, MemoryKind::SnesPrgRom, 8, 11, None)
        .unwrap();
    assert_eq!(first_pc(&mut e), Some(0x00_8003));
    // A condition limits it: the first INC (to 1) is forbidden, the
    // second is not.
    let mut e = fresh();
    let f = e
        .bp_add_forbid(
            BreakCpu::Snes,
            MemoryKind::SnesMemory,
            0x00_8008,
            0x00_800B,
            None,
        )
        .unwrap();
    e.bp_set_condition(f, Some("[$10] == 1")).unwrap();
    assert_eq!(first_pc(&mut e), Some(0x00_8003));
    assert_eq!(first_pc(&mut e), Some(0x00_8008));
    // A disabled one is inert.
    e.bp_set_enabled(f, false).unwrap();
    assert_eq!(first_pc(&mut e), Some(0x00_8003));
    assert_eq!(first_pc(&mut e), Some(0x00_8008));
    // A mark inside it still marks; the range itself cannot be a mark.
    let mut e = Emulator::new();
    e.load_rom_bytes(rom.clone()).unwrap();
    let m = e.bp_add_exec(0x00_8008, None).unwrap();
    e.bp_set_mark(m, true).unwrap();
    let f = e
        .bp_add_forbid(
            BreakCpu::Snes,
            MemoryKind::SnesMemory,
            0x00_8008,
            0x00_800B,
            None,
        )
        .unwrap();
    assert!(e.run_until_break(100).unwrap().hit.is_none());
    assert!(e.bp_list().unwrap()[0].hit_count > 0);
    assert!(e.bp_list().unwrap()[1].forbid);
    assert!(e.bp_set_mark(f, true).is_err());
    assert!(
        e.bp_add_forbid(BreakCpu::Snes, MemoryKind::SnesVideoRam, 0, 1, None)
            .is_err()
    );

    // The SPC700: the IPL ROM clears page zero from $FFC5.
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.bp_add_watch(MemoryKind::SpcRam, 0, 0xEF, false, true, None)
        .unwrap();
    e.bp_add_forbid(BreakCpu::Spc, MemoryKind::SpcMemory, 0xFFC5, 0xFFC5, None)
        .unwrap();
    assert!(e.run_until_break(100_000).unwrap().hit.is_none());

    // The SA-1, with a condition: A < $45 is forbidden at $8105.
    let mut e = Emulator::new();
    e.load_rom_bytes_forced(demo_sa1(), luna_core::MapperKind::Sa1)
        .unwrap();
    e.bp_add_exec_on(BreakCpu::Sa1, 0x00_8105, None).unwrap();
    let f = e
        .bp_add_forbid(
            BreakCpu::Sa1,
            MemoryKind::Sa1Memory,
            0x00_8105,
            0x00_8105,
            None,
        )
        .unwrap();
    e.bp_set_condition(f, Some("a < $45")).unwrap();
    e.run_until_break(10_000).unwrap().hit.unwrap();
    assert_eq!(e.evaluate("a & $FF", ExprCpu::Sa1).unwrap().value, 0x45);
}

/// Mode 1: an 8×8 white square on BG1 at (0,0), a 16×8 white bar on BG2
/// at (0,0). They overlap on the square.
fn demo_two_layers() -> Vec<u8> {
    demo_two_layers_with(0)
}

/// [`demo_two_layers`], BG2's map entries with high byte `bg2_attr`
/// (`$20` = tile priority 1).
fn demo_two_layers_with(bg2_attr: u8) -> Vec<u8> {
    let mut code: Vec<u8> = vec![
        0xA9, 0x80, 0x8D, 0x00, 0x21, // forced blank
        0x8D, 0x15, 0x21, // VMAIN: increment after $2119
        0xA9, 0x10, 0x8D, 0x16, 0x21, 0x9C, 0x17, 0x21, // VMADD $0010: tile 1
        0xA2, 0x08, // 8 rows of plane 0 = $FF: colour 1
        0xA9, 0xFF, 0x8D, 0x18, 0x21, 0x9C, 0x19, 0x21, 0xCA, 0xD0, 0xF5,
    ];
    let entry = |hi: u8, count: usize, attr: u8| {
        let mut v = vec![0x9C, 0x16, 0x21, 0xA9, hi, 0x8D, 0x17, 0x21];
        for _ in 0..count {
            v.extend([0xA9, 0x01, 0x8D, 0x18, 0x21, 0xA9, attr, 0x8D, 0x19, 0x21]);
        }
        v
    };
    code.extend(entry(0x04, 1, 0)); // BG1 map at $0400: tile 1
    code.extend(entry(0x08, 2, bg2_attr)); // BG2 map at $0800: tiles 1, 1
    code.extend([
        0xA9, 0x04, 0x8D, 0x07, 0x21, // BG1SC
        0xA9, 0x08, 0x8D, 0x08, 0x21, // BG2SC
        0x9C, 0x0B, 0x21, // BG12NBA = 0
        0xA9, 0x01, 0x8D, 0x05, 0x21, // BGMODE 1
        0xA9, 0x01, 0x8D, 0x21, 0x21, 0xA9, 0xFF, 0x8D, 0x22, 0x21, 0xA9, 0x7F, 0x8D, 0x22,
        0x21, // CGRAM 1 = white
        0xA9, 0x03, 0x8D, 0x2C, 0x21, // TM: BG1, BG2
        0xA9, 0x0F, 0x8D, 0x00, 0x21, // display on
        0x80, 0xFE,
    ]);
    demo_lorom_with(&code, None)
}

#[test]
fn layer_capture_keeps_each_layer_alone_and_finds_overlaps() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_two_layers()).unwrap();
    assert!(e.render_layer_png(Layer::Bg1).is_err(), "capture is off");
    e.set_layer_capture(true).unwrap();
    for _ in 0..3 {
        e.step_until_frame(1_000_000).unwrap();
    }
    let opaque = |l| {
        let png = e.render_layer_png(l).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(img.width(), 256);
        img.pixels().filter(|p| p.0[3] == 0xFF).count()
    };
    // With no vertical scroll a BG's first row falls on PPU line 0,
    // which the console does not show: 7 rows of each tile.
    assert_eq!(
        Layer::ALL.map(opaque),
        [56, 112, 0, 0, 0],
        "BG1's square, BG2's bar, nothing else"
    );
    let o = e.layer_overlaps(&Layer::ALL).unwrap();
    assert_eq!(o.len(), 1);
    assert_eq!(
        (
            o[0].a,
            o[0].b,
            o[0].pixels,
            o[0].x0,
            o[0].x1,
            o[0].y1 - o[0].y0
        ),
        (Layer::Bg1, Layer::Bg2, 56, 0, 7, 6)
    );
    assert_eq!(o[0].regions.len(), 1, "one patch");
    assert_eq!(
        (o[0].a_in_front, o[0].b_in_front),
        (56, 0),
        "Mode 1, both at tile priority 0: BG1 is in front"
    );
    assert_eq!(Layer::from_name("OBJ"), Some(Layer::Obj));

    // BG2 at tile priority 1 rises above BG1 at priority 0.
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_two_layers_with(0x20)).unwrap();
    e.set_layer_capture(true).unwrap();
    for _ in 0..3 {
        e.step_until_frame(1_000_000).unwrap();
    }
    let o = e.layer_overlaps(&[Layer::Bg1, Layer::Bg2]).unwrap();
    assert_eq!((o[0].pixels, o[0].a_in_front, o[0].b_in_front), (56, 0, 56));
    assert_eq!(
        (o[0].regions[0].a_in_front, o[0].regions[0].b_in_front),
        (0, 56)
    );
}

#[test]
fn overlap_regions_split_patches_that_do_not_touch() {
    let mut front = vec![None; FRAME_W * 4];
    // A 2×2 patch at (0,0), a diagonal pair at (10,1)-(11,2) (touching by
    // a corner: one patch), a lone pixel at (200,3). `a` is in front on
    // the patch's top row only.
    for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1), (10, 1), (11, 2), (200, 3)] {
        front[y * FRAME_W + x] = Some(y == 0);
    }
    let r = overlap_regions(&front);
    let boxes: Vec<_> = r
        .iter()
        .map(|r| (r.pixels, r.x0, r.y0, r.x1, r.y1, r.a_in_front, r.b_in_front))
        .collect();
    assert_eq!(
        boxes,
        [
            (4, 0, 0, 1, 1, 2, 2),
            (2, 10, 1, 11, 2, 0, 2),
            (1, 200, 3, 200, 3, 0, 1)
        ]
    );
}

#[test]
fn labels_name_memories_and_show_on_every_bus_address_behind_them() {
    let dir = std::env::temp_dir().join(format!("luna_labels_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("game.sfc");
    std::fs::write(&rom, demo_lorom()).unwrap();
    std::fs::write(
        dir.join("game.mlb"),
        "SnesPrgRom:0000:Start:entry point\nSnesWorkRam:0010-0011:Counter\nnot a line\n",
    )
    .unwrap();
    let mut e = Emulator::new();
    let info = e.load_rom(&rom).unwrap();
    let loaded = info.labels_loaded.unwrap();
    assert_eq!((loaded.imported, loaded.errors), (2, 1));
    assert!(
        e.workspace_file()
            .is_some_and(|p| p.ends_with("debugger/game.json")),
        "the workspace goes by the ROM's file name"
    );

    // The register defaults, and the file's labels, at every mirror.
    let name = |e: &Emulator, a: u32| {
        e.label_at(MemoryKind::SnesMemory, a)
            .unwrap()
            .and_then(|h| h.name())
    };
    assert_eq!(name(&e, 0x80_2100).as_deref(), Some("INIDISP"));
    assert_eq!(name(&e, 0x00_8000).as_deref(), Some("Start"));
    assert_eq!(name(&e, 0x80_8000).as_deref(), Some("Start"));
    assert_eq!(name(&e, 0x7E_0011).as_deref(), Some("Counter+1"));
    assert_eq!(name(&e, 0x00_0010).as_deref(), Some("Counter"));
    assert_eq!(
        e.label_at(MemoryKind::SpcMemory, 0xF4)
            .unwrap()
            .and_then(|h| h.name())
            .as_deref(),
        Some("CPUIO0")
    );

    // A name back to the bus: work RAM at $7E, ROM at its first mirror.
    assert_eq!(
        e.label_address("Counter", MemoryKind::SnesMemory).unwrap(),
        Some(0x7E_0010)
    );
    assert_eq!(
        e.label_address("Start", MemoryKind::SnesMemory).unwrap(),
        Some(0x00_8000)
    );
    assert_eq!(
        e.label_address("Start", MemoryKind::SpcMemory).unwrap(),
        None
    );

    // Expressions see them; the SPC700 does not see the CPU's ROM.
    let v = e.evaluate("Start + 1", ExprCpu::Snes).unwrap();
    assert_eq!(v.value, 0x8001);
    assert_eq!(
        e.evaluate("Start", ExprCpu::Spc).unwrap().kind,
        ExprKind::OutOfScope
    );
    assert_eq!(e.evaluate("CPUIO0", ExprCpu::Spc).unwrap().value, 0xF4);

    // The disassembly carries the label and its comment.
    let lines = e.disassemble_cpu(0x00_8000, 1, true, true).unwrap();
    assert_eq!(lines[0].label.as_deref(), Some("Start"));
    assert_eq!(lines[0].comment.as_deref(), Some("entry point"));

    // Export writes the defaults too; a reset keeps only them.
    let mlb = e.export_labels_mlb();
    assert!(mlb.contains("SnesPrgRom:0000:Start:entry point\n"), "{mlb}");
    assert!(mlb.contains("SnesRegister:2100:INIDISP:"), "{mlb}");
    e.reset_labels();
    assert_eq!(e.labels().len(), 104 + 88 + 16);
    e.set_default_labels(false);
    e.reset_labels();
    assert!(e.labels().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_code_log_knows_what_ran_with_which_widths() {
    use crate::code_log::{CODE, INDEX8, JUMP_TARGET, MEMORY8, PREDECODED, START, SUB_ENTRY};
    let code = [
        0x78, // $8000 SEI
        0x18, // $8001 CLC
        0xFB, // $8002 XCE: native, widths still 8-bit
        0xC2, 0x30, // $8003 REP #$30
        0x20, 0x10, 0x80, // $8005 JSR $8010
        0x80, 0xFE, // $8008 BRA $8008
        0, 0, 0, 0, 0, 0, // $800A..
        0xA9, 0x34, 0x12, // $8010 LDA #$1234
        0x60, // $8013 RTS
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.enable_code_log(true);
    e.step(20).unwrap();
    let f = |a: u32| e.code_flags(MemoryKind::SnesPrgRom, a);
    assert_eq!(f(0x0000), CODE | START | MEMORY8 | INDEX8);
    assert_eq!(f(0x0003), CODE | START | MEMORY8 | INDEX8, "REP ran 8-bit");
    assert_eq!(f(0x0004), CODE, "its operand");
    assert_eq!(f(0x0005), CODE | START, "JSR ran 16-bit");
    assert_eq!(f(0x0010), CODE | START | SUB_ENTRY);
    assert_eq!((f(0x0011), f(0x0012)), (CODE, CODE), "a 16-bit immediate");
    assert_eq!(f(0x0008), CODE | START | JUMP_TARGET, "BRA to itself");
    // Decoded ahead after the JSR, never run: BRK $00 pairs, 16-bit.
    assert_eq!(f(0x000A), START | PREDECODED);
    assert_eq!(f(0x000B), PREDECODED, "BRK's signature byte");
    assert_eq!(
        e.code_flags_at(0x80_8010).unwrap(),
        f(0x0010),
        "every mirror"
    );
    // The SPC700 runs its IPL ROM's page-zero clear (`MOV (X), A`,
    // `DEC X`, `BNE` at $FFC5-$FFC8; what came before ran during the reset
    // sequence, before the log was on), and what follows is decoded ahead.
    e.step(2000).unwrap();
    let ipl = |o: u32| e.code_flags(MemoryKind::SpcRom, o);
    assert_eq!(
        (ipl(5), ipl(6), ipl(7), ipl(8)),
        (CODE | START, CODE | START, CODE | START, CODE)
    );
    assert_eq!(ipl(9), START | PREDECODED);
    assert_eq!(e.spc_code_flags_at(0xFFC5).unwrap(), CODE | START);
    e.enable_code_log(false);
    e.step(5).unwrap();
    assert_eq!(
        e.code_flags(MemoryKind::SnesPrgRom, 0x0010),
        CODE | START | SUB_ENTRY,
        "kept while off"
    );
}

/// A ROM for the debugger's panes: native mode, `REP #$30`, a `JSR` to a
/// routine reading `$10` and writing `$2100`, a `BRA` loop; labels `Sub`
/// (two-line comment) and `counter` (WRAM `$10-$11`), the code logged.
fn debugger_demo() -> Emulator {
    let code = [
        0x78, // $8000 SEI
        0x18, // $8001 CLC
        0xFB, // $8002 XCE
        0xC2, 0x30, // $8003 REP #$30
        0x20, 0x10, 0x80, // $8005 JSR $8010
        0x80, 0xFE, // $8008 BRA $8008
        0, 0, 0, 0, 0, 0, // $800A..
        0xA5, 0x10, // $8010 LDA $10
        0x8D, 0x00, 0x21, // $8012 STA $2100
        0x60, // $8015 RTS
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.import_labels_mlb(
        "SnesPrgRom:0010:Sub:two\\nlines\nSnesWorkRam:0010-0011:counter\n",
        false,
    )
    .unwrap();
    e.write_memory(MemoryKind::SnesWorkRam, 0x10, &[0x34, 0x12])
        .unwrap();
    e.enable_code_log(true);
    e.enable_call_stack(true);
    e.step(30).unwrap();
    e
}

#[test]
fn the_listing_reads_like_mesen2s() {
    use crate::listing::{ListingCpu, ListingOptions, RowCode, RowKind};
    let mut e = debugger_demo();
    e.bp_add_exec(0x00_8012, None).unwrap();
    let opts = ListingOptions::default();
    let at = e.listing_pos_of(ListingCpu::Snes, 0x00_8000, opts).unwrap();
    let rows = e.listing(ListingCpu::Snes, at, 20, opts).unwrap();
    let line = |r: &crate::listing::ListingRow| {
        let mut s = format!("{:06X} {:?} {}", r.pos.addr, r.kind, r.text);
        if let Some(x) = &r.effective {
            s = format!("{s} {x}");
        }
        if let Some(v) = &r.value {
            s = format!("{s} = {v}");
        }
        s
    };
    let text: Vec<String> = rows.iter().map(line).collect();
    assert_eq!(
        &text[..15],
        [
            "008000 Instruction SEI",
            "008001 Instruction CLC",
            "008002 Instruction XCE",
            "008003 Instruction REP #$30",
            "008005 Instruction JSR $8010 [Sub]",
            "008008 Instruction BRA $008008",
            "00800A Instruction BRK #$00",
            "00800C Instruction BRK #$00",
            "00800E Instruction BRK #$00",
            "008010 FunctionStart Sub",
            "008010 Comment ;two",
            "008010 Comment ;lines",
            "008010 Label Sub:",
            "008010 Instruction LDA $10 [counter] = $1234",
            "008012 Instruction STA $2100 [INIDISP] = $0000",
        ],
        "{text:#?}"
    );
    assert_eq!(text[15], "008015 Instruction RTS");
    assert_eq!(rows[16].kind, RowKind::FunctionEnd);
    assert!(rows[5].is_pc, "the CPU loops on the BRA");
    assert_eq!(
        (rows[6].code, rows[0].code),
        (RowCode::Predecoded, RowCode::Executed)
    );
    assert_eq!(
        rows[14].breakpoint.map(|b| (b.kind, b.enabled)),
        Some(("exec", true))
    );
    assert_eq!(rows[4].bytes, [0x20, 0x10, 0x80]);

    // Back from the routine's first row, one row: the last BRK.
    let sub = rows[9].pos;
    let back = e.listing_back(ListingCpu::Snes, sub, 1, opts).unwrap();
    assert_eq!((back.addr, back.row), (0x00_800E, 0));
    let back = e
        .listing_back(ListingCpu::Snes, rows[13].pos, 4, opts)
        .unwrap();
    assert_eq!(back, sub, "four rows up from the instruction");

    // What is not code collapses, bank by bank.
    let block = |a: u32| {
        let p = e.listing_pos_of(ListingCpu::Snes, a, opts).unwrap();
        let r = e.listing(ListingCpu::Snes, p, 3, opts).unwrap();
        (
            p.addr,
            r.iter()
                .map(|r| (r.kind, r.text.clone()))
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        block(0x7E_1234),
        (
            0x7E_0000,
            vec![
                (RowKind::BlockStart, "unidentified".to_string()),
                (RowKind::BlockBody, String::new()),
                (RowKind::BlockEnd, String::new()),
            ]
        )
    );
    assert_eq!(
        block(0x00_4300).0,
        0x00_2000,
        "registers and open bus: unmapped"
    );
    assert_eq!(block(0x00_4300).1[0].1, "unmapped");
    let next = e
        .listing(
            ListingCpu::Snes,
            crate::listing::ListingPos {
                addr: 0x7E_0000,
                row: 2,
            },
            2,
            opts,
        )
        .unwrap();
    assert_eq!(
        next[1].pos.addr, 0x7F_0000,
        "the next bank opens its own block"
    );

    // Lower case keeps names; a shown block lists its bytes.
    let low = ListingOptions {
        lower_case: true,
        unidentified: crate::listing::BlockView::Show,
        ..opts
    };
    let r = e.listing(ListingCpu::Snes, rows[13].pos, 1, low).unwrap();
    assert_eq!(
        (
            r[0].text.as_str(),
            r[0].effective.as_deref(),
            r[0].value.as_deref()
        ),
        ("lda $10", Some("[counter]"), Some("$1234"))
    );
    let p = e.listing_pos_of(ListingCpu::Snes, 0x7E_0000, low).unwrap();
    let r = e.listing(ListingCpu::Snes, p, 3, low).unwrap();
    assert_eq!(r[1].text, ".db $00 $00 $00 $00 $00 $00 $00 $00");
    assert_eq!(
        r[2].text, ".db $00 $00 $00 $00 $00 $00 $00 $00",
        "16 bytes later"
    );
}

#[test]
fn the_debugger_panes_read_like_mesen2s() {
    use crate::debugger::WatchStyle;
    use crate::listing::{ListingCpu, ListingOptions};
    let e = debugger_demo();
    let w = |entry: &str| e.watch_value(entry, ExprCpu::Snes, WatchStyle::Hex);
    assert_eq!(w("[counter]"), "$34");
    assert_eq!(w("{counter}"), "$1234", "a word by default");
    assert_eq!(w("[counter], H2"), "$0034");
    assert_eq!(w("{counter}, S2"), "4660");
    assert_eq!(w("[counter], B"), "%0011.0100");
    assert_eq!(w("[counter, 2]"), "$34 $12");
    assert_eq!(w("1 == 1"), "true");
    assert_eq!(w("1 / 0"), "<division by zero>");
    assert_eq!(w("(1"), "<invalid expression>");
    assert_eq!(
        e.watch_value("[$7E0010]", ExprCpu::Snes, WatchStyle::Decimal),
        "52"
    );

    // Go To: a label, hex digits, an expression.
    let goto = |t: &str| e.goto_address(ListingCpu::Snes, t);
    assert_eq!(goto("Sub"), Some(0x00_8010));
    assert_eq!(goto("8012"), Some(0x8012));
    assert_eq!(goto("$8000 + 5"), Some(0x8005));
    assert_eq!(goto("nothing here"), None);

    // Go To All: terms split at capitals, the defaults among the labels.
    let names: Vec<String> = e
        .goto_all(ListingCpu::Snes, "nmitim")
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(names, ["NMITIMEN"]);
    let hits = e.goto_all(ListingCpu::Snes, "cou");
    assert_eq!(
        (hits[0].name.as_str(), hits[0].address),
        ("counter", Some(0x7E_0010))
    );

    // Find, and Find All Occurrences.
    let opts = ListingOptions::default();
    let start = e.listing_pos_of(ListingCpu::Snes, 0x00_8000, opts).unwrap();
    let found = e
        .listing_find(ListingCpu::Snes, start, "inidisp", true, opts)
        .unwrap()
        .unwrap();
    assert_eq!(found.addr, 0x00_8012);
    let back = e
        .listing_find(ListingCpu::Snes, found, "rep", false, opts)
        .unwrap()
        .unwrap();
    assert_eq!(back.addr, 0x00_8003);
    let all = e
        .listing_find_all(ListingCpu::Snes, "counter", true, true, opts)
        .unwrap();
    // The 32 KB ROM shows in every bank's upper half: the routine at each
    // of its mirrors, as the listing has it.
    assert_eq!(
        (all[0].pos.addr, all[0].text.as_str()),
        (0x00_8010, "LDA $10 [counter]")
    );
    assert!(all.iter().all(|r| r.pos.addr & 0xFFFF == 0x8010));
    assert!(all.len() > 100);

    // The routine the JSR entered, its label, where the CPU sees it.
    let f = e.functions();
    assert_eq!(f.len(), 1);
    assert_eq!(
        (f[0].name.as_deref(), f[0].rom, f[0].address),
        (Some("Sub"), 0x10, Some(0x00_8010))
    );

    // The label list: the SNES defaults and ours, not the SPC700's.
    let rows = e.label_rows(ListingCpu::Snes);
    assert!(
        rows.iter()
            .any(|r| r.label.name == "INIDISP" && r.address == Some(0x2100))
    );
    assert!(rows.iter().any(|r| r.label.name == "Sub"));
    assert!(!rows.iter().any(|r| r.label.name == "CPUIO0"));

    // The call stack: the JSR returned; the CPU loops in the reset code.
    let stack = e.call_stack_rows();
    assert_eq!(stack.len(), 1, "{stack:?}");
    assert_eq!(
        (stack[0].function.as_str(), stack[0].pc),
        ("[bottom of stack]", 0x00_8008)
    );
}

#[test]
fn a_workspace_round_trips_labels_and_breakpoints() {
    use crate::workspace::Workspace;
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.set_label(Label {
        memory: MemoryKind::SnesWorkRam,
        address: 0x10,
        length: 2,
        name: "counter".into(),
        comment: "frames".into(),
    })
    .unwrap();
    let exec = e.bp_add_exec(0x00_8010, Some("sub")).unwrap();
    e.bp_set_condition(exec, Some("a == $12")).unwrap();
    let watch = e
        .bp_add_mem(0x7E_0010, 0x7E_0011, false, true, true, None)
        .unwrap();
    e.bp_set_enabled(watch, false).unwrap();
    let vram = e
        .bp_add_watch(MemoryKind::SnesVideoRam, 0x1000, 0x1FFF, true, false, None)
        .unwrap();
    e.bp_set_mark(vram, true).unwrap();
    e.bp_add_forbid(BreakCpu::Snes, MemoryKind::SnesPrgRom, 0, 0xFF, None)
        .unwrap();

    let ws = e.workspace().unwrap();
    assert_eq!(ws.labels.len(), 1, "the defaults are not stored");
    let path = std::env::temp_dir().join(format!("luna_ws_{}/demo.json", std::process::id()));
    ws.save(&path).unwrap();

    let mut f = Emulator::new();
    f.load_rom_bytes(demo_lorom()).unwrap();
    let missed = f.apply_workspace(&Workspace::load(&path).unwrap()).unwrap();
    assert_eq!(missed, 0);
    let key = |e: &Emulator| {
        e.bp_list()
            .unwrap()
            .into_iter()
            .map(|b| {
                (
                    b.exec,
                    b.lo,
                    b.hi,
                    b.on_read,
                    b.on_write,
                    b.enabled,
                    b.mark,
                    b.forbid,
                    b.space,
                    b.condition,
                    b.name,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(key(&f), key(&e));
    assert_eq!(
        f.label_at(MemoryKind::SnesMemory, 0x00_0011)
            .unwrap()
            .and_then(|h| h.name())
            .as_deref(),
        Some("counter+1")
    );
    assert!(
        f.labels().iter().any(|l| l.name == "INIDISP"),
        "the defaults are still there"
    );
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
    assert!(
        crate::workspace::workspace_path("games/My Game.sfc")
            .is_some_and(|p| p.ends_with("debugger/My Game.json"))
    );
}

/// A 512 KB `LoROM` with 2 KB of save RAM, F-Zero's shape: what the
/// clean-room description of Mesen2's label imports measured on.
fn fzero_shaped() -> Emulator {
    let mut rom = vec![0u8; 0x8_0000];
    rom[0x7FC0..0x7FD5].copy_from_slice(b"LUNA LABEL IMPORTS   ");
    rom[0x7FD5] = 0x20;
    rom[0x7FD7] = 0x09;
    rom[0x7FD8] = 0x01;
    rom[0x7FFC] = 0x00;
    rom[0x7FFD] = 0x80;
    let mut e = Emulator::new();
    e.load_rom_bytes_forced(rom, MapperKind::LoRom).unwrap();
    assert_eq!(e.memory_size(MemoryKind::SnesSaveRam).unwrap(), 0x800);
    e
}

#[test]
fn a_ca65_dbg_imports_as_mesen2_imports_it() {
    use MemoryKind::{SnesPrgRom as Rom, SnesSaveRam as Sram, SnesWorkRam as Wram, SpcRam};
    // Mesen2's measured results for this file on a LoROM cartridge with
    // save RAM (the clean-room description of its import).
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut e = fzero_shaped();
    e.set_label(Label {
        memory: MemoryKind::SnesWorkRam,
        address: 0x500,
        length: 1,
        name: "before".into(),
        comment: String::new(),
    })
    .unwrap();
    let r = e.load_label_file(&dir.join("mesen2_lo.dbg"), true).unwrap();
    assert_eq!(r.errors, 0);
    let at = |name: &str| {
        let l = e.labels().into_iter().find(|l| l.name == name)?;
        Some((l.memory, l.address, l.length))
    };
    for (name, want) in [
        ("Reset", (Rom, 0x0, 1)),
        ("Reset_2", (Rom, 0x30, 1)),
        ("@loop", (Rom, 0x3, 1)),
        ("@loop_2", (Rom, 0x10, 1)),
        ("Sub1", (Rom, 0x20, 1)),
        ("Table", (Rom, 0x8000, 16)),
        ("Words", (Rom, 0x8010, 4)),
        ("PlayerX", (Wram, 0x10, 2)),
        ("Buffer", (Wram, 0x2000, 256)),
        ("HiVar", (Wram, 0x1_0004, 1)),
        ("SaveSlot", (Sram, 0x0, 4)),
        ("SaveNoSize", (Sram, 0x8, 1)),
        ("SpcMain", (SpcRam, 0x200, 1)),
        ("SizedEqu", (Wram, 0x2100, 2)),
        ("RomViaRam", (Rom, 0x4000, 1)),
        ("_under", (Rom, 0x38, 1)),
        ("Fixed", (Rom, 0x100A, 1)),
    ] {
        assert_eq!(at(name), Some(want), "{name}");
    }
    for absent in [
        "Reset_3",
        "@loop_3",
        "MyReg",
        "CONST_A",
        "ResetAlias",
        "bad.name",
        "bad_name",
        "Neg",
        "Imported",
        "Unmapped",
        "1digit",
        "main",
        "before",
    ] {
        assert_eq!(at(absent), None, "{absent}");
    }
    assert!(at("INIDISP").is_some(), "the defaults come back first");
    // The comments of lo.s, next to the .dbg: the line's own and the ones
    // just above it.
    let comment = |m: MemoryKind, a: u32| {
        e.labels()
            .into_iter()
            .find(|l| l.memory == m && l.address == a)
            .map(|l| l.comment)
    };
    assert_eq!(comment(Rom, 0x0).as_deref(), Some("reset vector entry"));
    assert_eq!(comment(Rom, 0x8000).as_deref(), Some("a 16-byte table"));
}

#[test]
fn a_bass_sym_merges_as_mesen2_merges_it() {
    use MemoryKind::{
        SnesPrgRom as Rom, SnesRegister as Reg, SnesSaveRam as Sram, SnesWorkRam as Wram,
    };
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut e = fzero_shaped();
    e.set_label(Label {
        memory: MemoryKind::SnesWorkRam,
        address: 0x500,
        length: 1,
        name: "before".into(),
        comment: String::new(),
    })
    .unwrap();
    let r = e
        .load_label_file(&dir.join("mesen2_lo_bass.sym"), true)
        .unwrap();
    let at = |name: &str| {
        let l = e.labels().into_iter().find(|l| l.name == name)?;
        Some((l.memory, l.address))
    };
    for (name, want) in [
        ("Reset_loop", (Rom, 0x3)),
        ("Table", (Rom, 0x8000)),
        ("Buffer", (Wram, 0x2000)),
        ("PlayerX", (Wram, 0x10)),
        ("HiVar", (Wram, 0x1_0004)),
        ("SaveSlot", (Sram, 0x0)),
        ("MyReg", (Reg, 0x2100)),
        ("ShortAddr", (Rom, 0x10)),
        ("name_with_spaces___comment", (Rom, 0x40)),
        ("Dup", (Rom, 0x70)),
        ("SameAddr", (Rom, 0x0)),
        ("___under", (Rom, 0x90)),
        ("@loop", (Rom, 0x98)),
        ("before", (Wram, 0x500)),
    ] {
        assert_eq!(at(name), Some(want), "{name}");
    }
    for absent in [
        "Reset",
        "Unmapped",
        "HexPrefix",
        "1digit",
        "Tabbed",
        "INIDISP",
    ] {
        assert_eq!(at(absent), None, "{absent}");
    }
    // HexPrefix, 1digit, the TAB line, NoSpaceLine and the empty line.
    assert_eq!(r.errors, 5);
}

#[test]
fn label_files_next_to_the_rom_load_in_mesen2s_order() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let dir = std::env::temp_dir().join(format!("luna_sidecars_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rom = dir.join("game.sfc");
    std::fs::write(&rom, demo_lorom()).unwrap();
    std::fs::write(dir.join("game.mlb"), "SnesWorkRam:0300:FromMlb\n").unwrap();

    // A bass .sym goes into the labels; the .mlb after it starts over.
    std::fs::write(dir.join("game.sym"), "00808000 FromBass\n").unwrap();
    let mut e = Emulator::new();
    let info = e.load_rom(&rom).unwrap();
    assert!(info.symbols_loaded.is_none(), "not a WLA-DX file");
    let names: Vec<String> = e.labels().into_iter().map(|l| l.name).collect();
    assert!(names.contains(&"FromMlb".to_string()));
    assert!(
        !names.contains(&"FromBass".to_string()),
        "the .mlb resets the labels, as in Mesen2"
    );

    // A .dbg stands for the others: no .mlb then.
    std::fs::copy(fixtures.join("mesen2_lo.dbg"), dir.join("game.dbg")).unwrap();
    let info = e.load_rom(&rom).unwrap();
    assert!(info.labels_loaded.is_some_and(|r| r.imported > 0));
    let names: Vec<String> = e.labels().into_iter().map(|l| l.name).collect();
    assert!(names.contains(&"Reset".to_string()));
    assert!(!names.contains(&"FromMlb".to_string()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_spc700_steps_into_over_and_out() {
    use crate::SpcStepKind;
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.step(2000).unwrap();
    // $0200: CALL $0300; NOP; BRA $0204.  $0300: NOP; RET.
    e.write_memory(
        MemoryKind::SpcRam,
        0x200,
        &[0x3F, 0x00, 0x03, 0x00, 0x2F, 0xFE],
    )
    .unwrap();
    e.write_memory(MemoryKind::SpcRam, 0x300, &[0x00, 0x6F])
        .unwrap();
    // Stand the SPC700 on an instruction start, then move it to $0200.
    let r = e.step_spc(SpcStepKind::Into, 100_000).unwrap();
    assert!(
        r.hit
            .is_some_and(|h| h.kind == BreakKind::Step && h.cpu == BreakCpu::Spc)
    );
    e.set_spc_register("pc", 0x200).unwrap();
    let sp0 = e.spc700_state().unwrap().sp;
    let pc = |e: &mut Emulator, k| {
        let r = e.step_spc(k, 100_000).unwrap();
        let h = r.hit.expect("the step ends");
        assert_eq!(u32::from(e.spc700_state().unwrap().pc), h.pc);
        h.pc
    };
    assert_eq!(pc(&mut e, SpcStepKind::Over), 0x203, "over the CALL");
    assert_eq!(e.spc700_state().unwrap().sp, sp0, "back at the same depth");
    e.set_spc_register("pc", 0x200).unwrap();
    assert_eq!(pc(&mut e, SpcStepKind::Into), 0x300, "into the CALL");
    assert_eq!(pc(&mut e, SpcStepKind::Out), 0x203, "out of the routine");
    assert_eq!(pc(&mut e, SpcStepKind::Into), 0x204);
}

#[test]
fn the_spc700_call_stack_follows_calls_and_returns() {
    use crate::SpcStepKind;
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom()).unwrap();
    e.step(2000).unwrap();
    e.write_memory(
        MemoryKind::SpcRam,
        0x200,
        &[0x3F, 0x00, 0x03, 0x00, 0x2F, 0xFE],
    )
    .unwrap();
    e.write_memory(MemoryKind::SpcRam, 0x300, &[0x00, 0x6F])
        .unwrap();
    e.set_label(Label {
        memory: MemoryKind::SpcRam,
        address: 0x300,
        length: 1,
        name: "Play".into(),
        comment: String::new(),
    })
    .unwrap();
    e.step_spc(SpcStepKind::Into, 100_000).unwrap();
    e.set_spc_register("pc", 0x200).unwrap();
    assert!(e.spc_call_stack().is_empty(), "off by default");
    e.enable_spc_call_stack(true);
    // The CALL ran: one frame, shown at the routine's first instruction.
    e.step_spc(SpcStepKind::Into, 100_000).unwrap();
    assert_eq!(e.spc700_state().unwrap().pc, 0x300);
    let frames = e.spc_call_stack();
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert_eq!(
        (
            frames[0].pc,
            frames[0].from,
            frames[0].kind,
            frames[0].label.as_deref()
        ),
        (0x300, 0x200, "call", Some("Play"))
    );
    let rows = e.spc_call_stack_rows();
    assert_eq!(
        rows.iter()
            .map(|r| (r.function.as_str(), r.pc))
            .collect::<Vec<_>>(),
        [("Play ($0300)", 0x300), ("[bottom of stack]", 0x200)]
    );
    // The RET returns: empty again, back after the CALL.
    e.step_spc(SpcStepKind::Out, 100_000).unwrap();
    assert_eq!(e.spc700_state().unwrap().pc, 0x203);
    assert!(e.spc_call_stack().is_empty(), "{:?}", e.spc_call_stack());
}

/// Each byte counts its reads, writes and code reads, on the byte and not
/// the address; a reset starts the counts again.
#[test]
fn access_counters_count_on_the_byte_behind_the_address() {
    use crate::memory::MemoryKind;
    // $8000: LDA $0010 ; STA $0011 ; BRA $8000
    let code = [0xAD, 0x10, 0x00, 0x8D, 0x11, 0x00, 0x80, 0xF8];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    assert!(e.access_counters(MemoryKind::SnesWorkRam, 0, 1).is_err());
    e.enable_access_counters(true).unwrap();
    e.step(300).unwrap();
    let rom = e.access_counters(MemoryKind::SnesPrgRom, 0, 8).unwrap();
    let loops = rom[0].exec;
    assert!(loops > 50);
    // Opcode and operands are code reads, never data reads.
    for b in &rom[..3] {
        assert_eq!((b.exec, b.read), (loops, 0));
    }
    let ram = e.access_counters(MemoryKind::SnesWorkRam, 0x10, 2).unwrap();
    assert_eq!((ram[0].read, ram[1].write), (loops, loops));
    assert!(ram[1].last_write > ram[0].last_read && ram[0].last_read > 0);
    // Every mirror shows the same byte.
    let bus = |a| e.access_counters(MemoryKind::SnesMemory, a, 1).unwrap()[0];
    assert_eq!(bus(0x7E_0010), ram[0]);
    assert_eq!(bus(0x80_0010), ram[0]);
    assert_eq!(bus(0x00_8000), rom[0]);
    assert_eq!(bus(0x00_5000), AccessCounter::default());

    e.reset().unwrap();
    let ram = e.access_counters(MemoryKind::SnesWorkRam, 0x10, 1).unwrap();
    assert_eq!(ram[0], AccessCounter::default());
    e.enable_access_counters(false).unwrap();
    assert!(!e.access_counters_enabled());
}

/// A frozen address drops the writes through it (Mesen2's freeze): the
/// byte keeps the value a debugger gave it, its mirrors stay writable.
#[test]
fn a_frozen_address_drops_the_writes_through_it() {
    use crate::memory::MemoryKind;
    // $8000: LDA #$05 ; STA $0011 ; STA $0012 ; BRA $8000
    let code = [0xA9, 0x05, 0x8D, 0x11, 0x00, 0x8D, 0x12, 0x00, 0x80, 0xF6];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.write_memory(MemoryKind::SnesWorkRam, 0x11, &[0x33, 0x33])
        .unwrap();
    e.write_memory(MemoryKind::SpcRam, 0x10, &[0x5A, 0x5A])
        .unwrap();
    e.set_write_freeze(MemoryKind::SnesMemory, 0x00_0011, 1, true)
        .unwrap();
    // The mirror of $00:0012, not the address the program writes.
    e.set_write_freeze(MemoryKind::SnesMemory, 0x7E_0012, 1, true)
        .unwrap();
    e.set_write_freeze(MemoryKind::SpcMemory, 0x10, 1, true)
        .unwrap();
    assert_eq!(
        e.write_freezes(MemoryKind::SnesMemory).unwrap(),
        [(0x11, 0x11), (0x7E_0012, 0x7E_0012)]
    );
    assert!(
        e.set_write_freeze(MemoryKind::SnesWorkRam, 0, 1, true)
            .is_err()
    );
    e.step(20_000).unwrap();
    let ram = |e: &Emulator| e.read_memory(MemoryKind::SnesWorkRam, 0x11, 2).unwrap();
    assert_eq!(ram(&e), [0x33, 0x05]);
    // The IPL ROM clears the zero page; the frozen byte stays.
    assert_eq!(
        e.read_memory(MemoryKind::SpcRam, 0x10, 2).unwrap(),
        [0x5A, 0]
    );
    // A debugger's write still lands; a reset keeps the freeze.
    e.write_memory(MemoryKind::SnesWorkRam, 0x11, &[0x44])
        .unwrap();
    e.reset().unwrap();
    e.step(100).unwrap();
    assert_eq!(ram(&e)[0], 0x44);
    assert!(e.write_frozen(MemoryKind::SnesMemory, 0x11).unwrap());
    e.set_write_freeze(MemoryKind::SnesMemory, 0x11, 1, false)
        .unwrap();
    e.step(100).unwrap();
    assert_eq!(ram(&e)[0], 0x05);
}

/// Memory Search narrows candidates filter by filter, against the previous
/// search, a value or an address, and undoes them.
#[test]
fn memory_search_narrows_and_undoes() {
    use crate::memory::MemoryKind;
    use crate::memory_search::{SearchFilter, SearchFormat, SearchOperator, SearchTarget};
    // $8000: INC $0010 ; BRA $8000 — one byte counts up.
    let code = [0xEE, 0x10, 0x00, 0x80, 0xFB];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    assert!(e.mem_search_start(MemoryKind::SnesMemory).is_err());
    assert_eq!(
        e.mem_search_start(MemoryKind::SnesWorkRam).unwrap(),
        0x2_0000
    );
    let byte = SearchFormat::default();
    let changed = SearchFilter {
        target: SearchTarget::PreviousSearch,
        operator: SearchOperator::NotEqual,
    };
    e.step(7).unwrap();
    assert_eq!(e.mem_search_filter(byte, changed).unwrap(), 1);
    let row = e.mem_search_rows(0, 10, byte, Some(changed)).unwrap()[0];
    assert_eq!(row.offset, 0x10);
    // Unchanged since the filter: the preview says it no longer matches.
    assert_eq!(row.matches, Some(false));
    let v = row.value;
    let equal = |target| SearchFilter {
        target,
        operator: SearchOperator::Equal,
    };
    assert_eq!(
        e.mem_search_filter(byte, equal(SearchTarget::Value(v + 1)))
            .unwrap(),
        0
    );
    assert_eq!(e.mem_search_undo().unwrap(), 1);
    assert_eq!(e.mem_search_undo().unwrap(), 0x2_0000);
    assert!(e.mem_search_undo().is_err());
    // 16-bit: the address of a value equal to the one at $11 (zero).
    let word = SearchFormat {
        size: 2,
        signed: true,
    };
    let n = e
        .mem_search_filter(word, equal(SearchTarget::Address(0x11)))
        .unwrap();
    assert!(n > 0x1_0000 && n < 0x2_0000, "{n}");
    assert_eq!(e.mem_search_count().unwrap(), (n, 1));
}

/// The Memory Viewer's data: colours by access with their fade, frozen
/// bytes, Find with wildcards and filters, Navigate to, edits and Undo.
#[test]
fn the_memory_viewer_colours_finds_and_undoes() {
    use crate::memory::MemoryKind;
    use crate::memory_view::{
        AccessKind, FadeSpeed, FindData, FindFilters, HighlightOptions, NavTarget,
    };
    // $8000: STZ $0012 ; then $8003: LDA $0010 ; STA $0011 ; BRA $8003
    let code = [
        0x9C, 0x12, 0x00, 0xAD, 0x10, 0x00, 0x8D, 0x11, 0x00, 0x80, 0xF8,
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.enable_access_counters(true).unwrap();
    e.set_write_freeze(MemoryKind::SnesMemory, 0x7E_0013, 1, true)
        .unwrap();
    e.step(100).unwrap();
    let opts = HighlightOptions::default();
    let v = e
        .memory_view(MemoryKind::SnesMemory, 0x7E_0010, 4, &opts)
        .unwrap();
    assert_eq!(v[0].access, Some((AccessKind::Read, 1.0)));
    assert_eq!(v[1].access, Some((AccessKind::Write, 1.0)));
    assert_eq!(v[2].access, Some((AccessKind::Write, 1.0)));
    assert!(v[3].frozen && !v[2].frozen);
    let rom = e.memory_view(MemoryKind::SnesPrgRom, 0, 1, &opts).unwrap();
    assert_eq!(rom[0].access, Some((AccessKind::Exec, 1.0)));
    // $12 was written once: 250 frames later the Fast window (120) is
    // over, the Normal one (300) in its last fifth, fading; Slow and Do
    // not fade still at full strength. $10, read every loop, stays fresh.
    for _ in 0..250 {
        e.step_until_frame(1_000_000).unwrap();
    }
    let at = |fade, a| {
        let o = HighlightOptions { fade, ..opts };
        e.memory_view(MemoryKind::SnesWorkRam, a, 1, &o).unwrap()[0].access
    };
    assert_eq!(at(FadeSpeed::Fast, 0x12), None);
    let (k, s) = at(FadeSpeed::Normal, 0x12).unwrap();
    assert!(k == AccessKind::Write && s > 0.7 && s < 0.9, "{s}");
    assert_eq!(at(FadeSpeed::Slow, 0x12), Some((AccessKind::Write, 1.0)));
    assert_eq!(
        at(FadeSpeed::DoNotFade, 0x12),
        Some((AccessKind::Write, 1.0))
    );
    assert_eq!(at(FadeSpeed::Fast, 0x10), Some((AccessKind::Read, 1.0)));
    let tip = e.memory_tooltip(MemoryKind::SnesMemory, 0x7E_0010).unwrap();
    assert!(
        tip.contains("SnesWorkRam $10") && tip.contains("R: "),
        "{tip}"
    );

    // Find: the program's bytes, a wildcard in the middle.
    let none = FindFilters::default();
    let q = FindData::Hex(vec![Some(0x8D), None, Some(0x00)]);
    assert_eq!(
        e.memory_find(MemoryKind::SnesPrgRom, 0, &q, &none, None, false)
            .unwrap(),
        Some((6, 3))
    );
    // Only bytes executed: the operands count as executed too.
    let executed = FindFilters {
        executed: true,
        ..none
    };
    assert_eq!(
        e.memory_find(MemoryKind::SnesPrgRom, 0, &q, &executed, None, false)
            .unwrap(),
        Some((6, 3))
    );
    let text = FindData::Text {
        text: "luna api".into(),
        case_sensitive: false,
    };
    assert_eq!(
        e.memory_find(MemoryKind::SnesPrgRom, 0, &text, &none, None, true)
            .unwrap(),
        Some((0x7FC0, 8))
    );
    // Navigate: the next written block after $10 is $11-$12 (from $11,
    // the block it sits in is skipped and the jump wraps around to it).
    assert_eq!(
        e.memory_navigate(
            MemoryKind::SnesWorkRam,
            0x10,
            NavTarget::Write,
            true,
            FadeSpeed::Normal
        )
        .unwrap(),
        Some(0x11)
    );
    // Edits and Undo.
    let before = e.read_memory(MemoryKind::SnesWorkRam, 0x100, 2).unwrap();
    e.memory_edit(MemoryKind::SnesWorkRam, 0x100, &[1, 2])
        .unwrap();
    e.memory_edit(MemoryKind::SnesWorkRam, 0x101, &[9]).unwrap();
    assert_eq!(e.memory_undo_depth(), 2);
    assert!(e.memory_undo().unwrap());
    assert_eq!(
        e.read_memory(MemoryKind::SnesWorkRam, 0x100, 2).unwrap(),
        [1, 2]
    );
    assert!(e.memory_undo().unwrap());
    assert_eq!(
        e.read_memory(MemoryKind::SnesWorkRam, 0x100, 2).unwrap(),
        before
    );
    assert!(!e.memory_undo().unwrap());
    assert!(e.memory_import(MemoryKind::SnesMemory, &[0]).is_err());
    assert!(e.memory_import(MemoryKind::SnesCgRam, &[0; 0x201]).is_err());
    assert_eq!(e.memory_import(MemoryKind::SnesCgRam, &[7; 4]).unwrap(), 4);
    assert_eq!(
        e.memory_dump_name(MemoryKind::SnesWorkRam),
        "LUNA API TEST DEMO - SnesWorkRam.dmp"
    );
}

/// `CLC; XCE; REP #$30; LDA #$1234; STA $0010; LDA $0010; BRA *`.
fn trace_demo() -> Emulator {
    let code = [
        0x18, 0xFB, 0xC2, 0x30, 0xA9, 0x34, 0x12, 0x8D, 0x10, 0x00, 0xAD, 0x10, 0x00, 0x80, 0xFE,
    ];
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e
}

/// The text of each row, up to the registers.
fn trace_texts(e: &Emulator) -> Vec<String> {
    e.trace_logger_rows(100)
        .iter()
        .map(|r| {
            r.text
                .split(" A:")
                .next()
                .unwrap_or("")
                .trim_end()
                .to_string()
        })
        .collect()
}

#[test]
fn the_trace_logger_writes_mesen2s_rows() {
    let mut e = trace_demo();
    let options = TraceOptions {
        use_labels: false,
        ..TraceOptions::default()
    };
    e.trace_logger_start(TraceCpu::Snes, &options).unwrap();
    e.step(7).unwrap();
    assert_eq!(
        trace_texts(&e),
        [
            "CLC",
            "XCE",
            "REP #$30",
            "LDA #$1234",
            // The value is the one before the instruction, both bytes.
            "STA $0010 [$000010] = $0000",
            "LDA $0010 [$000010] = $1234",
            "BRA $00800D",
        ]
    );
    let rows = e.trace_logger_rows(2);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].pc, 0x00_800D);
    assert_eq!(rows[1].byte_code, [0x80, 0xFE]);
    assert!(rows[0].row_id < rows[1].row_id);
    assert!(
        rows[0]
            .text
            .contains("A:1234 X:0000 Y:0000 S:01FF D:0000 DB:00 P:nvmxdIzC"),
        "{}",
        rows[0].text
    );
    // A label names the effective address.
    e.trace_logger_clear();
    e.set_label(Label {
        memory: MemoryKind::SnesWorkRam,
        address: 0x10,
        length: 2,
        name: "counter".into(),
        comment: String::new(),
    })
    .unwrap();
    e.trace_logger_start(TraceCpu::Snes, &TraceOptions::default())
        .unwrap();
    e.reset().unwrap();
    e.step(6).unwrap();
    assert_eq!(trace_texts(&e)[5], "LDA $0010 [counter] = $1234");
}

#[test]
fn a_trace_condition_holds_at_the_fetch_or_at_an_access() {
    let mut e = trace_demo();
    let start = |e: &mut Emulator, condition: &str| {
        e.trace_logger_stop(TraceCpu::Snes);
        e.trace_logger_start(
            TraceCpu::Snes,
            &TraceOptions {
                condition: condition.into(),
                use_labels: false,
                ..TraceOptions::default()
            },
        )
        .unwrap();
    };
    // At the opcode fetch: `address` is the instruction's.
    start(&mut e, "address == $800A");
    e.step(9).unwrap();
    assert_eq!(trace_texts(&e), ["LDA $0010 [$000010] = $1234"]);
    // On an access: the write to $0011 logs the STA, once (work RAM kept
    // the first run's value across the reset).
    e.trace_logger_clear();
    e.reset().unwrap();
    start(&mut e, "iswrite && address == $11");
    e.step(9).unwrap();
    assert_eq!(trace_texts(&e), ["STA $0010 [$000010] = $1234"]);
    // An invalid condition is refused.
    assert!(
        e.trace_logger_start(
            TraceCpu::Snes,
            &TraceOptions {
                condition: ")(".into(),
                ..TraceOptions::default()
            },
        )
        .is_err()
    );
}

#[test]
fn the_trace_file_prefixes_the_pc_and_aligns_on_the_whole_line() {
    let dir = std::env::temp_dir().join(format!("luna-trace-file-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("trace.txt");
    let mut e = trace_demo();
    e.trace_logger_start(
        TraceCpu::Snes,
        &TraceOptions {
            format: Some("[Disassembly][Align,20]|".into()),
            ..TraceOptions::default()
        },
    )
    .unwrap();
    e.trace_file_start(&path).unwrap();
    e.step(3).unwrap();
    e.trace_file_stop().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        text,
        "008000  CLC         |\n008001  XCE         |\n008002  REP #$30    |\n"
    );
    // The window's rows align from their own start.
    assert_eq!(e.trace_logger_rows(1)[0].text, "REP #$30            |");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The JSON example of the guide's MCP page, row for row.
#[test]
fn the_trace_logger_window_rows_match_the_guide() {
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(
        &[0x78, 0x9C, 0x00, 0x42, 0x9C, 0x0C, 0x42, 0x9C, 0x0B, 0x42],
        None,
    ))
    .unwrap();
    e.trace_logger_start(TraceCpu::Snes, &TraceOptions::default())
        .unwrap();
    e.step(4).unwrap();
    let rows = e.trace_logger_rows(2);
    assert_eq!(rows[0].row_id, 2);
    assert_eq!(rows[0].pc, 0x8004);
    assert!(
        rows[0]
            .text
            .starts_with("STZ $420C [HDMAEN] = $9C               A:0000"),
        "{:?}",
        rows[0].text
    );
}

/// Backdrop turned red in forced blank, screen switched on, then `STA $2118`
/// in a loop: a VRAM write while the picture is drawn (strict rule R1).
fn strict_fault_rom() -> Vec<u8> {
    demo_lorom_with(
        &[
            0xA9, 0x80, 0x8D, 0x00, 0x21, // forced blank
            0x9C, 0x21, 0x21, // STZ $2121
            0xA9, 0x1F, 0x8D, 0x22, 0x21, 0xA9, 0x00, 0x8D, 0x22, 0x21, // red
            0xA9, 0x0F, 0x8D, 0x00, 0x21, // screen on
            0x8D, 0x18, 0x21, 0x80, 0xFB, // loop: STA $2118
        ],
        None,
    )
}

fn run_frames(e: &mut Emulator, frames: u64) {
    while e.frame_count().unwrap() < frames {
        e.step_until_frame(FRAME_STEP_BUDGET).unwrap();
    }
}

#[test]
fn strict_mode_reports_a_fault_and_leaves_the_frame_hash_untouched() {
    let mut plain = Emulator::new();
    plain.load_rom_bytes(strict_fault_rom()).unwrap();
    assert!(!plain.hw_strict_enabled().unwrap());
    let mut strict = Emulator::new();
    strict.load_rom_bytes(strict_fault_rom()).unwrap();
    strict.enable_hw_strict().unwrap();
    assert!(strict.hw_strict_enabled().unwrap());

    run_frames(&mut plain, 4);
    run_frames(&mut strict, 4);
    assert_eq!(
        plain.frame_hash(false).unwrap(),
        strict.frame_hash(false).unwrap(),
        "the journal only observes"
    );
    assert_eq!(
        plain.state().stats.total_mclk,
        strict.state().stats.total_mclk
    );

    let report = strict.take_hw_faults().unwrap();
    assert_eq!(report.overflow, 0);
    assert_eq!(report.faults.len(), 1, "one site, folded: {report:?}");
    let f = &report.faults[0];
    assert_eq!(
        (f.rule, f.pc.as_str(), f.addr.as_str()),
        ("R1", "$00:8017", "$2118")
    );
    assert_eq!(f.origin, "cpu");
    assert!(f.count > 100, "folded count {}", f.count);
    assert_eq!(report.occurrences(), f.count);
    // Drained: the next take is empty; a journal that is off reports none.
    assert!(strict.take_hw_faults().unwrap().faults.is_empty());
    assert!(plain.take_hw_faults().unwrap().faults.is_empty());
}

/// Forced blank; `DMA` 64 bytes of the ROM itself (non-zero) to VRAM byte
/// `$4000` through channel 0 (`STA $420B` at `$00:8031`, so the transfer runs at `$00:8034`); then `OBSEL` = 1,
/// which makes sprite character 0 (every OAM entry at power-on) draw there.
fn provenance_dma_rom() -> Vec<u8> {
    demo_lorom_with(
        &[
            0xA9, 0x80, 0x8D, 0x00, 0x21, 0xA9, 0x80, 0x8D, 0x15, 0x21, 0x9C, 0x16, 0x21, 0xA9,
            0x20, 0x8D, 0x17, 0x21, 0xA9, 0x01, 0x8D, 0x00, 0x43, 0xA9, 0x18, 0x8D, 0x01, 0x43,
            0x9C, 0x02, 0x43, 0xA9, 0x80, 0x8D, 0x03, 0x43, 0x9C, 0x04, 0x43, 0xA9, 0x40, 0x8D,
            0x05, 0x43, 0x9C, 0x06, 0x43, 0xA9, 0x01, 0x8D, 0x0B, 0x42, 0x8D, 0x01, 0x21, 0xA9,
            0x0F, 0x8D, 0x00, 0x21, 0x80, 0xFE,
        ],
        None,
    )
}

/// Forced blank; `STA $2118` / `$2119` 32 times from VRAM word 0 (the
/// tile sprite character 0 draws at `OBSEL` = 0); screen on.
fn provenance_cpu_rom() -> Vec<u8> {
    demo_lorom_with(
        &[
            0xA9, 0x80, 0x8D, 0x00, 0x21, 0xA9, 0x80, 0x8D, 0x15, 0x21, 0x9C, 0x16, 0x21, 0x9C,
            0x17, 0x21, 0xA2, 0x10, 0xA9, 0xFF, 0x8D, 0x18, 0x21, 0x8D, 0x19, 0x21, 0xCA, 0xD0,
            0xF5, 0xA9, 0x0F, 0x8D, 0x00, 0x21, 0x80, 0xFE,
        ],
        None,
    )
}

#[test]
fn vram_provenance_names_the_dma_behind_a_tile_and_leaves_frames_alone() {
    let mut plain = Emulator::new();
    plain.load_rom_bytes(provenance_dma_rom()).unwrap();
    let mut prov = Emulator::new();
    prov.load_rom_bytes(provenance_dma_rom()).unwrap();
    assert!(!prov.vram_provenance_enabled().unwrap());
    prov.enable_vram_provenance(true).unwrap();
    assert!(prov.vram_provenance_enabled().unwrap());

    run_frames(&mut plain, 4);
    run_frames(&mut prov, 4);
    assert_eq!(
        plain.frame_hash(false).unwrap(),
        prov.frame_hash(false).unwrap(),
        "the journal only observes"
    );
    assert_eq!(
        plain.state().stats.total_mclk,
        prov.state().stats.total_mclk
    );

    let report = prov.take_vram_provenance().unwrap();
    assert_eq!(report.overflow, 0);
    assert_eq!(report.entries.len(), 1, "{report:?}");
    let e = &report.entries[0];
    assert_eq!((e.rule, e.tile_addr.as_str(), e.sprite), ("S4", "$4000", 0));
    assert_eq!(e.obsel, 1);
    let w = e.last_write.as_ref().unwrap();
    assert_eq!(w.origin, "dma0");
    // The transfer starts at the instruction after `STA $420B`.
    assert_eq!(w.pc, "$00:8034");
    assert_eq!(w.source.as_deref(), Some("$00:801F"), "last byte of tile 0");
    assert_eq!((w.obsel, w.bytes_written), (0, 32));
    // Drained; a journal that is off reports nothing.
    assert!(prov.take_vram_provenance().unwrap().entries.is_empty());
    assert!(plain.take_vram_provenance().unwrap().entries.is_empty());
}

#[test]
fn vram_provenance_flags_unwritten_content_and_a_cpu_upload_is_clean() {
    // Content nobody wrote (poked before the journal starts), drawn by the
    // power-on sprites: S1. The writes of strict_fault_rom come while the
    // picture is drawn, so the console drops them and they tag nothing.
    let mut e = Emulator::new();
    e.load_rom_bytes(strict_fault_rom()).unwrap();
    e.poke_vram(0, &[0xAA; 32]).unwrap();
    e.enable_vram_provenance(true).unwrap();
    run_frames(&mut e, 3);
    let report = e.take_vram_provenance().unwrap();
    assert_eq!(report.entries.len(), 1, "{report:?}");
    let f = &report.entries[0];
    assert_eq!((f.rule, f.tile_addr.as_str()), ("S1", "$0000"));
    assert!(f.last_write.is_none());

    // The same tile filled by the CPU in forced blank: clean.
    let mut c = Emulator::new();
    c.load_rom_bytes(provenance_cpu_rom()).unwrap();
    c.enable_vram_provenance(true).unwrap();
    run_frames(&mut c, 3);
    assert!(c.take_vram_provenance().unwrap().entries.is_empty());
    assert_eq!(c.peek_vram(0, 4).unwrap(), vec![0xFF; 4]);
}

#[test]
fn peek_ppu_register_reads_what_the_game_wrote_and_refuses_the_rest() {
    let mut e = Emulator::new();
    assert!(matches!(e.peek_ppu_register(0x2101), Err(ApiError::NoRom)));
    // LDA #$63; STA $2101; LDA #$11; STA $212C; BRA -2.
    let code = [
        0xA9, 0x63, 0x8D, 0x01, 0x21, 0xA9, 0x11, 0x8D, 0x2C, 0x21, 0x80, 0xFE,
    ];
    e.load_rom_bytes(demo_lorom_with(&code, None)).unwrap();
    e.step_until_frame(1_000_000).unwrap();
    assert_eq!(e.peek_ppu_register(0x2101).unwrap(), 0x63);
    assert_eq!(e.peek_ppu_register(0x212C).unwrap(), 0x11);
    assert_eq!(
        e.peek_ppu_registers(0x212C, 2).unwrap(),
        vec![0x11, e.state().ppu.ts]
    );
    assert_eq!(e.peek_ppu_register(0x2100).unwrap(), e.state().ppu.inidisp);
    for reg in [0x2102, 0x2104, 0x2107, 0x2132, 0x2134, 0x4200] {
        let err = e.peek_ppu_register(reg).unwrap_err().to_string();
        assert!(err.contains(&format!("${reg:04X}")), "{err}");
        assert!(err.contains("supported"), "{err}");
    }
    assert!(e.peek_ppu_registers(0x2133, 2).is_err());
}

/// A PC folds onto a label only through banks that show the same ROM byte
/// (`OpenSNES`, 4 MB `LoROM` profile): in a 4 MB `LoROM`, `$82` shows ROM
/// bank 2 and `$C2` bank 66, so code in `$82` is never credited to a table
/// labelled in `$C2`; in a `HiROM` the two are one bank and still fold. A
/// 2 MB `LoROM` wraps bank 66 onto bank 2, so it folds there too.
#[test]
fn rom_mirrors_follow_the_cartridge_mapping() {
    let syms = "[labels]\n82:a000 code_fn\nc2:a140 data_table\n";
    let folded = |kind: luna_core::MapperKind, size: usize, syms_first: bool| {
        let mut e = Emulator::new();
        if syms_first {
            e.load_symbols_str(syms);
        }
        e.load_rom_bytes_forced(vec![0; size], kind)
            .expect("rom loads");
        if !syms_first {
            e.load_symbols_str(syms);
        }
        e.symbol_for_addr(0x82_A1F6)
    };
    for syms_first in [false, true] {
        let lorom4 = folded(luna_core::MapperKind::LoRom, 4 << 20, syms_first);
        assert_eq!(lorom4.as_deref(), Some("code_fn+0x1F6"), "4 MB LoROM");
        let lorom2 = folded(luna_core::MapperKind::LoRom, 2 << 20, syms_first);
        assert_eq!(lorom2.as_deref(), Some("data_table+0xB6"), "2 MB LoROM");
        let hirom = folded(luna_core::MapperKind::HiRom, 4 << 20, syms_first);
        assert_eq!(hirom.as_deref(), Some("data_table+0xB6"), "HiROM");
    }
    // Without a cartridge the bank-only rule stays.
    let mut e = Emulator::new();
    e.load_symbols_str(syms);
    assert_eq!(
        e.symbol_for_addr(0x82_A1F6).as_deref(),
        Some("data_table+0xB6")
    );
}

/// The DRAM refresh halts a CPU parked in `WAI` too (kit, frame gauge):
/// a ROM that parks for good spends every master clock of a frame either
/// in `WAI` or in the refresh, and `refresh_in_wai_mclk` carries the whole
/// refresh, so `idle_mclk + refresh_in_wai_mclk` is the frame.
#[test]
fn the_refresh_of_a_parked_cpu_is_counted_apart() {
    // $8000: SEI ; WAI ; BRA $8001 — no interrupt is ever enabled.
    let mut e = Emulator::new();
    e.load_rom_bytes(demo_lorom_with(&[0x78, 0xCB, 0x80, 0xFD], None))
        .unwrap();
    e.step_until_frame(1_000_000).unwrap();
    e.enable_profile_worst(0).unwrap();
    for _ in 0..3 {
        e.step_until_frame(1_000_000).unwrap();
    }
    let r = e.take_profile().unwrap();
    assert_eq!(r.frame_series.len(), 3, "{:?}", r.frame_series);
    for f in &r.frame_series {
        // 262 lines × 40 master clocks.
        assert_eq!(f.refresh_mclk, 262 * 40, "{f:?}");
        assert_eq!(f.refresh_in_wai_mclk, f.refresh_mclk, "{f:?}");
        assert_eq!(f.idle_mclk + f.refresh_in_wai_mclk, f.total_mclk, "{f:?}");
    }
}
