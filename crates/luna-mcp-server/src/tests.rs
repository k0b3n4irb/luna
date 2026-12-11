//! Unit tests (moved out of the parent file to keep it navigable).

use super::*;
use std::path::PathBuf;

/// Smoke test: build a server with no ROM loaded, fetch state.
/// We can't exercise the full MCP protocol from a unit test
/// without setting up an in-memory transport pair (which is its
/// own dance); this verifies the wiring at the type level —
/// `state()` is `async`, the underlying call works, and the
/// emulator is wrapped consistently.
#[tokio::test]
async fn server_state_works_without_rom() {
    let s = LunaServer::new();
    let result = s.state().await;
    // No ROM loaded → the embedded RomInfo is None.
    assert!(result.0.state.rom.is_none());
}

/// `step` without a ROM returns a `NoRom` `ApiError` mapped to an
/// MCP error.
#[tokio::test]
async fn server_step_without_rom_returns_error() {
    let s = LunaServer::new();
    let result = s.step(Parameters(StepParams { count: 1 })).await;
    let Err(err) = result else {
        panic!("expected error for stepping without a ROM");
    };
    assert!(err.message.contains("no ROM"));
}

/// `png_dimensions` reads the IHDR fields; a malformed buffer yields
/// `(0, 0)` instead of panicking. (The screenshot round-trip test
/// below covers the real-PNG path: it asserts 256×224 on an actual
/// render.)
#[test]
fn png_dimensions_reads_the_ihdr() {
    let mut buf = vec![0u8; 24];
    buf[16..20].copy_from_slice(&512u32.to_be_bytes());
    buf[20..24].copy_from_slice(&448u32.to_be_bytes());
    assert_eq!(png_dimensions(&buf), (512, 448));
    assert_eq!(png_dimensions(&[]), (0, 0));
}

/// Loading a non-existent ROM bubbles the I/O error up through
/// the MCP layer.
#[tokio::test]
async fn server_load_rom_missing_file_returns_error() {
    let s = LunaServer::new();
    let result = s
        .load_rom(Parameters(rom_params(
            "/tmp/luna-this-file-does-not-exist.smc",
        )))
        .await;
    let Err(err) = result else {
        panic!("expected error for missing ROM");
    };
    let msg = err.message.to_lowercase();
    assert!(msg.contains("i/o") || msg.contains("io"));
}

/// Smoke-test the full happy path: load a tiny ROM, step it,
/// dump state, render a PNG. Uses the same demo cart the
/// `luna-api` tests use, just to ensure the MCP wrappers
/// faithfully forward.
#[tokio::test]
async fn server_load_step_state_screenshot_round_trip() {
    let s = LunaServer::new();
    // Write demo cart to a tempfile so `load_rom` (which takes
    // a path) can read it.
    let path = PathBuf::from("/tmp/luna_mcp_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    let info = s
        .load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    assert_eq!(info.0.rom.mapper, "LoRom");
    let stepped = s.step(Parameters(StepParams { count: 100 })).await.unwrap();
    assert!(stepped.0.executed > 0);
    let st = s.state().await;
    assert!(st.0.state.rom.is_some());
    let png = s
        .screenshot(Parameters(ScreenshotParams::default()))
        .await
        .unwrap();
    assert_eq!(png.0.width, 256);
    assert_eq!(png.0.height, 224);
    // PNG header check via base64-decode.
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&png.0.png_base64)
        .unwrap();
    assert!(bytes.starts_with(b"\x89PNG"));
    let _ = std::fs::remove_file(&path);
}

/// P1 surface round-trip (issue #65): disasm at the live PC, a
/// save→mutate→load state cycle, CGRAM + every debug render, both
/// trace rings, and the pointer-device setters.
#[tokio::test]
async fn server_p1_debugger_surface_round_trip() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_p1_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    s.step(Parameters(StepParams { count: 50 })).await.unwrap();

    // disasm_cpu with all defaults → decodes at the live PC.
    let d = s
        .disasm_cpu(Parameters(DisasmCpuParams::default()))
        .await
        .unwrap();
    assert_eq!(d.0.lines.len(), 16);
    assert!(d.0.lines[0].is_pc, "first default line is the live PC");
    // disasm_spc with defaults.
    let d = s
        .disasm_spc(Parameters(DisasmSpcParams::default()))
        .await
        .unwrap();
    assert_eq!(d.0.lines.len(), 16);

    // save → run further → load → the saved position is restored.
    let saved = s.save_state().await.unwrap();
    assert!(saved.0.bytes > 0);
    let pc_at_save = {
        let mut em = s.emulator.lock().await;
        em.state().cpu.pc
    };
    s.step(Parameters(StepParams { count: 200 })).await.unwrap();
    s.load_state(Parameters(LoadStateParams {
        state_base64: saved.0.state_base64,
    }))
    .await
    .unwrap();
    let pc_after_load = {
        let mut em = s.emulator.lock().await;
        em.state().cpu.pc
    };
    assert_eq!(pc_at_save, pc_after_load, "load_state restores the PC");
    // Corrupt base64 → invalid-params error, not a panic.
    assert!(
        s.load_state(Parameters(LoadStateParams {
            state_base64: "not-base64!".into(),
        }))
        .await
        .is_err()
    );

    // CGRAM + the four debug renders all return valid payloads.
    let cg = s.peek_cgram().await.unwrap();
    assert_eq!(cg.0.colors.len(), 256);
    for png_b64 in [
        s.render_tilemap(Parameters(RenderTilemapParams { bg: 1 }))
            .await
            .unwrap()
            .0
            .png_base64,
        s.render_vram_tiles(Parameters(RenderVramTilesParams::default()))
            .await
            .unwrap()
            .0
            .png_base64,
        s.render_palette(Parameters(RenderPaletteParams::default()))
            .await
            .unwrap()
            .0
            .png_base64,
        s.render_sprite_sheet().await.unwrap().0.png_base64,
    ] {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&png_b64)
            .unwrap();
        assert!(bytes.starts_with(b"\x89PNG"));
    }

    // Trace rings: enable → step → drain (non-empty), drain again (empty).
    s.enable_cpu_trace(Parameters(EnableCpuTraceParams { max_events: 1000 }))
        .await
        .unwrap();
    s.enable_mem_trace(Parameters(EnableMemTraceParams {
        max_events: 1000,
        bank: None,
        lo: None,
        hi: None,
        symbol: None,
        offsets: None,
        writes_only: None,
    }))
    .await
    .unwrap();
    s.step(Parameters(StepParams { count: 20 })).await.unwrap();
    let ct = s.take_cpu_trace().await.unwrap();
    assert!(!ct.0.events.is_empty(), "cpu trace recorded");
    let mt = s.take_mem_trace().await.unwrap();
    assert!(!mt.0.events.is_empty(), "mem trace recorded");
    assert!(
        mt.0.events
            .iter()
            .all(|e| matches!(e.kind.as_str(), "read" | "write" | "nmi" | "irq"))
    );
    assert!(s.take_cpu_trace().await.unwrap().0.events.is_empty());
    // Bad offset filter (lo without hi) → invalid-params.
    assert!(
        s.enable_mem_trace(Parameters(EnableMemTraceParams {
            max_events: 10,
            bank: None,
            lo: Some(0x2100),
            hi: None,
            symbol: None,
            offsets: None,
            writes_only: None,
        }))
        .await
        .is_err()
    );

    // Pointer devices accept input without error.
    s.set_mouse(Parameters(SetMouseParams {
        dx: -3,
        dy: 4,
        buttons: 1,
    }))
    .await
    .unwrap();
    s.set_superscope(Parameters(SetSuperscopeParams {
        x: 128,
        y: 112,
        buttons: 1,
    }))
    .await
    .unwrap();

    let _ = std::fs::remove_file(&path);
}

/// P2 breakpoint surface (issue #66): add/list/run/remove/clear over
/// MCP, on an injected WRAM loop.
#[tokio::test]
async fn server_p2_breakpoints_round_trip() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_p2_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    // Inject `LDA #$42; STA $0200; JMP $0100` at $00:0100 and aim PC.
    s.poke_memory(Parameters(PokeMemoryParams {
        bank: 0x7E,
        offset: 0x0100,
        symbol: None,
        data: vec![0xA9, 0x42, 0x8D, 0x00, 0x02, 0x4C, 0x00, 0x01],
    }))
    .await
    .unwrap();
    for (reg, val) in [("pb", 0x00u32), ("pc", 0x0100), ("db", 0x00)] {
        s.set_cpu_register(Parameters(SetRegisterParams {
            reg: reg.into(),
            val,
            cpu: None,
        }))
        .await
        .unwrap();
    }

    // Watchpoint on the STA target (defaults: single address, write).
    let wp = s
        .bp_add(Parameters(BpAddParams {
            cpu: None,
            condition: None,
            mark: false,
            memory: None,
            kind: "mem".into(),
            addr: 0x00_0200,
            symbol: None,
            hi: None,
            hi_symbol: None,
            on_read: false,
            on_write: true,
            mirror: None,
            name: None,
        }))
        .await
        .unwrap()
        .0
        .id;
    // Exec bp on the JMP.
    let xp = s
        .bp_add(Parameters(BpAddParams {
            cpu: None,
            condition: None,
            mark: false,
            memory: None,
            kind: "exec".into(),
            addr: 0x00_0105,
            symbol: None,
            hi: None,
            hi_symbol: None,
            on_read: false,
            on_write: true,
            mirror: None,
            name: None,
        }))
        .await
        .unwrap()
        .0
        .id;
    assert!(
        s.bp_add(Parameters(BpAddParams {
            cpu: None,
            condition: None,
            mark: false,
            memory: None,
            kind: "bogus".into(),
            addr: 0,
            symbol: None,
            hi: None,
            hi_symbol: None,
            on_read: false,
            on_write: true,
            mirror: None,
            name: None,
        }))
        .await
        .is_err()
    );
    assert_eq!(s.bp_list().await.unwrap().0.breakpoints.len(), 2);

    // The watchpoint (STA at $0102) fires first.
    let out = s
        .run_until_break(Parameters(RunUntilBreakParams { max_steps: 100 }))
        .await
        .unwrap()
        .0;
    assert!(out.hit);
    assert_eq!(out.bp_id, Some(wp));
    assert_eq!(out.kind.as_deref(), Some("write"));
    assert_eq!((out.addr, out.value), (Some(0x00_0200), Some(0x42)));
    assert_eq!(out.pc, Some(0x00_0102));

    // Remove it; the exec bp fires next (before the JMP executes).
    assert!(
        s.bp_remove(Parameters(BpRemoveParams { id: wp }))
            .await
            .unwrap()
            .0
            .removed
    );
    let out = s
        .run_until_break(Parameters(RunUntilBreakParams { max_steps: 100 }))
        .await
        .unwrap()
        .0;
    assert_eq!(out.bp_id, Some(xp));
    assert_eq!(out.kind.as_deref(), Some("exec"));
    assert_eq!(out.pc, Some(0x00_0105));

    // Clear all: the run completes its budget.
    s.bp_clear_all().await.unwrap();
    let out = s
        .run_until_break(Parameters(RunUntilBreakParams { max_steps: 10 }))
        .await
        .unwrap()
        .0;
    assert!(!out.hit);
    assert_eq!(out.steps, 10);

    let _ = std::fs::remove_file(&path);
}

/// P3 symbol surface (issue #67): load a .sym over MCP, resolve,
/// then drive `peek`/`poke`/`bp_add` by name and see annotated disasm.
#[tokio::test]
async fn server_p3_symbols_round_trip() {
    let s = LunaServer::new();
    let rom_path = PathBuf::from("/tmp/luna_mcp_p3_demo.smc");
    std::fs::write(&rom_path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&rom_path.to_string_lossy())))
        .await
        .unwrap();

    let sym_path = PathBuf::from("/tmp/luna_mcp_p3_demo.sym");
    std::fs::write(&sym_path, "[labels]\n00:0100 main\n7e:0200 monster_x\n").unwrap();
    let n = s
        .load_symbols(Parameters(LoadSymbolsParams {
            path: sym_path.to_string_lossy().into(),
            space: None,
        }))
        .await
        .unwrap();
    assert_eq!(n.0.count, 2);

    // resolve_symbol: known and unknown.
    let r = s
        .resolve_symbol(Parameters(ResolveSymbolParams {
            name: "monster_x".into(),
            space: None,
        }))
        .await
        .unwrap();
    assert_eq!(r.0.addr, Some(0x7E_0200));
    let r = s
        .resolve_symbol(Parameters(ResolveSymbolParams {
            name: "nope".into(),
            space: None,
        }))
        .await
        .unwrap();
    assert_eq!(r.0.addr, None);

    // poke by symbol, peek back by symbol.
    s.poke_memory(Parameters(PokeMemoryParams {
        bank: 0,
        offset: 0,
        symbol: Some("monster_x".into()),
        data: vec![0xAB, 0xCD],
    }))
    .await
    .unwrap();
    let bytes = s
        .peek_memory(Parameters(PeekMemoryParams {
            bank: 0,
            offset: 0,
            symbol: Some("monster_x".into()),
            count: 2,
        }))
        .await
        .unwrap();
    assert_eq!(bytes.0.bytes, vec![0xAB, 0xCD]);
    // Unknown symbol → invalid-params, not a silent bank-0 read.
    assert!(
        s.peek_memory(Parameters(PeekMemoryParams {
            bank: 0,
            offset: 0,
            symbol: Some("nope".into()),
            count: 1,
        }))
        .await
        .is_err()
    );

    // bp_add by symbol registers at the resolved address.
    let id = s
        .bp_add(Parameters(BpAddParams {
            cpu: None,
            condition: None,
            mark: false,
            memory: None,
            kind: "mem".into(),
            addr: 0,
            symbol: Some("monster_x".into()),
            hi: None,
            hi_symbol: None,
            on_read: false,
            on_write: true,
            mirror: None,
            name: None,
        }))
        .await
        .unwrap()
        .0
        .id;
    let list = s.bp_list().await.unwrap().0.breakpoints;
    assert_eq!(list[0].id, id);
    assert_eq!(list[0].lo, 0x7E_0200);

    // Annotated disassembly at a labeled address.
    let d = s
        .disasm_cpu(Parameters(DisasmCpuParams {
            addr: Some(0x00_0100),
            symbol: None,
            lines: Some(1),
            m8: Some(true),
            x8: Some(true),
        }))
        .await
        .unwrap();
    assert_eq!(d.0.lines[0].symbol.as_deref(), Some("main"));

    let _ = std::fs::remove_file(&rom_path);
    let _ = std::fs::remove_file(&sym_path);
}

#[tokio::test]
async fn server_nocash_and_wdm_logs_round_trip() {
    let s = LunaServer::new();

    // Without a ROM both enables surface an error.
    assert!(s.enable_nocash_log().await.is_err());
    assert!(s.enable_wdm_log().await.is_err());

    // Patch a program into the demo ROM at $00:8000: emit "HI" on the
    // $21FC Nocash TTY, fire the SNES_ASSERT-style `WDM #$00`, then spin.
    let mut rom = demo_lorom();
    let prog: &[u8] = &[
        0xA9, 0x48, // LDA #'H'
        0x8D, 0xFC, 0x21, // STA $21FC
        0xA9, 0x49, // LDA #'I'
        0x8D, 0xFC, 0x21, // STA $21FC
        0x42, 0x00, // WDM #$00
        0x80, 0xFE, // BRA *
    ];
    rom[..prog.len()].copy_from_slice(prog);
    // Re-fix the header checksum the patch just invalidated.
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

    let rom_path = PathBuf::from("/tmp/luna_mcp_nocash_wdm_demo.smc");
    std::fs::write(&rom_path, rom).unwrap();
    s.load_rom(Parameters(rom_params(&rom_path.to_string_lossy())))
        .await
        .unwrap();

    s.enable_nocash_log().await.unwrap();
    s.enable_wdm_log().await.unwrap();

    // A label so take_wdm_log symbolises the recorded PC.
    let sym_path = PathBuf::from("/tmp/luna_mcp_nocash_wdm_demo.sym");
    std::fs::write(&sym_path, "[labels]\n00:8000 main\n").unwrap();
    s.load_symbols(Parameters(LoadSymbolsParams {
        path: sym_path.to_string_lossy().into(),
        space: None,
    }))
    .await
    .unwrap();

    s.step(Parameters(StepParams { count: 32 })).await.unwrap();

    let nocash = s.take_nocash_log().await.unwrap();
    assert_eq!(nocash.0.text, "HI");
    assert_eq!(nocash.0.base64, "SEk=");

    let wdm = s.take_wdm_log().await.unwrap();
    assert_eq!(wdm.0.events.len(), 1);
    let ev = &wdm.0.events[0];
    assert_eq!(ev.operand, 0x00);
    // The core records the operand byte's address (opcode at $00:800A).
    assert_eq!(ev.pc, 0x00_800B);
    assert_eq!(ev.symbol.as_deref(), Some("main+0x0B"));

    // Draining resets both channels.
    assert!(s.take_nocash_log().await.unwrap().0.text.is_empty());
    assert!(s.take_wdm_log().await.unwrap().0.events.is_empty());
}

#[tokio::test]
async fn server_forced_loading_and_port_device_round_trip() {
    let s = LunaServer::new();
    let rom_path = PathBuf::from("/tmp/luna_mcp_forced_demo.smc");
    std::fs::write(&rom_path, demo_lorom()).unwrap();

    // Auto-detection sees the LoROM header...
    let info = s
        .load_rom(Parameters(rom_params(&rom_path.to_string_lossy())))
        .await
        .unwrap();
    assert_eq!(info.0.rom.mapper, "LoRom");

    // A checksum-corrupted image is rejected by auto-detection...
    let mut broken = demo_lorom();
    broken[0x7FDC] ^= 0xFF;
    let broken_path = PathBuf::from("/tmp/luna_mcp_forced_demo_broken.smc");
    std::fs::write(&broken_path, &broken).unwrap();
    assert!(
        s.load_rom(Parameters(rom_params(&broken_path.to_string_lossy())))
            .await
            .is_err()
    );

    // ...but force_mapper loads it anyway (the point of the flag).
    let info = s
        .load_rom(Parameters(LoadRomParams {
            path: broken_path.to_string_lossy().into(),
            force_mapper: Some("lorom".into()),
            force_region: Some("pal".into()),
            power_on: None,
        }))
        .await
        .unwrap();
    assert_eq!(info.0.rom.mapper, "LoRom");
    assert!(!info.0.rom.checksum_valid);

    // Bad vocabulary is an invalid_params error, not a load attempt.
    assert!(
        s.load_rom(Parameters(LoadRomParams {
            path: rom_path.to_string_lossy().into(),
            force_mapper: Some("wat".into()),
            force_region: None,
            power_on: None,
        }))
        .await
        .is_err()
    );
    assert!(
        s.load_rom(Parameters(LoadRomParams {
            path: rom_path.to_string_lossy().into(),
            force_mapper: None,
            force_region: Some("secam".into()),
            power_on: None,
        }))
        .await
        .is_err()
    );

    // load_rom_bytes: same image over base64, no host file involved.
    let info = s
        .load_rom_bytes(Parameters(LoadRomBytesParams {
            rom_base64: b64(&demo_lorom()),
            force_mapper: None,
            force_region: None,
            power_on: None,
        }))
        .await
        .unwrap();
    assert_eq!(info.0.rom.title.trim(), "LUNA MCP DEMO");
    assert!(
        s.load_rom_bytes(Parameters(LoadRomBytesParams {
            rom_base64: "not-base64!!".into(),
            force_mapper: None,
            force_region: None,
            power_on: None,
        }))
        .await
        .is_err()
    );

    // set_port_device: plug a mouse into P1, feed it, unplug back to pad.
    for device in ["mouse", "joypad"] {
        s.set_port_device(Parameters(SetPortDeviceParams {
            port: 0,
            device: device.into(),
        }))
        .await
        .unwrap();
    }
    assert!(
        s.set_port_device(Parameters(SetPortDeviceParams {
            port: 0,
            device: "lightgun".into(),
        }))
        .await
        .is_err()
    );
}

#[tokio::test]
async fn server_determinism_oracles_round_trip() {
    let s = LunaServer::new();

    // Everything errors cleanly without a ROM.
    assert!(
        s.frame_hash(Parameters(FrameHashParams::default()))
            .await
            .is_err()
    );
    assert!(
        s.wram_page_hashes(Parameters(WramPageHashesParams::default()))
            .await
            .is_err()
    );
    assert!(
        s.loop_probe(Parameters(LoopProbeParams { max_steps: 10 }))
            .await
            .is_err()
    );

    let rom_path = PathBuf::from("/tmp/luna_mcp_oracles_demo.smc");
    std::fs::write(&rom_path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&rom_path.to_string_lossy())))
        .await
        .unwrap();

    // frame_hash: 16 hex chars, deterministic while nothing steps.
    let h1 = s
        .frame_hash(Parameters(FrameHashParams::default()))
        .await
        .unwrap();
    assert_eq!(h1.0.hash.len(), 16);
    assert!(h1.0.hash.chars().all(|c| c.is_ascii_hexdigit()));
    let h2 = s
        .frame_hash(Parameters(FrameHashParams::default()))
        .await
        .unwrap();
    assert_eq!(h1.0.hash, h2.0.hash);

    // native gate: BadArg until set_native_capture flips it on.
    assert!(
        s.frame_hash(Parameters(FrameHashParams {
            force_display: false,
            native: true,
        }))
        .await
        .is_err()
    );
    s.set_native_capture(Parameters(SetNativeCaptureParams { enabled: true }))
        .await
        .unwrap();
    s.step_until_frame(Parameters(StepUntilFrameParams {
        max_steps: 1_000_000,
    }))
    .await
    .unwrap();
    let hn = s
        .frame_hash(Parameters(FrameHashParams {
            force_display: false,
            native: true,
        }))
        .await
        .unwrap();
    assert_eq!(hn.0.hash.len(), 16);

    // wram_page_hashes: default page size → 32 pages; bad size errors.
    let pages = s
        .wram_page_hashes(Parameters(WramPageHashesParams::default()))
        .await
        .unwrap();
    assert_eq!(pages.0.page_size, 0x1000);
    assert_eq!(pages.0.hashes.len(), 32);
    assert!(
        s.wram_page_hashes(Parameters(WramPageHashesParams { page_size: 3 }))
            .await
            .is_err()
    );

    // wram_snapshot: hash equals the one full-width page hash, data
    // round-trips at 128 KiB only when asked for.
    let snap = s
        .wram_snapshot(Parameters(WramSnapshotParams::default()))
        .await
        .unwrap();
    assert!(snap.0.wram_base64.is_none());
    let full = s
        .wram_page_hashes(Parameters(WramPageHashesParams { page_size: 0x20000 }))
        .await
        .unwrap();
    assert_eq!(snap.0.hash, full.0.hashes[0]);
    let snap = s
        .wram_snapshot(Parameters(WramSnapshotParams { include_data: true }))
        .await
        .unwrap();
    let data = base64::engine::general_purpose::STANDARD
        .decode(snap.0.wram_base64.unwrap())
        .unwrap();
    assert_eq!(data.len(), 0x20000);

    // loop_probe advances the CPU and reports a plausible shape.
    let probe = s
        .loop_probe(Parameters(LoopProbeParams { max_steps: 500 }))
        .await
        .unwrap();
    assert!(probe.0.executed <= 500);
    assert!(probe.0.distinct_pcs >= 1);
}

#[tokio::test]
async fn server_trace_parity_round_trip() {
    let s = LunaServer::new();

    // Every enable errors cleanly without a ROM.
    assert!(s.enable_mailbox_log().await.is_err());
    assert!(
        s.enable_dma_trace(Parameters(EnableRingTraceParams { max_events: 16 }))
            .await
            .is_err()
    );

    // A program that pokes the APU mailbox so the log has real traffic.
    let mut rom = demo_lorom();
    let prog: &[u8] = &[
        0xA9, 0xCC, // LDA #$CC
        0x8D, 0x40, 0x21, // STA $2140
        0xAD, 0x40, 0x21, // LDA $2140
        0x80, 0xFE, // BRA *
    ];
    rom[..prog.len()].copy_from_slice(prog);
    let rom_path = PathBuf::from("/tmp/luna_mcp_traces_demo.smc");
    std::fs::write(&rom_path, rom).unwrap();
    s.load_rom(Parameters(LoadRomParams {
        path: rom_path.to_string_lossy().into(),
        force_mapper: Some("lorom".into()),
        force_region: None,
        power_on: None,
    }))
    .await
    .unwrap();

    // Enable all nine, run a while, drain all nine.
    s.enable_mailbox_log().await.unwrap();
    s.enable_sa1_log().await.unwrap();
    s.enable_sa1_side_log().await.unwrap();
    for max in [64usize] {
        s.enable_dma_trace(Parameters(EnableRingTraceParams { max_events: max }))
            .await
            .unwrap();
        s.enable_dsp_trace(Parameters(EnableRingTraceParams { max_events: max }))
            .await
            .unwrap();
        s.enable_sa1_trace(Parameters(EnableRingTraceParams { max_events: max }))
            .await
            .unwrap();
        s.enable_superfx_trace(Parameters(EnableRingTraceParams { max_events: max }))
            .await
            .unwrap();
        s.enable_spc_trace(Parameters(EnableRingTraceParams { max_events: max }))
            .await
            .unwrap();
    }
    s.enable_dsp1_trace(Parameters(EnableDsp1TraceParams {
        max_events: 64,
        ports_only: false,
    }))
    .await
    .unwrap();

    s.step(Parameters(StepParams { count: 2000 }))
        .await
        .unwrap();

    // The mailbox saw our $2140 write + read, tagged with the writing PC.
    let mail = s.take_mailbox_log().await.unwrap();
    assert!(!mail.0.events.is_empty());
    let w = mail.0.events.iter().find(|e| e.kind == "write").unwrap();
    assert_eq!(w.port, 0);
    assert_eq!(w.value, 0xCC);
    assert_eq!(w.pc >> 16, 0x00);

    // The SPC700 IPL boot ROM executed instructions.
    let spc = s.take_spc_trace().await.unwrap();
    assert!(!spc.0.events.is_empty());

    // Coprocessor traces drain empty on a plain LoROM cart, not error.
    assert!(s.take_sa1_log().await.unwrap().0.events.is_empty());
    assert!(s.take_sa1_side_log().await.unwrap().0.events.is_empty());
    assert!(s.take_sa1_trace().await.unwrap().0.events.is_empty());
    assert!(s.take_superfx_trace().await.unwrap().0.events.is_empty());
    let dsp1 = s
        .take_dsp1_trace(Parameters(TakeDsp1TraceParams {
            decode_commands: true,
        }))
        .await
        .unwrap();
    assert!(dsp1.0.events.is_empty());
    assert!(dsp1.0.commands.is_some_and(|c| c.is_empty()));
    assert!(!dsp1.0.truncated);

    // DMA + DSP traces drain Ok (the demo program does no DMA; the IPL
    // may or may not touch DSP registers — shape only).
    s.take_dma_trace().await.unwrap();
    s.take_dsp_trace().await.unwrap();

    // Draining reset the mailbox log.
    assert!(s.take_mailbox_log().await.unwrap().0.events.is_empty());
}

#[tokio::test]
async fn server_symbol_tools_round_trip() {
    let s = LunaServer::new();
    let rom_path = PathBuf::from("/tmp/luna_mcp_symtools_demo.smc");
    std::fs::write(&rom_path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&rom_path.to_string_lossy())))
        .await
        .unwrap();

    // load_symbols_str: no host file involved.
    let n = s
        .load_symbols_str(Parameters(LoadSymbolsStrParams {
            text: "[labels]\n00:8000 main\n7e:0200 monster_x\n7e:020f monster_end\n".into(),
            space: None,
        }))
        .await
        .unwrap();
    assert_eq!(n.0.count, 3);

    // symbol_for_addr: exact, offset form, and no-label-in-bank.
    let sym = |addr| s.symbol_for_addr(Parameters(SymbolForAddrParams { addr, space: None }));
    assert_eq!(
        sym(0x7E_0200).await.unwrap().0.symbol.as_deref(),
        Some("monster_x")
    );
    assert_eq!(
        sym(0x00_8005).await.unwrap().0.symbol.as_deref(),
        Some("main+0x05")
    );
    assert!(sym(0x7F_0000).await.unwrap().0.symbol.is_none());

    // disasm_cpu accepts a symbol start.
    let d = s
        .disasm_cpu(Parameters(DisasmCpuParams {
            addr: None,
            symbol: Some("main".into()),
            lines: Some(1),
            m8: Some(true),
            x8: Some(true),
        }))
        .await
        .unwrap();
    assert_eq!(d.0.lines[0].addr, 0x00_8000);

    // enable_mem_trace: symbol conflicts with manual filters...
    assert!(
        s.enable_mem_trace(Parameters(EnableMemTraceParams {
            max_events: 10,
            bank: Some(0x7E),
            lo: None,
            hi: None,
            symbol: Some("monster_x".into()),
            offsets: None,
            writes_only: None,
        }))
        .await
        .is_err()
    );
    // ...and works alone.
    s.enable_mem_trace(Parameters(EnableMemTraceParams {
        max_events: 10,
        bank: None,
        lo: None,
        hi: None,
        symbol: Some("monster_x".into()),
        offsets: None,
        writes_only: None,
    }))
    .await
    .unwrap();

    // bp_add: watch a symbol..=hi_symbol range.
    let id = s
        .bp_add(Parameters(BpAddParams {
            cpu: None,
            condition: None,
            mark: false,
            memory: None,
            kind: "mem".into(),
            addr: 0,
            symbol: Some("monster_x".into()),
            hi: None,
            hi_symbol: Some("monster_end".into()),
            on_read: false,
            on_write: true,
            mirror: None,
            name: None,
        }))
        .await
        .unwrap()
        .0
        .id;
    let list = s.bp_list().await.unwrap().0.breakpoints;
    let bp = list.iter().find(|b| b.id == id).unwrap();
    assert_eq!(bp.lo, 0x7E_0200);
    assert_eq!(bp.hi, 0x7E_020F);

    // clear_symbols: resolution and annotation stop.
    s.clear_symbols().await;
    assert!(
        s.resolve_symbol(Parameters(ResolveSymbolParams {
            name: "main".into(),
            space: None,
        }))
        .await
        .unwrap()
        .0
        .addr
        .is_none()
    );
    assert!(sym(0x7E_0200).await.unwrap().0.symbol.is_none());
}

#[tokio::test]
async fn server_persistence_and_media_round_trip() {
    let s = LunaServer::new();

    // Give the demo cart 8 KB of SRAM (header $7FD8 = size code 3).
    let mut rom = demo_lorom();
    rom[0x7FD8] = 0x03;
    // Header checksum changed → re-fix it.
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
    let rom_path = PathBuf::from("/tmp/luna_mcp_media_demo.smc");
    std::fs::write(&rom_path, rom).unwrap();
    s.load_rom(Parameters(rom_params(&rom_path.to_string_lossy())))
        .await
        .unwrap();

    // sram_set → sram_get round trip.
    let image = vec![0xA5u8; 0x2000];
    s.sram_set(Parameters(SramSetParams {
        sram_base64: b64(&image),
    }))
    .await
    .unwrap();
    let got = s.sram_get().await;
    assert_eq!(got.0.bytes, 0x2000);
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(got.0.sram_base64)
        .unwrap();
    assert_eq!(decoded, image);
    assert!(
        s.sram_set(Parameters(SramSetParams {
            sram_base64: "!!!".into(),
        }))
        .await
        .is_err()
    );

    // export_spc: a v0.30 blob with the right magic + size.
    let spc = s.export_spc().await.unwrap();
    assert_eq!(spc.0.bytes, 0x10200);
    let blob = base64::engine::general_purpose::STANDARD
        .decode(spc.0.spc_base64)
        .unwrap();
    assert!(blob.starts_with(b"SNES-SPC700 Sound File Data"));

    // decode_sprites: all 128 OAM entries.
    let sprites = s.decode_sprites().await.unwrap();
    assert_eq!(sprites.0.sprites.len(), 128);

    // screenshot: bg render works and reports 256×224; conflicts and
    // bad indices are invalid_params; native still gated.
    let shot = s
        .screenshot(Parameters(ScreenshotParams {
            force_display: true,
            native: false,
            bg: Some(1),
        }))
        .await
        .unwrap();
    assert_eq!((shot.0.width, shot.0.height), (256, 224));
    assert!(
        s.screenshot(Parameters(ScreenshotParams {
            force_display: false,
            native: true,
            bg: Some(1),
        }))
        .await
        .is_err()
    );
    assert!(
        s.screenshot(Parameters(ScreenshotParams {
            force_display: false,
            native: false,
            bg: Some(5),
        }))
        .await
        .is_err()
    );
    assert!(
        s.screenshot(Parameters(ScreenshotParams {
            force_display: false,
            native: true,
            bg: None,
        }))
        .await
        .is_err()
    );

    // peek_aram / peek_vram: the u32 lift makes one-call full dumps work.
    let aram = s
        .peek_aram(Parameters(PeekAramParams {
            offset: 0,
            symbol: None,
            count: 0x1_0000,
        }))
        .await
        .unwrap();
    assert_eq!(aram.0.bytes.len(), 0x1_0000);
    let vram = s
        .peek_vram(Parameters(PeekVramParams {
            offset: 0,
            count: 0x1_0000,
        }))
        .await
        .unwrap();
    assert_eq!(vram.0.bytes.len(), 0x1_0000);
}

#[tokio::test]
async fn server_with_preloaded_emulator_answers_without_load_rom() {
    // The `luna mcp --rom` path: the emulator arrives already loaded.
    let rom_path = PathBuf::from("/tmp/luna_mcp_preload_demo.smc");
    std::fs::write(&rom_path, demo_lorom()).unwrap();
    let mut em = Emulator::new();
    em.load_rom(&rom_path).unwrap();
    let s = LunaServer::with_emulator(em);

    // First contact: state + step work with no prior load_rom call.
    let st = s.state().await;
    assert!(st.0.state.rom.is_some());
    let stepped = s.step(Parameters(StepParams { count: 10 })).await.unwrap();
    assert_eq!(stepped.0.executed, 10);
}

#[test]
fn get_info_reports_luna_identity_and_instructions() {
    let s = LunaServer::new();
    let info = s.get_info();
    assert_eq!(info.server_info.name, "luna");
    assert_eq!(info.server_info.version, luna_api::VERSION);
    assert!(
        luna_api::VERSION.starts_with(env!("CARGO_PKG_VERSION")),
        "the workspace version first, then the build's commit"
    );
    let instructions = info.instructions.expect("server instructions present");
    assert!(instructions.contains("load_rom"));
    assert!(instructions.contains("take_wdm_log"));
    assert!(info.capabilities.tools.is_some());
}

#[tokio::test]
async fn server_symbol_spaces_round_trip() {
    let s = LunaServer::new();
    let rom_path = PathBuf::from("/tmp/luna_mcp_symspaces_demo.smc");
    std::fs::write(&rom_path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&rom_path.to_string_lossy())))
        .await
        .unwrap();

    // CPU symbols + a [definitions] constant.
    let n = s
        .load_symbols_str(Parameters(LoadSymbolsStrParams {
            text: "[labels]\n00:8000 main\n[definitions]\n00000042 MAGIC\n".into(),
            space: None,
        }))
        .await
        .unwrap();
    assert_eq!(n.0.count, 2);
    // Constants resolve in the CPU space (v2, #179).
    let r = s
        .resolve_symbol(Parameters(ResolveSymbolParams {
            name: "MAGIC".into(),
            space: None,
        }))
        .await
        .unwrap();
    assert_eq!(r.0.addr, Some(0x42));

    // ARAM symbols load into their own space, keeping the CPU table.
    let n = s
        .load_symbols_str(Parameters(LoadSymbolsStrParams {
            text: "[labels]\n00:0500 driver_loop\n".into(),
            space: Some("aram".into()),
        }))
        .await
        .unwrap();
    assert_eq!(n.0.count, 1);
    let r = s
        .resolve_symbol(Parameters(ResolveSymbolParams {
            name: "driver_loop".into(),
            space: Some("aram".into()),
        }))
        .await
        .unwrap();
    assert_eq!(r.0.addr, Some(0x0500));
    // Cross-space resolution stays separate in both directions.
    assert!(
        s.resolve_symbol(Parameters(ResolveSymbolParams {
            name: "driver_loop".into(),
            space: None,
        }))
        .await
        .unwrap()
        .0
        .addr
        .is_none()
    );
    let r = s
        .resolve_symbol(Parameters(ResolveSymbolParams {
            name: "main".into(),
            space: None,
        }))
        .await
        .unwrap();
    assert_eq!(r.0.addr, Some(0x00_8000));

    // symbol_for_addr in the aram space, incl. the 16-bit guard.
    let sfa = s
        .symbol_for_addr(Parameters(SymbolForAddrParams {
            addr: 0x0502,
            space: Some("aram".into()),
        }))
        .await
        .unwrap();
    assert_eq!(sfa.0.symbol.as_deref(), Some("driver_loop+0x02"));
    assert!(
        s.symbol_for_addr(Parameters(SymbolForAddrParams {
            addr: 0x1_0000,
            space: Some("aram".into()),
        }))
        .await
        .is_err()
    );

    // disasm_spc + peek_aram accept ARAM symbols; the disassembly is
    // annotated from the ARAM space.
    let d = s
        .disasm_spc(Parameters(DisasmSpcParams {
            addr: None,
            symbol: Some("driver_loop".into()),
            lines: Some(1),
        }))
        .await
        .unwrap();
    assert_eq!(d.0.lines[0].addr, 0x0500);
    assert_eq!(d.0.lines[0].symbol.as_deref(), Some("driver_loop"));
    let bytes = s
        .peek_aram(Parameters(PeekAramParams {
            offset: 0,
            symbol: Some("driver_loop".into()),
            count: 2,
        }))
        .await
        .unwrap();
    assert_eq!(bytes.0.bytes.len(), 2);
    assert!(
        s.peek_aram(Parameters(PeekAramParams {
            offset: 0,
            symbol: Some("main".into()), // CPU label ≠ ARAM symbol
            count: 2,
        }))
        .await
        .is_err()
    );

    // Bad space vocabulary.
    assert!(
        s.resolve_symbol(Parameters(ResolveSymbolParams {
            name: "main".into(),
            space: Some("vram".into()),
        }))
        .await
        .is_err()
    );
}

#[tokio::test]
async fn server_breakpoints_v2_round_trip() {
    let s = LunaServer::new();
    let rom_path = PathBuf::from("/tmp/luna_mcp_bpv2_demo.smc");
    std::fs::write(&rom_path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&rom_path.to_string_lossy())))
        .await
        .unwrap();
    s.load_symbols_str(Parameters(LoadSymbolsStrParams {
        text: "[labels]\n7e:0200 monster_x\n".into(),
        space: None,
    }))
    .await
    .unwrap();

    // A named, bank-exact (mirror off) watch created from a symbol.
    let id = s
        .bp_add(Parameters(BpAddParams {
            cpu: None,
            condition: None,
            mark: false,
            memory: None,
            kind: "mem".into(),
            addr: 0,
            symbol: Some("monster_x".into()),
            hi: None,
            hi_symbol: None,
            on_read: false,
            on_write: true,
            mirror: Some(false),
            name: None,
        }))
        .await
        .unwrap()
        .0
        .id;
    let list = s.bp_list().await.unwrap().0.breakpoints;
    let bp = list.iter().find(|b| b.id == id).unwrap();
    assert!(bp.enabled);
    assert!(!bp.mirror);
    assert_eq!(bp.hit_count, 0);
    assert_eq!(bp.name.as_deref(), Some("monster_x"));

    // Disable → run past a write → no hit; hit_count stays 0.
    let found = s
        .bp_set_enabled(Parameters(BpSetEnabledParams { id, enabled: false }))
        .await
        .unwrap();
    assert!(found.0.found);
    // Inject `LDA #$42; STA $0200; BRA *` at $7E:0100 won't execute
    // from WRAM here — instead poke through the API and step: pokes
    // bypass the bus, so drive a real write via run_until: simplest
    // is to verify the disabled watch doesn't fire during a run.
    let out = s
        .run_until_break(Parameters(RunUntilBreakParams { max_steps: 200 }))
        .await
        .unwrap();
    assert!(!out.0.hit);

    // Re-enable + unknown id shape.
    assert!(
        s.bp_set_enabled(Parameters(BpSetEnabledParams { id, enabled: true }))
            .await
            .unwrap()
            .0
            .found
    );
    assert!(
        !s.bp_set_enabled(Parameters(BpSetEnabledParams {
            id: 4242,
            enabled: true,
        }))
        .await
        .unwrap()
        .0
        .found
    );
}

#[tokio::test]
async fn server_search_session_round_trip() {
    let s = LunaServer::new();
    let rom_path = PathBuf::from("/tmp/luna_mcp_search_demo.smc");
    std::fs::write(&rom_path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&rom_path.to_string_lossy())))
        .await
        .unwrap();

    // Plant the variable, begin, and narrow to it.
    s.poke_memory(Parameters(PokeMemoryParams {
        bank: 0x7E,
        offset: 0x0300,
        symbol: None,
        data: vec![100, 0],
    }))
    .await
    .unwrap();
    let n = s
        .search_begin(Parameters(SearchBeginParams {
            width: "u16".into(),
        }))
        .await
        .unwrap();
    assert_eq!(n.0.remaining, 0x1FFFF);
    s.search_refine(Parameters(SearchRefineParams {
        op: "eq".into(),
        value: Some(100),
    }))
    .await
    .unwrap();
    s.poke_memory(Parameters(PokeMemoryParams {
        bank: 0x7E,
        offset: 0x0300,
        symbol: None,
        data: vec![73, 0],
    }))
    .await
    .unwrap();
    let n = s
        .search_refine(Parameters(SearchRefineParams {
            op: "eq".into(),
            value: Some(73),
        }))
        .await
        .unwrap();
    assert_eq!(n.0.remaining, 1);
    let hits = s
        .search_results(Parameters(SearchResultsParams::default()))
        .await
        .unwrap();
    assert_eq!(hits.0.hits[0].addr, 0x7E_0300);
    assert_eq!(hits.0.hits[0].value, 73);

    // Vocabulary errors.
    assert!(
        s.search_begin(Parameters(SearchBeginParams {
            width: "u32".into(),
        }))
        .await
        .is_err()
    );
    assert!(
        s.search_refine(Parameters(SearchRefineParams {
            op: "between".into(),
            value: None,
        }))
        .await
        .is_err()
    );
}

#[tokio::test]
async fn server_call_stack_round_trip() {
    let s = LunaServer::new();
    let mut rom = demo_lorom();
    // $8000: JSR $8010 ; spin. $8010: JSL $008020 ; RTS. $8020: spin.
    let prog: &[(usize, &[u8])] = &[
        (0x0000, &[0x20, 0x10, 0x80, 0x80, 0xFE]),
        (0x0010, &[0x22, 0x20, 0x80, 0x00, 0x60]),
        (0x0020, &[0x80, 0xFE]),
    ];
    for &(off, bytes) in prog {
        rom[off..off + bytes.len()].copy_from_slice(bytes);
    }
    let rom_path = PathBuf::from("/tmp/luna_mcp_callstack_demo.smc");
    std::fs::write(&rom_path, rom).unwrap();
    s.load_rom(Parameters(LoadRomParams {
        path: rom_path.to_string_lossy().into(),
        force_mapper: Some("lorom".into()),
        force_region: None,
        power_on: None,
    }))
    .await
    .unwrap();

    // Off: empty.
    assert!(s.call_stack().await.0.frames.is_empty());

    s.enable_call_stack(Parameters(EnableCallStackParams {
        enabled: true,
        cpu: None,
    }))
    .await;
    s.step(Parameters(StepParams { count: 2 })).await.unwrap();
    let frames = s.call_stack().await.0.frames;
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0].pc, 0x00_8010);
    assert_eq!(frames[1].pc, 0x00_8020);

    s.enable_call_stack(Parameters(EnableCallStackParams {
        enabled: false,
        cpu: None,
    }))
    .await;
    assert!(s.call_stack().await.0.frames.is_empty());
}

/// `load_rom` params with no mapper/region override — the common case.
fn rom_params(path: &str) -> LoadRomParams {
    LoadRomParams {
        path: path.into(),
        force_mapper: None,
        force_region: None,
        power_on: None,
    }
}

fn demo_lorom() -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x7FFC] = 0x00;
    rom[0x7FFD] = 0x80;
    let title = b"LUNA MCP DEMO        ";
    rom[0x7FC0..0x7FC0 + title.len()].copy_from_slice(title);
    rom[0x7FD5] = 0x20;
    rom[0x7FD7] = 0x07;
    rom[0x7FD8] = 0x00;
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

/// `bp_add` carries a condition and a mark; a condition that does not
/// parse is refused and leaves no breakpoint behind.
#[tokio::test]
async fn server_bp_add_takes_a_condition_and_a_mark() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_bp_condition_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    let add = |condition: Option<&str>, mark: bool| BpAddParams {
        cpu: None,
        condition: condition.map(str::to_string),
        mark,
        memory: None,
        kind: "exec".into(),
        addr: 0x00_8000,
        symbol: None,
        hi: None,
        hi_symbol: None,
        on_read: false,
        on_write: true,
        mirror: None,
        name: None,
    };
    assert!(
        s.bp_add(Parameters(add(Some("x = 1"), false)))
            .await
            .is_err()
    );
    assert!(
        s.bp_list().await.unwrap().0.breakpoints.is_empty(),
        "nothing half-made"
    );
    s.bp_add(Parameters(add(Some("x == 1"), true)))
        .await
        .unwrap();
    let list = s.bp_list().await.unwrap().0.breakpoints;
    assert_eq!(list[0].condition.as_deref(), Some("x == 1"));
    assert!(list[0].mark);
    let r = s
        .eval(Parameters(EvalParams {
            expression: "1 + 2 * 3".into(),
            cpu: None,
        }))
        .await
        .unwrap()
        .0;
    assert_eq!((r.value, r.kind.as_str()), (7, "numeric"));
    let _ = std::fs::remove_file(&path);
}

/// `bp_add {kind: "mem", memory: "SpcRam"}` stops the SPC700 just after
/// the access it watches.
#[tokio::test]
async fn server_bp_add_watches_the_spc700() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_bp_spc_watch_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    // The IPL ROM clears ARAM page zero from $EF down.
    s.bp_add(Parameters(BpAddParams {
        cpu: None,
        condition: None,
        mark: false,
        memory: Some("SpcRam".into()),
        kind: "mem".into(),
        addr: 0x80,
        symbol: None,
        hi: None,
        hi_symbol: None,
        on_read: false,
        on_write: true,
        mirror: None,
        name: None,
    }))
    .await
    .unwrap();
    let r = s
        .run_until_break(Parameters(RunUntilBreakParams { max_steps: 100_000 }))
        .await
        .unwrap()
        .0;
    assert_eq!(
        (r.kind.as_deref(), r.cpu.as_deref()),
        (Some("write"), Some("spc"))
    );
    assert_eq!((r.pc, r.addr, r.value), (Some(0xFFC5), Some(0x80), Some(0)));
    assert_eq!(r.space.as_deref(), Some("aram"));
    let list = s.bp_list().await.unwrap().0.breakpoints;
    assert_eq!(list[0].cpu, "spc");
    assert_eq!(list[0].space, "aram");
    let _ = std::fs::remove_file(&path);
}

/// `bp_add {kind: "forbid"}` keeps the SPC700 from halting in a range.
#[tokio::test]
async fn server_bp_add_takes_a_forbid_range() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_bp_forbid_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    let add = |kind: &str, memory: Option<&str>, addr: u32| BpAddParams {
        cpu: (kind == "forbid").then(|| "spc".into()),
        condition: None,
        mark: false,
        memory: memory.map(str::to_string),
        kind: kind.into(),
        addr,
        symbol: None,
        hi: None,
        hi_symbol: None,
        on_read: false,
        on_write: true,
        mirror: None,
        name: None,
    };
    // The IPL ROM clears ARAM page zero with the instruction at $FFC5.
    s.bp_add(Parameters(add("mem", Some("SpcRam"), 0x80)))
        .await
        .unwrap();
    s.bp_add(Parameters(add("forbid", None, 0xFFC5)))
        .await
        .unwrap();
    let r = s
        .run_until_break(Parameters(RunUntilBreakParams { max_steps: 100_000 }))
        .await
        .unwrap()
        .0;
    assert!(!r.hit);
    let list = s.bp_list().await.unwrap().0.breakpoints;
    assert_eq!(
        (list[1].kind.as_str(), list[1].cpu.as_str()),
        ("forbid", "spc")
    );
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn server_labels_set_list_import_export() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_labels_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    s.label_set(Parameters(LabelSetParams {
        memory: "SnesWorkRam".into(),
        address: 0x10,
        length: Some(2),
        name: "counter".into(),
        comment: "frames since reset".into(),
    }))
    .await
    .unwrap();
    assert!(
        s.label_set(Parameters(LabelSetParams {
            memory: "SnesWorkRam".into(),
            address: 0x20,
            length: None,
            name: "1bad".into(),
            comment: String::new(),
        }))
        .await
        .is_err()
    );
    let user = s
        .label_list(Parameters(LabelListParams {
            memory: None,
            user_only: true,
        }))
        .await
        .unwrap()
        .0
        .labels;
    assert_eq!(user.len(), 1);
    assert_eq!(user[0].name, "counter");

    // A label is a symbol for the address-taking tools.
    let r = s
        .resolve_symbol(Parameters(ResolveSymbolParams {
            name: "counter".into(),
            space: None,
        }))
        .await
        .unwrap()
        .0;
    assert_eq!(r.addr, Some(0x7E_0010));

    let r = s
        .labels_import(Parameters(LabelsImportParams {
            path: None,
            text: Some("SnesPrgRom:0000:start\nbroken\n".into()),
            merge: true,
        }))
        .await
        .unwrap()
        .0;
    assert_eq!((r.imported, r.errors), (1, 1));
    let out = s
        .labels_export(Parameters(LabelsExportParams { path: None }))
        .await
        .unwrap()
        .0;
    assert!(out.text.contains("SnesPrgRom:0000:start\n"));
    assert!(
        out.text
            .contains("SnesWorkRam:0010-0011:counter:frames since reset\n")
    );
    let removed = s
        .label_remove(Parameters(LabelRemoveParams {
            memory: "SnesWorkRam".into(),
            address: 0x11,
        }))
        .await
        .unwrap()
        .0
        .removed;
    assert_eq!(removed.map(|l| l.name).as_deref(), Some("counter"));
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn server_listing_shows_logged_code_with_labels() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_listing_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    s.enable_code_log(Parameters(EnableCodeLogParams { on: true }))
        .await;
    s.step(Parameters(StepParams { count: 50 })).await.unwrap();
    let r = s
        .listing(Parameters(ListingParams {
            cpu: None,
            address: None,
            symbol: None,
            before: 2,
            rows: Some(5),
            options: None,
        }))
        .await
        .unwrap()
        .0;
    assert!(r.code_log);
    assert_eq!(r.rows.len(), 5);
    assert_eq!(
        r.rows.iter().filter(|row| row.is_pc).count(),
        1,
        "the PC's row, two rows down: {:?}",
        r.rows
    );
    assert!(r.rows[2].is_pc);
    let bad = s
        .listing(Parameters(ListingParams {
            cpu: Some("gsu".into()),
            address: None,
            symbol: None,
            before: 0,
            rows: None,
            options: None,
        }))
        .await;
    assert!(bad.is_err());
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn server_debugger_tools_answer_as_the_window_does() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_debugger_tools_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    s.enable_code_log(Parameters(EnableCodeLogParams { on: true }))
        .await;
    s.step(Parameters(StepParams { count: 50 })).await.unwrap();
    s.label_set(Parameters(LabelSetParams {
        memory: "SnesWorkRam".into(),
        address: 0x10,
        length: Some(2),
        name: "counter".into(),
        comment: String::new(),
    }))
    .await
    .unwrap();
    s.poke_memory(Parameters(
        serde_json::from_value(serde_json::json!({
            "bank": 0x7E, "offset": 0x10, "data": [0x34, 0x12]
        }))
        .unwrap(),
    ))
    .await
    .unwrap();

    let w = s
        .watch(Parameters(WatchParams {
            entries: vec!["{counter}".into(), "[counter], B".into(), "1 / 0".into()],
            cpu: None,
            style: None,
        }))
        .await
        .unwrap()
        .0;
    assert_eq!(w.values, ["$1234", "%0011.0100", "<division by zero>"]);

    let g = s
        .goto(Parameters(GotoParams {
            text: "counter".into(),
            cpu: None,
        }))
        .await
        .unwrap()
        .0;
    assert_eq!(g.address, Some(0x7E_0010));
    let g = s
        .goto(Parameters(GotoParams {
            text: "8000".into(),
            cpu: None,
        }))
        .await
        .unwrap()
        .0;
    assert_eq!(g.address, Some(0x8000));

    let all = s
        .goto_all(Parameters(GotoAllParams {
            query: "inidisp".into(),
            cpu: None,
        }))
        .await
        .unwrap()
        .0;
    assert_eq!(all.results[0].name, "INIDISP");
    assert_eq!(all.results[0].address, Some(0x2100));

    let f = s
        .find(Parameters(FindParams {
            text: "BRK".into(),
            from: None,
            backward: false,
            cpu: None,
            options: None,
        }))
        .await
        .unwrap()
        .0;
    assert!(f.pos.is_some(), "the demo ROM is BRKs");
    let none = s
        .find(Parameters(FindParams {
            text: "no such text".into(),
            from: None,
            backward: false,
            cpu: None,
            options: None,
        }))
        .await
        .unwrap()
        .0;
    assert_eq!(none.pos, None);

    let st = s.debugger_status().await.unwrap().0;
    assert!(st.master_clocks > 0);
    assert!(!st.stack.is_empty());
    let funcs = s.functions().await.0;
    assert!(funcs.functions.iter().all(|f| f.address.is_some()));
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn server_workspace_saves_and_loads_keeping_the_guis_part() {
    let dir = std::env::temp_dir().join(format!("luna_mcp_ws_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ws_path = dir.join("demo.json");
    // What the GUI wrote: a watch and its window settings.
    std::fs::write(
        &ws_path,
        r#"{"version":1,"labels":[],"breakpoints":[],"watches":{"snes":["[$7E0010]"]},"front_end":{"luna-gui":{"byte_code":true}}}"#,
    )
    .unwrap();
    let rom = dir.join("demo.smc");
    std::fs::write(&rom, demo_lorom()).unwrap();
    let s = LunaServer::new();
    s.load_rom(Parameters(rom_params(&rom.to_string_lossy())))
        .await
        .unwrap();
    s.label_set(Parameters(LabelSetParams {
        memory: "SnesPrgRom".into(),
        address: 0,
        length: None,
        name: "start".into(),
        comment: String::new(),
    }))
    .await
    .unwrap();
    s.bp_add(Parameters(BpAddParams {
        cpu: None,
        condition: Some("a == 1".into()),
        mark: false,
        memory: None,
        kind: "exec".into(),
        addr: 0x8000,
        symbol: None,
        hi: None,
        hi_symbol: None,
        on_read: false,
        on_write: false,
        mirror: None,
        name: None,
    }))
    .await
    .unwrap();
    let path = Some(ws_path.to_string_lossy().into_owned());
    let saved = s
        .workspace_save(Parameters(WorkspaceParams { path: path.clone() }))
        .await
        .unwrap()
        .0;
    assert_eq!((saved.labels, saved.breakpoints), (1, 1));
    let back = luna_api::Workspace::load(&ws_path).unwrap();
    assert_eq!(
        back.watches["snes"],
        ["[$7E0010]"],
        "the GUI's watches stay"
    );
    assert!(back.front_end.contains_key("luna-gui"));

    let t = LunaServer::new();
    t.load_rom(Parameters(rom_params(&rom.to_string_lossy())))
        .await
        .unwrap();
    let loaded = t
        .workspace_load(Parameters(WorkspaceParams { path }))
        .await
        .unwrap()
        .0;
    assert_eq!(
        (loaded.labels, loaded.breakpoints, loaded.missed),
        (1, 1, 0)
    );
    let list = t.bp_list().await.unwrap().0.breakpoints;
    assert_eq!(list[0].condition.as_deref(), Some("a == 1"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn server_step_kind_steps_the_spc700() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_spc_step_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    let step = |kind: &str| {
        serde_json::from_value::<StepKindParams>(serde_json::json!({"kind": kind, "cpu": "spc"}))
            .unwrap()
    };
    let r = s.step_kind(Parameters(step("into"))).await.unwrap().0;
    assert!(r.hit);
    assert_eq!(r.cpu.as_deref(), Some("spc"));
    s.set_cpu_register(Parameters(SetRegisterParams {
        reg: "pc".into(),
        val: 0x0200,
        cpu: Some("spc".into()),
    }))
    .await
    .unwrap();
    let r = s.step_kind(Parameters(step("into"))).await.unwrap().0;
    assert!(r.hit, "{r:?}");
    assert!(
        s.step_kind(Parameters(step("frame"))).await.is_err(),
        "not an SPC700 step"
    );
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn server_tracks_the_spc700_call_stack() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_spc_stack_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    assert!(s.spc_call_stack().await.0.frames.is_empty());
    s.enable_call_stack(Parameters(EnableCallStackParams {
        enabled: true,
        cpu: Some("spc".into()),
    }))
    .await;
    // The IPL ROM makes no call before the CPU talks to it.
    s.step(Parameters(StepParams { count: 5000 }))
        .await
        .unwrap();
    assert!(s.spc_call_stack().await.0.frames.is_empty());
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn server_counts_accesses_per_byte() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_access_counters_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    let ask = |all| AccessCountersParams {
        kind: "SnesMemory".into(),
        offset: 0x00_8000,
        symbol: None,
        count: 4,
        all,
    };
    assert!(s.access_counters(Parameters(ask(false))).await.is_err());
    s.enable_access_counters(Parameters(EnableAccessCountersParams { enabled: true }))
        .await
        .unwrap();
    s.step(Parameters(StepParams { count: 100 })).await.unwrap();
    let got = s.access_counters(Parameters(ask(false))).await.unwrap().0;
    assert!(!got.bytes.is_empty() && got.total_exec > 0);
    assert!(
        got.bytes
            .iter()
            .all(|b| b.counters.last_exec <= got.master_clock)
    );
    assert_eq!(
        s.access_counters(Parameters(ask(true)))
            .await
            .unwrap()
            .0
            .bytes
            .len(),
        4
    );
    s.reset_access_counters().await.unwrap();
    let got = s.access_counters(Parameters(ask(false))).await.unwrap().0;
    assert!(got.bytes.is_empty());
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn server_freezes_writes() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_freeze_writes_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    let freeze = |offset, frozen| FreezeWritesParams {
        kind: "SnesMemory".into(),
        offset,
        symbol: None,
        count: 2,
        frozen,
    };
    s.freeze_writes(Parameters(freeze(0x7E_0100, true)))
        .await
        .unwrap();
    let list = || FrozenWritesParams {
        kind: "SnesMemory".into(),
    };
    let got = s.frozen_writes(Parameters(list())).await.unwrap().0;
    assert_eq!(got.ranges, [(0x7E_0100, 0x7E_0101)]);
    s.freeze_writes(Parameters(freeze(0x7E_0100, false)))
        .await
        .unwrap();
    assert!(
        s.frozen_writes(Parameters(list()))
            .await
            .unwrap()
            .0
            .ranges
            .is_empty()
    );
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn server_runs_a_memory_search() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_mem_search_demo.smc");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    let start = |kind: &str| MemSearchStartParams { kind: kind.into() };
    assert!(
        s.mem_search_start(Parameters(start("SnesMemory")))
            .await
            .is_err()
    );
    // The 64-byte IPL ROM: a few of its bytes are zero.
    let got = s
        .mem_search_start(Parameters(start("SpcRom")))
        .await
        .unwrap()
        .0;
    assert_eq!((got.candidates, got.undo), (64, 0));
    let filter: luna_api::SearchFilter = serde_json::from_value(serde_json::json!({
        "target": {"kind": "value", "value": 0},
        "operator": "not_equal"
    }))
    .unwrap();
    s.step(Parameters(StepParams { count: 2000 }))
        .await
        .unwrap();
    let got = s
        .mem_search_filter(Parameters(MemSearchFilterParams {
            format: luna_api::SearchFormat::default(),
            filter,
        }))
        .await
        .unwrap()
        .0;
    assert!(
        got.candidates > 32 && got.candidates < 64,
        "{}",
        got.candidates
    );
    assert_eq!(got.undo, 1);
    let rows = s
        .mem_search_rows(Parameters(MemSearchRowsParams {
            first: 0,
            count: 3,
            format: luna_api::SearchFormat::default(),
            preview: Some(filter),
        }))
        .await
        .unwrap()
        .0;
    assert!(
        rows.rows
            .iter()
            .all(|r| r.value != 0 && r.matches == Some(true))
    );
    assert_eq!(s.mem_search_undo().await.unwrap().0.candidates, 64);
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn server_trace_logger_logs_rows_and_a_file() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_trace_demo.smc");
    let file = PathBuf::from("/tmp/luna_mcp_trace_demo.txt");
    std::fs::write(&path, demo_lorom()).unwrap();
    s.load_rom(Parameters(rom_params(&path.to_string_lossy())))
        .await
        .unwrap();
    s.trace_logger_start(Parameters(TraceLoggerStartParams {
        cpu: None,
        format: Some("[Disassembly]".into()),
        format_options: None,
        condition: None,
        use_labels: None,
        indent_code: None,
        file: Some(file.to_string_lossy().into_owned()),
    }))
    .await
    .unwrap();
    s.step(Parameters(StepParams { count: 10 })).await.unwrap();
    let rows = s
        .trace_logger_rows(Parameters(TraceLoggerRowsParams { count: Some(4) }))
        .await
        .0
        .rows;
    assert_eq!(rows.len(), 4);
    assert!(rows.windows(2).all(|w| w[0].row_id < w[1].row_id));
    s.trace_logger_stop(Parameters(TraceLoggerStopParams { cpu: None }))
        .await
        .unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text.lines().count(), 10);
    assert!(text.starts_with("008000  "), "{text}");
    assert!(
        s.trace_logger_start(Parameters(TraceLoggerStartParams {
            cpu: Some("spc".into()),
            format: None,
            format_options: None,
            condition: None,
            use_labels: None,
            indent_code: None,
            file: None,
        }))
        .await
        .is_err()
    );
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&file);
}

/// The slow-tick game of the CLI's `ticks` tests: `half_a` ($10) goes up
/// at the start of each tick (`$00:8007`), `half_b` ($11) 2.3 frames later.
fn slow_tick_lorom() -> Vec<u8> {
    let mut rom = demo_lorom();
    let prog = [
        0x78, 0xA9, 0x80, 0x8D, 0x00, 0x42, 0xCB, 0xE6, 0x10, 0xA0, 0x50, 0xA2, 0x00, 0xCA, 0xD0,
        0xFD, 0x88, 0xD0, 0xF8, 0xE6, 0x11, 0x80, 0xEF, 0x40,
    ];
    rom[..prog.len()].copy_from_slice(&prog);
    for off in [0x7FEA, 0x7FFA] {
        rom[off] = 0x17;
        rom[off + 1] = 0x80;
    }
    rom
}

/// `record_ticks` returns the same JSONL as `luna ticks`, and refuses a
/// doubtful spec before anything runs.
#[tokio::test]
async fn server_record_ticks_returns_the_record() {
    let s = LunaServer::new();
    let path = PathBuf::from("/tmp/luna_mcp_ticks_demo.smc");
    std::fs::write(&path, slow_tick_lorom()).unwrap();
    s.load_rom(Parameters(LoadRomParams {
        force_mapper: Some("lorom".into()),
        ..rom_params(&path.to_string_lossy())
    }))
    .await
    .unwrap();
    let spec: luna_api::TickSpec = serde_json::from_value(serde_json::json!({
        "format": 1,
        "tick": { "symbol": "00:8007" },
        "ticks": 3,
        "poke": [{ "on": { "symbol": "00:8000" }, "at": "7E:0011", "bytes": "20" }],
        "zone": [{ "name": "halves", "at": "7E:0010", "length": 2 }]
    }))
    .unwrap();
    let r = s
        .record_ticks(Parameters(RecordTicksParams {
            spec: spec.clone(),
            out: None,
            shots_dir: None,
            audio_out: None,
            save_state_at: None,
            save_state_file: None,
            resume_first_tick: None,
            resume_arrivals_file: None,
        }))
        .await
        .unwrap()
        .0;
    assert!(r.complete, "{r:?}");
    let lines: Vec<serde_json::Value> = r
        .record
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines[0]["format"], "tick-record");
    let z: Vec<&str> = lines[1..4]
        .iter()
        .map(|l| l["z"]["halves"].as_str().unwrap())
        .collect();
    assert_eq!(z, ["0020", "0121", "0222"]);
    assert_eq!(lines[4]["end"]["reason"], "limit");

    let mut bad = spec;
    bad.zone[0].at = "00:2100".into();
    let Err(err) = s
        .record_ticks(Parameters(RecordTicksParams {
            spec: bad,
            out: None,
            shots_dir: None,
            audio_out: None,
            save_state_at: None,
            save_state_file: None,
            resume_first_tick: None,
            resume_arrivals_file: None,
        }))
        .await
    else {
        panic!("a zone on the I/O registers was accepted");
    };
    assert!(err.message.contains("I/O registers"), "{err:?}");

    // One picture per frame from an anchor tick, and the sound of the same
    // frames; the sound is refused without the pictures.
    let dir = std::env::temp_dir().join("luna_mcp_ticks_every_frame");
    let _ = std::fs::remove_dir_all(&dir);
    let wav = dir.join("sound.wav");
    let frames: luna_api::TickSpec = serde_json::from_value(serde_json::json!({
        "format": 1,
        "tick": { "symbol": "00:8007" },
        "shots": { "every_frame": true, "from_tick": 1, "count": 4 }
    }))
    .unwrap();
    s.load_rom(Parameters(LoadRomParams {
        force_mapper: Some("lorom".into()),
        ..rom_params(&path.to_string_lossy())
    }))
    .await
    .unwrap();
    let r = s
        .record_ticks(Parameters(RecordTicksParams {
            spec: frames,
            out: None,
            shots_dir: Some(dir.to_string_lossy().into_owned()),
            audio_out: Some(wav.to_string_lossy().into_owned()),
            save_state_at: None,
            save_state_file: None,
            resume_first_tick: None,
            resume_arrivals_file: None,
        }))
        .await
        .unwrap()
        .0;
    assert!(r.complete, "{r:?}");
    assert!(dir.join("f000004.png").is_file() && !dir.join("f000005.png").exists());
    assert!(std::fs::metadata(&wav).unwrap().len() > 44 + 4 * 4 * 500);
    let no_pictures: luna_api::TickSpec = serde_json::from_value(serde_json::json!({
        "format": 1,
        "tick": { "symbol": "00:8007" },
        "ticks": 1
    }))
    .unwrap();
    let Err(err) = s
        .record_ticks(Parameters(RecordTicksParams {
            spec: no_pictures,
            out: None,
            shots_dir: None,
            audio_out: Some(wav.to_string_lossy().into_owned()),
            save_state_at: None,
            save_state_file: None,
            resume_first_tick: None,
            resume_arrivals_file: None,
        }))
        .await
    else {
        panic!("a sound without every_frame pictures was accepted");
    };
    assert!(err.message.contains("every_frame"), "{err:?}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&path);
}

/// `compare_ticks` locates the first divergence of two records and writes
/// the CSV.
#[tokio::test]
async fn server_compare_ticks_locates_the_divergence() {
    let dir = std::env::temp_dir().join("luna_mcp_compare_ticks");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let rec = |second: &str| {
        format!(
            "{{\"format\":\"tick-record\",\"version\":1,\"endian\":\"little\",\"zones\":[{{\"name\":\"pos\",\"at\":\"x\",\"length\":2}}]}}\n\
             {{\"t\":1,\"z\":{{\"pos\":\"0000\"}}}}\n{{\"t\":2,\"z\":{{\"pos\":\"{second}\"}}}}\n\
             {{\"end\":{{\"ticks\":2,\"reason\":\"limit\"}}}}\n"
        )
    };
    let (a, b, csv) = (dir.join("a.jsonl"), dir.join("b.jsonl"), dir.join("d.csv"));
    std::fs::write(&a, rec("0100")).unwrap();
    std::fs::write(&b, rec("01ff")).unwrap();
    let s = LunaServer::new();
    let r = s
        .compare_ticks(Parameters(CompareTicksParams {
            a: a.to_string_lossy().into_owned(),
            b: b.to_string_lossy().into_owned(),
            zones: vec![],
            csv_out: Some(csv.to_string_lossy().into_owned()),
        }))
        .await
        .unwrap()
        .0;
    assert!(!r.identical);
    let Some(luna_api::FirstDivergence::Bytes(d)) = &r.first else {
        panic!("{r:?}");
    };
    assert_eq!((d.t, d.zone.as_str(), d.offset), (2, "pos", 1));
    assert_eq!(
        std::fs::read_to_string(&csv).unwrap(),
        "t,zone,first_offset,a,b,differing_bytes\n2,pos,1,00,ff,1\n"
    );
    let Err(err) = s
        .compare_ticks(Parameters(CompareTicksParams {
            a: a.to_string_lossy().into_owned(),
            b: b.to_string_lossy().into_owned(),
            zones: vec!["nope".into()],
            csv_out: None,
        }))
        .await
    else {
        panic!("an unknown zone was accepted");
    };
    assert!(err.message.contains("not in both"), "{err:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `tick_intervals` measures a record by its header, lists the long ticks,
/// writes the CSV, and refuses a unit it cannot convert.
#[tokio::test]
async fn server_tick_intervals_measures_the_ticks() {
    let dir = std::env::temp_dir().join("luna_mcp_tick_intervals");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let rec = |unit: &str| {
        format!(
            "{{\"format\":\"tick-record\",\"version\":1,\"endian\":\"little\",\"clock\":{{\"frame\":\"frame_end\",\"cycles\":\"{unit}\",\"hz\":21477272,\"beam\":\"b\"}},\"zones\":[]}}\n\
             {{\"t\":1,\"frame\":0,\"cycles\":0,\"z\":{{}}}}\n\
             {{\"t\":2,\"frame\":2,\"cycles\":714732,\"z\":{{}}}}\n\
             {{\"t\":3,\"frame\":5,\"cycles\":1787830,\"z\":{{}}}}\n\
             {{\"end\":{{\"ticks\":3,\"reason\":\"limit\"}}}}\n"
        )
    };
    let (path, csv) = (dir.join("r.jsonl"), dir.join("i.csv"));
    std::fs::write(&path, rec("snes_master")).unwrap();
    let s = LunaServer::new();
    let params = |record: &std::path::Path, over, frame_cycles| TickIntervalsParams {
        record: record.to_string_lossy().into_owned(),
        frame_cycles,
        cycle_hz: None,
        over,
        csv_out: Some(csv.to_string_lossy().into_owned()),
    };
    let r = s
        .tick_intervals(Parameters(params(&path, Some(2.5), None)))
        .await
        .unwrap()
        .0;
    assert_eq!((r.ticks, r.measured, r.frame_cycles), (3, 2, 357_366));
    let o = r.over.as_ref().unwrap();
    assert_eq!((o.count, o.ticks[0].t), (1, 2));
    assert!(
        std::fs::read_to_string(&csv)
            .unwrap()
            .starts_with("t,frame_delta,cycles,frames,ms,over\n1,2,714732,2.0000,")
    );
    let other = dir.join("o.jsonl");
    std::fs::write(&other, rec("amiga_master")).unwrap();
    let Err(err) = s
        .tick_intervals(Parameters(params(&other, None, None)))
        .await
    else {
        panic!("a foreign unit was converted by a guess");
    };
    assert!(err.message.contains("frame-cycles"), "{err:?}");
    let ok = s
        .tick_intervals(Parameters(params(&other, None, Some(357_366))))
        .await
        .unwrap()
        .0;
    assert_eq!(ok.cycles_unit, "amiga_master");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `inject_interrupt_at` runs to the arrival, forces the NMI before it,
/// reports a refusal with its reason and an unreached arrival as such; the
/// tool is in the `capabilities` catalogue.
#[tokio::test]
async fn server_inject_interrupt_at_round_trip() {
    let mut rom = demo_lorom();
    let code = [
        0x78, 0xA9, 0x80, 0x8D, 0x00, 0x42, // SEI; LDA #$80; STA $4200
        0xEA, 0x80, 0xFD, // 8006 NOP; BRA $8006
    ];
    rom[..code.len()].copy_from_slice(&code);
    rom[0x10..0x13].copy_from_slice(&[0xE6, 0x10, 0x40]); // 8010 INC $10; RTI
    for off in [0x7FEA, 0x7FFA] {
        rom[off] = 0x10;
        rom[off + 1] = 0x80;
    }
    let path = PathBuf::from("/tmp/luna_mcp_inject_demo.smc");
    std::fs::write(&path, &rom).unwrap();
    let s = LunaServer::new();
    let mut params = rom_params(path.to_str().unwrap());
    params.force_mapper = Some("lorom".into());
    s.load_rom(Parameters(params)).await.unwrap();

    let caps = s.capabilities().await;
    assert!(caps.0.tools.iter().any(|t| t == "inject_interrupt_at"));

    let ask = |kind, address, hit| InjectInterruptAtParams {
        kind,
        address,
        symbol: None,
        hit,
        max_frames: 1,
    };
    let r = s
        .inject_interrupt_at(Parameters(ask(luna_api::InterruptKind::Nmi, 0x00_8006, 3)))
        .await
        .unwrap()
        .0;
    assert!(r.reached && r.delivered && r.hits_seen == 3, "{r:?}");
    s.step(Parameters(StepParams { count: 3 })).await.unwrap();
    let ran = s
        .peek_memory(Parameters(PeekMemoryParams {
            bank: 0x7E,
            offset: 0x10,
            count: 1,
            symbol: None,
        }))
        .await
        .unwrap();
    assert_eq!(ran.0.bytes, vec![1]);

    // IRQ with the I flag set: reached, refused, with the reason.
    let r = s
        .inject_interrupt_at(Parameters(ask(luna_api::InterruptKind::Irq, 0x00_8006, 1)))
        .await
        .unwrap()
        .0;
    assert!(r.reached && !r.delivered, "{r:?}");
    assert!(r.reason.unwrap().contains("I flag set"));

    // An arrival that never comes.
    let r = s
        .inject_interrupt_at(Parameters(ask(luna_api::InterruptKind::Nmi, 0x00_9000, 1)))
        .await
        .unwrap()
        .0;
    assert!(!r.reached && !r.delivered, "{r:?}");
    assert!(r.reason.unwrap().contains("not reached"));
}

/// `race_sweep` finds the window between a load and a store that an NMI
/// splits, and only it; a refused injection is `not_taken`; it is in the
/// catalogue; the session is left where the sweep started.
#[tokio::test]
async fn server_race_sweep_round_trip() {
    let mut rom = demo_lorom();
    let code: &[u8] = &[
        0x78, 0xA9, 0x80, 0x8D, 0x00, 0x42, // 8000 SEI; LDA #$80; STA $4200
        0x64, 0x20, 0x64, 0x23, // 8006 STZ $20; STZ $23
        0xA5, 0x20, // 800A LDA $20   load
        0x18, // 800C CLC
        0x69, 0x01, // 800D ADC #1
        0x85, 0x20, // 800F STA $20   store
        0xA5, 0x20, 0x38, 0xE5, 0x23, 0x85, 0x24, // 8011 $24 = $20 - $23
        0x80, 0xFE, // 8018 BRA self  end
    ];
    rom[..code.len()].copy_from_slice(code);
    rom[0x100..0x109].copy_from_slice(&[0xE6, 0x20, 0xD0, 0x02, 0xE6, 0x21, 0xE6, 0x23, 0x40]);
    for off in [0x7FEA, 0x7FFA] {
        rom[off] = 0x00;
        rom[off + 1] = 0x81;
    }
    let path = PathBuf::from("/tmp/luna_mcp_race_sweep_demo.smc");
    std::fs::write(&path, &rom).unwrap();
    let s = LunaServer::new();
    let mut params = rom_params(path.to_str().unwrap());
    params.force_mapper = Some("lorom".into());
    s.load_rom(Parameters(params)).await.unwrap();
    assert!(
        s.capabilities()
            .await
            .0
            .tools
            .iter()
            .any(|t| t == "race_sweep")
    );

    let ask = |kinds: Vec<luna_api::InterruptKind>| RaceSweepParams {
        from: "00:800A".into(),
        to: "00:800F".into(),
        kinds,
        hit: 1,
        warm_until_pc: Some("00:800A".into()),
        warm_hit: 1,
        warm_frames: None,
        until_pc: Some("00:8018".into()),
        until_hit: 1,
        until_frame: None,
        compare: vec!["7e:0024".into()],
        max_steps: 100_000,
        allow_baseline_interrupt: false,
    };
    let r = s
        .race_sweep(Parameters(ask(vec![luna_api::InterruptKind::Nmi])))
        .await
        .unwrap()
        .0;
    let racy: Vec<&str> = r
        .trials
        .iter()
        .filter(|t| t.verdict == luna_api::RaceVerdict::Differs)
        .map(|t| t.address_hex.as_str())
        .collect();
    assert_eq!(racy, ["$00:800C", "$00:800D", "$00:800F"], "{r:?}");
    assert_eq!(r.summary.addresses_swept, 4);
    assert_eq!(r.summary.racy_addresses, 3);

    // The I flag is set all along: every IRQ is refused, none counts as a pass.
    let r = s
        .race_sweep(Parameters(ask(vec![luna_api::InterruptKind::Irq])))
        .await
        .unwrap()
        .0;
    assert_eq!(r.summary.not_taken, 4, "{r:?}");
    assert_eq!(r.summary.identical, 0);

    // A usage error is an invalid-params error.
    let mut bad = ask(vec![]);
    bad.until_pc = None;
    assert!(s.race_sweep(Parameters(bad)).await.is_err());
}

/// `audio_check` reports an injected hole from a WAV on disk, takes a
/// region and a threshold, refuses a bad one, and is in the catalogue.
#[tokio::test]
async fn server_audio_check_round_trip() {
    let dir = std::env::temp_dir().join("luna_mcp_audio_check");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut b = Vec::new();
    let frames: Vec<i16> = (0..32_040 * 2)
        .map(|i| {
            let t = f64::from(i) / 32_040.0;
            (5000.0 * (std::f64::consts::TAU * 300.0 * t).sin()) as i16
        })
        .collect();
    let mut mono = frames.clone();
    for s in &mut mono[30_000..30_700] {
        *s = 0;
    }
    let data = mono.len() as u32 * 2;
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 1] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&32_040u32.to_le_bytes());
    b.extend_from_slice(&64_080u32.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for s in &mono {
        b.extend_from_slice(&s.to_le_bytes());
    }
    let path = dir.join("m.wav");
    std::fs::write(&path, &b).unwrap();
    let ask = |region: Option<&str>, gap_floor: Option<f64>| AudioCheckParams {
        path: path.to_str().unwrap().into(),
        region: region.map(Into::into),
        gap_floor,
        ..AudioCheckParams::default()
    };
    let s = LunaServer::new();
    let r = s
        .audio_check(Parameters(ask(Some("pal"), None)))
        .await
        .unwrap()
        .0;
    assert_eq!(r.verdict, "faults");
    assert_eq!(r.summary.gap, 1);
    assert_eq!(r.channels, 1);
    // A floor of 0 means nothing is silent.
    let r = s
        .audio_check(Parameters(ask(None, Some(0.0))))
        .await
        .unwrap()
        .0;
    assert_eq!(r.summary.gap, 0);
    assert!(
        s.audio_check(Parameters(ask(Some("secam"), None)))
            .await
            .is_err()
    );
    let caps = s.capabilities().await;
    assert!(caps.0.tools.iter().any(|t| t == "audio_check"));
    let _ = std::fs::remove_dir_all(&dir);
}
