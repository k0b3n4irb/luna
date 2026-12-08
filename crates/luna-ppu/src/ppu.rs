//! [`Ppu`] register dispatch.
//!
//! The PPU is memory-mapped at `$00-$3F:$2100-$213F` (and the mirror in
//! `$80-$BF`). This module exposes [`Ppu::write`] / [`Ppu::read`]
//! taking the **low 6 bits of the offset** (`0x00`-`0x3F`) — the bus
//! is responsible for the bank/region routing.

use crate::memory::{Cgram, Oam, VmainSettings, Vram};
use crate::renderer::{
    FRAME_H, FRAME_H_MAX, FRAME_W, LAYERS, LayerPixel, LayerRow, RenderOptions, SpriteEntry,
    SpriteEval, decode_all_sprites, evaluate_sprite_line, obj_eval_latch,
    render_scanline_partial_into_from,
};
// `render_scanline_into` is no longer used directly here — full-line
// renders go through `flush_partial_scanline`.

/// Per-line OBJ evaluation cache: `(scanline_y, (decoded_sprites, eval))`,
/// decoded once per line and reused across that line's flush segments.
type LineObjCache = (u16, Box<([SpriteEntry; 128], SpriteEval)>);

/// PPU register offsets (relative to `$2100`).
pub mod register {
    /// `$2100` — INIDISP: forced blank + master brightness.
    pub const INIDISP: u8 = 0x00;
    /// `$2101` — OBSEL: sprite OAM size + base.
    pub const OBSEL: u8 = 0x01;
    /// `$2102/$2103` — OAMADDL/H.
    pub const OAMADDL: u8 = 0x02;
    /// `$2102/$2103` — OAMADDL/H.
    pub const OAMADDH: u8 = 0x03;
    /// `$2104` — OAMDATA (write).
    pub const OAMDATA: u8 = 0x04;
    /// `$2105` — BGMODE.
    pub const BGMODE: u8 = 0x05;
    /// `$2106` — MOSAIC.
    pub const MOSAIC: u8 = 0x06;
    /// `$2107` — BG1SC: BG1 tilemap address & size.
    pub const BG1SC: u8 = 0x07;
    /// `$2108` — BG2SC.
    pub const BG2SC: u8 = 0x08;
    /// `$2109` — BG3SC.
    pub const BG3SC: u8 = 0x09;
    /// `$210A` — BG4SC.
    pub const BG4SC: u8 = 0x0A;
    /// `$210B` — BG12NBA: BG1/2 character base.
    pub const BG12NBA: u8 = 0x0B;
    /// `$210C` — BG34NBA: BG3/4 character base.
    pub const BG34NBA: u8 = 0x0C;
    /// `$210D` — BG1HOFS (write-twice latch).
    pub const BG1HOFS: u8 = 0x0D;
    /// `$210E` — BG1VOFS.
    pub const BG1VOFS: u8 = 0x0E;
    /// `$210F` — BG2HOFS.
    pub const BG2HOFS: u8 = 0x0F;
    /// `$2110` — BG2VOFS.
    pub const BG2VOFS: u8 = 0x10;
    /// `$2111` — BG3HOFS.
    pub const BG3HOFS: u8 = 0x11;
    /// `$2112` — BG3VOFS.
    pub const BG3VOFS: u8 = 0x12;
    /// `$2113` — BG4HOFS.
    pub const BG4HOFS: u8 = 0x13;
    /// `$2114` — BG4VOFS.
    pub const BG4VOFS: u8 = 0x14;
    /// `$2115` — VMAIN: VRAM increment behaviour.
    pub const VMAIN: u8 = 0x15;
    /// `$2116/$2117` — VMADDL/H: VRAM word address.
    pub const VMADDL: u8 = 0x16;
    /// `$2116/$2117` — VMADDL/H: VRAM word address.
    pub const VMADDH: u8 = 0x17;
    /// `$2118/$2119` — VMDATAL/H: VRAM data (write).
    pub const VMDATAL: u8 = 0x18;
    /// `$2118/$2119` — VMDATAL/H: VRAM data (write).
    pub const VMDATAH: u8 = 0x19;
    /// `$2121` — CGADD: CGRAM word address.
    pub const CGADD: u8 = 0x21;
    /// `$2122` — CGDATA (write).
    pub const CGDATA: u8 = 0x22;
    /// `$2138` — OAMDATAREAD.
    pub const OAMDATAREAD: u8 = 0x38;
    /// `$2139/$213A` — VMDATALREAD/HREAD.
    pub const VMDATALREAD: u8 = 0x39;
    /// `$2139/$213A` — VMDATALREAD/HREAD.
    pub const VMDATAHREAD: u8 = 0x3A;
    /// `$213B` — CGDATAREAD.
    pub const CGDATAREAD: u8 = 0x3B;
    /// `$211A` M7SEL — Mode-7 H/V flip + screen-over mode.
    pub const M7SEL: u8 = 0x1A;
    /// `$211B` M7A — Mode-7 matrix element A (signed 8.8, write-twice).
    pub const M7A: u8 = 0x1B;
    /// `$211C` M7B — matrix B. Writing also triggers the M7A×M7B
    /// multiplication and updates MPYL/M/H.
    pub const M7B: u8 = 0x1C;
    /// `$211D` M7C — matrix C.
    pub const M7C: u8 = 0x1D;
    /// `$211E` M7D — matrix D.
    pub const M7D: u8 = 0x1E;
    /// `$211F` M7X — Mode-7 centre X (signed 13-bit, write-twice).
    pub const M7X: u8 = 0x1F;
    /// `$2120` M7Y — Mode-7 centre Y.
    pub const M7Y: u8 = 0x20;
    /// `$2134` MPYL — low byte of the Mode-7 hardware multiplier
    /// result (signed-16 M7A × signed-8 M7B\[high\], 24-bit total).
    pub const MPYL: u8 = 0x34;
    /// `$2135` MPYM — middle byte.
    pub const MPYM: u8 = 0x35;
    /// `$2136` MPYH — high byte.
    pub const MPYH: u8 = 0x36;
    /// `$2123` W12SEL — windows-1/2 enable + invert for BG1 and BG2.
    pub const W12SEL: u8 = 0x23;
    /// `$2124` W34SEL — same for BG3 and BG4.
    pub const W34SEL: u8 = 0x24;
    /// `$2125` WOBJSEL — same for OBJ and the color-math window.
    pub const WOBJSEL: u8 = 0x25;
    /// `$2126` WH0 — window 1 left X coordinate.
    pub const WH0: u8 = 0x26;
    /// `$2127` WH1 — window 1 right X coordinate.
    pub const WH1: u8 = 0x27;
    /// `$2128` WH2 — window 2 left X coordinate.
    pub const WH2: u8 = 0x28;
    /// `$2129` WH3 — window 2 right X coordinate.
    pub const WH3: u8 = 0x29;
    /// `$212A` WBGLOG — 2-bit window-combine logic for each BG layer.
    pub const WBGLOG: u8 = 0x2A;
    /// `$212B` WOBJLOG — combine logic for OBJ and math windows.
    pub const WOBJLOG: u8 = 0x2B;
    /// `$212C` TM — main-screen layer enable mask.
    pub const TM: u8 = 0x2C;
    /// `$212D` TS — sub-screen layer enable mask.
    pub const TS: u8 = 0x2D;
    /// `$212E` TMW — main-screen window mask (1 = disable layer
    /// inside the combined window region).
    pub const TMW: u8 = 0x2E;
    /// `$212F` TSW — sub-screen window mask.
    pub const TSW: u8 = 0x2F;
    /// `$2130` CGWSEL — color-math window / sub-screen-mix flags.
    pub const CGWSEL: u8 = 0x30;
    /// `$2131` CGADSUB — color-math operator + per-layer enable mask.
    pub const CGADSUB: u8 = 0x31;
    /// `$2132` COLDATA — fixed sub-screen colour, written one (R/G/B)
    /// channel at a time via the top 3 bits.
    pub const COLDATA: u8 = 0x32;
    /// `$2133` SETINI — interlace / hi-res / overscan flags.
    pub const SETINI: u8 = 0x33;
    /// `$213E` STAT77 — PPU1 status: OBJ range-over (bit 6) / time-over
    /// (bit 7), chip ID (bits 0-3). The interlace field flag lives in
    /// STAT78 bit 7, not here (ares `io.cpp:157-178`).
    pub const STAT77: u8 = 0x3E;
    /// `$213F` STAT78 — PPU2 status: interlace odd-field, region
    /// bit (PAL/NTSC), chip rev. Reads ALSO reset the BG scroll
    /// write-twice latch (a documented hardware side effect).
    pub const STAT78: u8 = 0x3F;
    /// `$2137` SLHV — latches the current H/V counters when read,
    /// returning open-bus.
    pub const SLHV: u8 = 0x37;
    /// `$213C` OPHCT — latched H counter (9-bit, read low then high).
    pub const OPHCT: u8 = 0x3C;
    /// `$213D` OPVCT — latched V counter (9-bit, read low then high).
    pub const OPVCT: u8 = 0x3D;
}

/// Per-layer state derived from `$2107-$2114`.
#[derive(Debug, Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct BgState {
    /// VRAM word address of the tilemap base.
    pub tilemap_addr_words: u16,
    /// VRAM word address of the layer's character (tile) base.
    pub char_addr_words: u16,
    /// 10-bit horizontal scroll.
    pub h_scroll: u16,
    /// 10-bit vertical scroll.
    pub v_scroll: u16,
    /// Tilemap SC bits 0-1 from `BG*SC`: 0=32x32, 1=64x32, 2=32x64, 3=64x64.
    pub tilemap_size: u8,
}

/// Convenience accessor for the renderer.
#[must_use]
pub(crate) const fn bg_state(ppu: &Ppu, idx: usize) -> BgState {
    ppu.bg[idx]
}

/// A PPU memory a port reads or writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PpuMemory {
    /// Video RAM (`$2118` / `$2119`, read through `$2139` / `$213A`),
    /// byte-addressed.
    Vram,
    /// Palette RAM (`$2122`, read through `$213B`), byte-addressed.
    Cgram,
    /// Sprite attribute memory (`$2104`, read through `$2138`),
    /// byte-addressed.
    Oam,
}

/// The picture of the frame that last completed, saved before the next
/// frame drew over it (see [`Ppu::present_completed_frame`]).
#[derive(Clone, Default)]
struct CompletedFrame {
    /// The next frame has not drawn its first row yet: the buffers still
    /// hold the completed picture, so nothing was saved.
    pending: bool,
    /// The saved buffers hold the completed picture.
    valid: bool,
    /// The accessors show the saved picture instead of the live buffers.
    showing: bool,
    framebuffer: Vec<[u8; 3]>,
    native: Vec<[u8; 3]>,
    native_wide_rows: Vec<bool>,
    layers: Vec<Option<LayerPixel>>,
}

/// One byte a port read from or wrote into a PPU memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PpuAccess {
    /// The memory.
    pub memory: PpuMemory,
    /// The byte's address in it.
    pub addr: u16,
    /// The byte read or written.
    pub value: u8,
    /// A write (else a read).
    pub write: bool,
    /// The read buffer's refill after a `VMADD` write, not a port read: a
    /// watchpoint sees it, the access counters do not (Mesen2 counts none).
    pub fill: bool,
}

/// The SNES Picture Processing Unit.
///
/// Owns VRAM / CGRAM / OAM, the `$21xx` register state and the
/// persistent framebuffer, which the scheduler fills one scanline (or
/// one partial segment) at a time through
/// [`Ppu::render_current_scanline`] and [`Ppu::flush_partial_scanline`].
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Ppu {
    /// 64 KB tile and tilemap memory.
    pub vram: Vram,
    /// Every byte the CPU or a DMA reads from or writes into VRAM, CGRAM
    /// or OAM through a port, in order, when a debugger asks for it
    /// (`None`, the default, records nothing). A VRAM read is the word
    /// the read buffer fetches, on a `$2139`/`$213A` read or a VMADD
    /// write. Never in a save-state.
    #[serde(skip)]
    pub debug_accesses: Option<Vec<PpuAccess>>,
    /// VRAM provenance journal (`None` = off); see [`crate::provenance`].
    /// Never in a save-state.
    #[serde(skip)]
    pub(crate) prov: Option<Box<crate::provenance::VramProv>>,
    /// The writer of the next `$2118` / `$2119` write, set by the system
    /// glue while the journal is on.
    #[serde(skip)]
    pub(crate) prov_writer: crate::provenance::VramWriter,
    /// 512 B palette memory.
    pub cgram: Cgram,
    /// 544 B object attribute memory.
    pub oam: Oam,

    // ---------- Visual registers ----------
    /// `$2100` INIDISP — bit 7 = forced blank, bits 0-3 = brightness.
    pub inidisp: u8,
    /// `$2101` OBSEL — sprite OAM size & character base.
    pub obsel: u8,
    /// `$2105` BGMODE — mode (bits 0-2) + BG3 priority + tile sizes.
    pub bgmode: u8,
    /// `$2106` MOSAIC.
    pub mosaic: u8,
    /// The vertical mosaic counter (ares `mosaic.vcounter`, Mesen2
    /// `_mosaicScanlineCounter`): reloaded to `size + 1` on line 1 and when
    /// mosaic goes from all-off to on, decremented at the start of every
    /// line, reloaded to `size` when it reaches 0. A block's source line is
    /// `line - (size - counter)`.
    pub mosaic_vcounter: u8,
    /// The line [`Self::mosaic_vcounter`] was last stepped for: the counter
    /// describes that line only.
    pub mosaic_line: u16,
    /// `$2130` CGWSEL — bit 7:6 force-main-black region, bit 5:4
    /// math-enable region (both reference the colour-math window),
    /// bit 1 sub-BG/OBJ enable, bit 0 direct-colour mode for 8bpp.
    pub cgwsel: u8,
    /// `$2131` CGADSUB — bit 7 add/subtract, bit 6 half-color, bit 5
    /// backdrop, bit 4 OBJ palettes 4-7, bits 3:0 BG4..BG1 enables.
    pub cgadsub: u8,
    /// `$2132` COLDATA: red channel of the fixed sub-screen colour
    /// (5 bits, 0-31). Updated by writes whose bit 5 is set.
    pub coldata_r: u8,
    /// `$2132` COLDATA: green channel (5 bits). Bit 6 selects.
    pub coldata_g: u8,
    /// `$2132` COLDATA: blue channel (5 bits). Bit 7 selects.
    pub coldata_b: u8,
    /// `$2123-$2125` — per-region window enable / invert bits.
    /// Layout, per layer (BG1, BG2, BG3, BG4, OBJ, math):
    ///   bit 0 = window-1 invert (1 = use "outside" semantics)
    ///   bit 1 = window-1 enable
    ///   bit 2 = window-2 invert
    ///   bit 3 = window-2 enable
    /// `w12sel` packs BG1 (low nibble) + BG2 (high nibble),
    /// `w34sel` packs BG3 + BG4, `wobjsel` packs OBJ + math.
    pub w12sel: u8,
    /// `$2124` W34SEL — same control word for BG3 (low nibble) and
    /// BG4 (high nibble). See [`Self::w12sel`] for bit semantics.
    pub w34sel: u8,
    /// `$2125` WOBJSEL — OBJ (low nibble) and the dedicated colour-
    /// math window (high nibble). Same per-nibble layout.
    pub wobjsel: u8,
    /// `$2126` WH0 — window 1 left X (inclusive).
    pub wh0: u8,
    /// `$2127` WH1 — window 1 right X (inclusive).
    pub wh1: u8,
    /// `$2128` WH2 — window 2 left X.
    pub wh2: u8,
    /// `$2129` WH3 — window 2 right X.
    pub wh3: u8,
    /// `$212A` WBGLOG — 2-bit window-combine logic per BG.
    /// Layout: bits 0-1 = BG1, 2-3 = BG2, 4-5 = BG3, 6-7 = BG4.
    /// Values: 0 = OR, 1 = AND, 2 = XOR, 3 = XNOR.
    pub wbglog: u8,
    /// `$212B` WOBJLOG — bits 0-1 = OBJ logic, bits 2-3 = math.
    pub wobjlog: u8,
    /// `$212C` TM — main-screen layer enable mask
    /// (bit 0..4 = BG1..BG4, OBJ).
    pub tm: u8,
    /// `$212D` TS — sub-screen layer enable mask.
    pub ts: u8,
    /// `$212E` TMW — main-screen window mask
    /// (1 bit = disable that layer inside the combined window).
    pub tmw: u8,
    /// `$212F` TSW — sub-screen window mask.
    pub tsw: u8,
    /// BG1-4 derived state ($2107-$2114).
    pub bg: [BgState; 4],
    /// `$211A` M7SEL: bit 0 = H-flip, bit 1 = V-flip, bits 7:6 =
    /// screen-over mode (00/01 wrap, 10 transparent, 11 use-tile-0).
    /// (ares io.cpp:411-414 — NOT the bit 7/6/1:0 layout some docs imply.)
    pub m7sel: u8,
    /// Mode-7 matrix element A — signed 8.8, scales the horizontal
    /// component of the projected X axis.
    pub m7a: i16,
    /// Mode-7 matrix element B — signed 8.8, scales the vertical
    /// component of the projected X axis. Writes also retrigger the
    /// hardware multiplier (see [`Self::mpy_result`]).
    pub m7b: i16,
    /// Mode-7 matrix element C — horizontal component of Y axis.
    pub m7c: i16,
    /// Mode-7 matrix element D — vertical component of Y axis.
    pub m7d: i16,
    /// Mode-7 centre X (signed 13-bit, sign-extended to i16).
    pub m7x: i16,
    /// Mode-7 centre Y.
    pub m7y: i16,
    /// Mode-7 horizontal scroll `M7HOFS` (`$210D`), signed 13-bit,
    /// sign-extended to i16. Distinct from `bg[0].h_scroll`: `$210D`
    /// feeds *both* the 10-bit BG1 scroll and this 13-bit Mode-7
    /// scroll, which uses the shared Mode-7 latch (ares io.cpp:308).
    pub m7_hofs: i16,
    /// Mode-7 vertical scroll `M7VOFS` (`$210E`), signed 13-bit.
    pub m7_vofs: i16,
    /// `$2133` SETINI — bit 7: external sync, bit 6: EXTBG (Mode-7
    /// BG2 overlay), bit 5: hi-res 512×448, bit 4: overscan,
    /// bit 3: pseudo-512, bit 2: V-mosaic disable, bit 1: interlace.
    pub setini: u8,
    /// `$213E` STAT77 — read-side latch for the PPU1 status byte.
    /// Bit 7 toggles per field in interlace mode; bits 0-3 = chip ID
    /// (we return 1 — model 5C77).
    pub stat77: u8,
    /// OBJ range-over: more than 32 sprites evaluated on some scanline
    /// this frame. Exposed at `$213E` bit 6; cleared at frame start
    /// (ares `object.cpp:11-14`).
    pub obj_range_over: bool,
    /// OBJ time-over: more than 34 sprite tiles on some scanline this
    /// frame. Exposed at `$213E` bit 7.
    pub obj_time_over: bool,
    /// `$213F` STAT78 — read-side latch for the PPU2 status byte.
    /// Bit 7 = interlace odd-field flag, bit 4 = region (1 = PAL,
    /// 0 = NTSC), bits 0-3 = chip revision (= 3, the ares/Mesen2 model).
    pub stat78: u8,
    /// Latched H counter (9-bit) from the last $2137/$4201-bit7
    /// trigger. Exposed at OPHCT.
    pub ophct: u16,
    /// Latched V counter (9-bit). Exposed at OPVCT.
    pub opvct: u16,
    /// "High-byte pending" flag for OPHCT — first read returns the
    /// low byte (and sets this), second returns the high byte (and
    /// clears it).
    pub ophct_hi_pending: bool,
    /// Same for OPVCT.
    pub opvct_hi_pending: bool,
    /// "Latch hit" bit: set when the H/V counters were latched
    /// since the last STAT78 read. Exposed at STAT78 bit 6.
    pub external_latch_hit: bool,
    /// Mirror of the WRIO (`$4201`) bit-7 latch line, kept current by
    /// the bus on every `$4201` write. While the line is held LOW,
    /// STAT78 bit 6 reads 1 and the read does NOT clear the latch flag
    /// (ares io.cpp `$213f`: `if(!cpu.pio().bit(7)) ppu2.mdr.bit(6)=1;
    /// else { bit6 = latch.counters; latch.counters = 0; }`). Powers up
    /// high (the PIO out-pins reset to `$FF`).
    pub pio_bit7: bool,
    /// Interlace field parity, exposed at STAT78 ($213F) bit 7. Toggles
    /// every frame at the V-counter wrap (ares `counter/inline.hpp:32`
    /// `time.field ^= 1`) — unconditionally, even in progressive mode.
    /// With interlace on, it also selects the even/odd logical row the
    /// hi-res BG and OBJ renderers sample.
    pub field: bool,
    /// `$2134-$2136 MPYL/M/H` — 24-bit hardware multiplier result.
    /// Updated whenever M7A or M7B's high byte is written:
    /// `M7A (signed 16) × M7B_high (signed 8) → 24-bit signed`.
    pub mpy_result: i32,
    /// Shared latch for the Mode-7 write-twice registers
    /// (\$211B-\$2120). Each write `value` shifts the latch and
    /// stores the 16-bit pair `(latch_low, value_high)`.
    pub m7_latch: u8,
    /// Latch for the BG H/V scroll write-twice protocol.
    /// `$210D-$2114` are written low byte first, then high byte (bits
    /// 0-1 land as the top 2 bits of the 10-bit scroll). The PPU keeps
    /// TWO shared latches across all eight BG-scroll registers (ares
    /// `latch.bgofsPPU1`/`bgofsPPU2`): every H write updates both, every V
    /// write updates only PPU1. The H formula reads bits 3-9 from PPU1 and
    /// bits 0-2 from PPU2 — the genuine write-twice cross-latch quirk.
    bgofs_ppu1: u8,
    bgofs_ppu2: u8,

    // ---------- PPU open-bus (MDR) tracking ----------
    /// PPU1's internal data-bus latch (ares `ppu1.mdr`). Updated by
    /// every read the PPU1 chip serves (OAM/VRAM data, MPY, STAT77);
    /// returned verbatim for the PPU1 write-only family
    /// `$2104-06/$2108-0A/$2114-16/$2118-1A/$2124-26/$2128-2A`.
    pub ppu1_mdr: u8,
    /// PPU2's internal data-bus latch (ares `ppu2.mdr`). Updated —
    /// sometimes only partially, leaving stale bits — by CGDATAREAD,
    /// OPHCT/OPVCT and STAT78 reads.
    pub ppu2_mdr: u8,

    // ---------- Diagnostic counters (debug-only, not on hot path) ----------
    /// How many times `$2100` (INIDISP) has been written since reset.
    /// Exposed in the `luna-api` state snapshot to detect "the game never
    /// touched INIDISP again after init" (= NMI handler not running).
    pub inidisp_write_count: u64,

    /// Persistent framebuffer, written one scanline at a time by the
    /// scheduler via [`Ppu::render_current_scanline`]. Consumers
    /// (`luna-api::Emulator::render_frame_png`, the GUI, etc.) read
    /// this directly for zero-cost frame access — they no longer need
    /// to re-render the whole frame on every request.
    ///
    /// Tests that hand-build a `Ppu` and call
    /// [`render_frame_with`](crate::render_frame_with) bypass this
    /// buffer entirely and get a freshly-computed `Vec`.
    ///
    /// Serialized in the save-state: it is the last fully-rendered frame,
    /// part of observable state, so restoring rewinds the displayed image
    /// to exactly the save point (front-ends hold the last non-blank frame
    /// between renders, so this must round-trip).
    ///
    /// Allocated to [`FRAME_H_MAX`] rows; [`Self::frame_height`] says how
    /// many the current frame uses (224, or 239 under overscan).
    pub framebuffer: Vec<[u8; 3]>,
    /// SETINI bit 2 as latched at the top of the current frame (ares
    /// `main.cpp:4` `state.overscan`, Mesen2 `_overscanFrame`): the
    /// picture is 239 lines for the whole frame, whatever the register
    /// does mid-way.
    frame_overscan: bool,
    /// The dot (H-clock / 4, 0..341) of the CPU or DMA access in progress,
    /// set by the bus before it touches a register. Unlike
    /// `last_flushed_dot` it is not clamped to the 256 picture dots, so
    /// an `HBlank` access reads as `HBlank`.
    pub beam_dot: u16,
    /// Native-resolution capture toggle (issue #115). Off by default — the
    /// dual-write in the compositor and the per-field rows cost time, so only
    /// a consumer that asked for native output pays for it.
    #[serde(skip)]
    pub native_capture: bool,
    /// Leave the picture uncomputed: the per-scanline flush advances its
    /// cursor and writes no pixel. Everything a program can observe is
    /// unchanged — registers, VRAM / OAM / CGRAM, the per-line sprite
    /// evaluation and its `$213E` flags, the mosaic counter — since the
    /// compositor only reads the PPU. For a run that reads memory and
    /// never the screen, where composing pixels is over half the work.
    #[serde(skip)]
    pub skip_pixels: bool,
    /// The native 512×448 frame, maintained per scanline when
    /// [`Self::native_capture`] is on: hi-res dots keep their sub/main
    /// subpixel pair side by side (lores dots are duplicated), and the two
    /// interlace fields land on rows `2y` / `2y+1` (duplicated when not
    /// interlaced). Empty when capture is off. Not console state — a debug
    /// capture, regenerable — so save states skip it.
    #[serde(skip)]
    pub native_framebuffer: Vec<[u8; 3]>,
    /// Per row of the native capture's picture: whether the PPU drew it
    /// wide — Mode 5 / 6, pseudo-512 (SETINI bit 3) or interlace (bit 0) —
    /// as it last drew that row. Empty when capture is off.
    #[serde(skip)]
    pub native_wide_rows: Vec<bool>,
    /// Each layer alone (BG1-BG4, then OBJ), maintained per scanline by
    /// the compositor while [`Self::set_layer_capture`] is on: the
    /// layer's own pixel (colour and depth) where it shows one, `None`
    /// where it is transparent. Empty when capture is off. A debug
    /// capture, not console state: save states skip it.
    #[serde(skip)]
    pub layer_framebuffer: Vec<Option<LayerPixel>>,
    /// The frame that just completed, kept when the next frame starts
    /// drawing over its picture before anyone has looked (see
    /// [`Self::present_completed_frame`]). Not console state: save states
    /// skip it.
    #[serde(skip)]
    completed: CompletedFrame,

    /// How far the current scanline has been rendered into the
    /// framebuffer. Phase 2 of gap G6: a `$21xx` write that lands
    /// mid-scanline calls [`Ppu::flush_partial_scanline`] to commit
    /// pixels `last_flushed_dot..current_dot` with the OLD state
    /// BEFORE the write takes effect. Reset to 0 by
    /// [`Ppu::scanline_reset`] at every scanline boundary.
    pub last_flushed_dot: u16,

    /// Per-line OBJ evaluation cache `(y, (sprites, eval))`, decoded once
    /// per scanline and reused across all of that line's flush segments
    /// (PERF-3). Without it, every mid-line `$21xx` write that triggers a
    /// partial flush re-decodes all 128 OAM entries. Caching once per line
    /// also matches hardware (OBJ is evaluated once, during the prior
    /// line's `HBlank`) rather than re-evaluating per segment. Transient —
    /// cleared by [`Ppu::scanline_reset`]; not part of the save-state.
    #[serde(skip)]
    line_sprites: Option<LineObjCache>,

    /// `true` when the screen is currently being scanned out — i.e.
    /// not in forced blank (`INIDISP.7 == 0`) AND the current scanline
    /// is visible (`< vblank_start_line`). Updated by the bus layer
    /// before every PPU register write. Gap G7: writes to VRAM
    /// (`$2118/$2119`), CGRAM (`$2122`), and OAM (`$2104`) during
    /// active display silently DROP the data byte on real hardware —
    /// the address/latch counter still advances. ares ppu_io.cpp:19-45,
    /// Mesen2 SnesPpu.cpp:2046-2057 (`CanAccessVram`).
    pub active_display: bool,
    /// PPU line the scheduler is currently drawing — the line object
    /// evaluation is working on (see [`Self::obj_eval_latch`]). Updated by
    /// the per-line render entry points.
    pub current_line: u16,

    /// Accumulator: set `true` whenever a *visible* scanline is rendered
    /// with forced-blank OFF during the current frame. Snapshotted into
    /// [`Ppu::frame_visible_content`] (and cleared) at each frame wrap by
    /// [`Ppu::latch_frame_content`].
    pub frame_visible_content_accum: bool,

    /// Whether the just-completed frame showed any visible (non-forced-
    /// blank) content. Distinct from the *instantaneous* INIDISP bit 7:
    /// a game that re-blanks during `VBlank` every frame (e.g. Super FX
    /// titles preparing the next double-buffer) reads forced-blank at the
    /// frame boundary yet *did* display content during active scanout.
    /// Front-ends gate "publish this frame vs hold the last good one" on
    /// this, not on the instantaneous flag, so such frames aren't dropped.
    pub frame_visible_content: bool,
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}

impl Ppu {
    /// Build a powered-on PPU (all RAM zeroed, registers reset).
    #[must_use]
    pub fn new() -> Self {
        Self {
            vram: Vram::new(),
            debug_accesses: None,
            prov: None,
            prov_writer: crate::provenance::VramWriter::default(),
            cgram: Cgram::new(),
            oam: Oam::new(),
            inidisp: 0x80, // post-reset: forced blank
            obsel: 0,
            bgmode: 0,
            mosaic: 0,
            mosaic_vcounter: 0,
            mosaic_line: u16::MAX,
            cgwsel: 0,
            cgadsub: 0,
            coldata_r: 0,
            coldata_g: 0,
            coldata_b: 0,
            w12sel: 0,
            w34sel: 0,
            wobjsel: 0,
            wh0: 0,
            wh1: 0,
            wh2: 0,
            wh3: 0,
            wbglog: 0,
            wobjlog: 0,
            // TM default to "all main layers on" matches the most
            // common driver-init pattern (drivers explicitly write
            // their final mask before un-blanking, so the default
            // mostly affects bring-up correctness; "all on" gives
            // us back-compat with the pre-window-aware renderer).
            tm: 0x1F,
            ts: 0,
            tmw: 0,
            tsw: 0,
            bg: [BgState::default(); 4],
            m7sel: 0,
            m7a: 0,
            m7b: 0,
            m7c: 0,
            m7d: 0,
            m7x: 0,
            m7y: 0,
            m7_hofs: 0,
            m7_vofs: 0,
            mpy_result: 0,
            m7_latch: 0,
            setini: 0,
            // Initial PPU1 chip-ID = 1, no over flags, interlace field 0.
            stat77: 0x01,
            obj_range_over: false,
            obj_time_over: false,
            // PPU2 (5C78) chip rev = 3 — both references' model: ares
            // defaults `versionPPU2` to 3 (ppu.cpp:52, read back through
            // STAT78 at io.cpp:170) and Mesen2 reports 3. Was 2 through
            // v1.15.0 — an unintentional off-by-one from the original
            // diagnostic-registers commit, not a console-revision target
            // (issue #207). Region bit (4) defaults to 0 (NTSC); PAL
            // emulation can flip this on cart load.
            stat78: 0x03,
            ophct: 0,
            opvct: 0,
            ophct_hi_pending: false,
            opvct_hi_pending: false,
            external_latch_hit: false,
            pio_bit7: true,
            field: false,
            bgofs_ppu1: 0,
            bgofs_ppu2: 0,
            ppu1_mdr: 0,
            ppu2_mdr: 0,
            inidisp_write_count: 0,
            framebuffer: vec![[0u8; 3]; FRAME_W * FRAME_H_MAX],
            frame_overscan: false,
            beam_dot: 0,
            native_capture: false,
            skip_pixels: false,
            native_framebuffer: Vec::new(),
            native_wide_rows: Vec::new(),
            layer_framebuffer: Vec::new(),
            completed: CompletedFrame::default(),
            last_flushed_dot: 0,
            line_sprites: None,
            // Post-reset state is forced-blanked (INIDISP=$80), so
            // active_display starts false.
            active_display: false,
            current_line: 0,
            // Post-reset: nothing displayed yet.
            frame_visible_content_accum: false,
            frame_visible_content: false,
        }
    }

    /// Snapshot the current frame's "visible content shown" accumulator
    /// into [`Ppu::frame_visible_content`] and reset it for the next
    /// frame. Called by the scheduler at the frame wrap, so the published
    /// value always describes the frame whose framebuffer is now complete
    /// — pairing race-free with the frame counter.
    pub const fn latch_frame_content(&mut self) {
        self.frame_visible_content = self.frame_visible_content_accum;
        self.frame_visible_content_accum = false;
        // The picture just completed is in the buffers; the first row the
        // next frame draws saves it before overwriting it.
        self.completed.valid = false;
        self.completed.showing = false;
        self.completed.pending = true;
    }

    /// Show the picture of the frame that just completed, whole, from here
    /// until the next row is drawn.
    ///
    /// A step that ends past the frame wrap — a DMA that spans the
    /// boundary runs its whole length in one step — leaves the live
    /// buffers holding the new frame's first rows on the old frame's last
    /// ones: a picture no screen ever showed. A caller that stopped *at* a
    /// frame boundary (`--until-frame`) wants the frame that just
    /// completed. Its picture was saved before the first of those rows;
    /// the readers ([`Self::framebuffer`], [`Self::native_framebuffer`],
    /// [`Self::layer_frame`], [`Self::native_frame_is_wide`]) return it
    /// until the beam draws again, then go back to the live buffers, whose
    /// rows of the new frame were never touched. Returns whether the
    /// picture was drawn over.
    pub const fn present_completed_frame(&mut self) -> bool {
        self.completed.showing = self.completed.valid;
        self.completed.showing
    }

    /// Save the completed frame before the first row of the next one is
    /// drawn over it.
    fn save_completed_frame(&mut self) {
        self.completed.pending = false;
        self.completed.framebuffer.clone_from(&self.framebuffer);
        self.completed.native.clone_from(&self.native_framebuffer);
        self.completed
            .native_wide_rows
            .clone_from(&self.native_wide_rows);
        self.completed.layers.clone_from(&self.layer_framebuffer);
        self.completed.valid = true;
    }

    /// ares `latch.oamAddress` for the line being drawn right now: the
    /// sprite object evaluation last found on it, as far as this line has
    /// progressed. `$2104` / `$2138` accesses land there while the picture
    /// is being drawn (see `Oam::write_during_render`).
    #[must_use]
    pub fn obj_eval_latch(&self) -> u8 {
        let sprites = decode_all_sprites(self);
        obj_eval_latch(self, &sprites, self.current_line, self.last_flushed_dot)
    }

    /// Render the current visible scanline `y` into the persistent
    /// framebuffer, using the live PPU register state. Called by the
    /// scheduler at the end of every visible scanline (gap G6 Phase 1).
    ///
    /// Equivalent to a full-line flush: renders pixels
    /// `last_flushed_dot..FRAME_W` and resets the partial-flush cursor.
    /// PPU line 0 (the pre-render line) and lines past the picture
    /// ([`Ppu::frame_height`]) render nothing.
    pub fn render_current_scanline(&mut self, y: u16, opts: RenderOptions) {
        self.current_line = y;
        // OBJ range/time-over flags accumulate over the frame and clear
        // at its start (ares object.cpp:11-14). Evaluate per line and OR
        // in; the renderer applies the matching 32/34 drop. The frame's
        // picture height is latched here too (ares `main.cpp:4`).
        if y == 0 {
            self.obj_range_over = false;
            self.obj_time_over = false;
            self.frame_overscan = self.setini & 0x04 != 0;
        }
        // Evaluate this line's sprites ONCE (cached + reused by every
        // segment, PERF-3) and OR in the overflow flags. Blank lines
        // contribute no flags (matching the old guard) and need no decode.
        // ares evaluates objects for lines 0..=vdisp-2 (`object.cpp:32`),
        // i.e. exactly the lines that feed the visible rows; PPU line 0
        // displays nothing, so it evaluates nothing here.
        if self.inidisp & 0x80 == 0 && y > 0 {
            self.ensure_line_sprites(y);
            let (range_over, time_over) = self
                .line_sprites
                .as_ref()
                .map_or((false, false), |(_, b)| (b.1.range_over, b.1.time_over));
            self.obj_range_over |= range_over;
            self.obj_time_over |= time_over;
        }
        self.flush_partial_scanline_inner(y, FRAME_W as u16, opts);
        self.scanline_reset();
        self.mosaic_scanline(y + 1);
    }

    /// Step the vertical mosaic counter for line `v`, at its start (ares
    /// `Mosaic::scanline`, H = 0).
    const fn mosaic_scanline(&mut self, v: u16) {
        let on = self.mosaic & 0x0F != 0;
        let size = (self.mosaic >> 4) + 1;
        if v == 1 {
            self.mosaic_vcounter = if on { size + 1 } else { 0 };
        }
        if self.mosaic_vcounter != 0 {
            self.mosaic_vcounter -= 1;
            if self.mosaic_vcounter == 0 {
                self.mosaic_vcounter = if on { size } else { 0 };
            }
        }
        self.mosaic_line = v;
    }

    /// ares `mosaic.voffset()` for line `y`: how many lines above `y` its
    /// mosaic block starts (`size - vcounter`, which is negative on the
    /// line `$2106` switched mosaic on). The live counter answers for the
    /// line being drawn; any other line (a whole-frame re-render from the
    /// final register state) gets what the counter holds when nothing
    /// changes during the frame: blocks start on line 1.
    #[must_use]
    pub(crate) fn mosaic_voffset(&self, y: u16) -> i32 {
        let size = i32::from(self.mosaic >> 4) + 1;
        if y == self.mosaic_line {
            size - i32::from(self.mosaic_vcounter)
        } else {
            i32::from(y.saturating_sub(1)) % size
        }
    }

    /// Decode + evaluate this scanline's OBJ once and cache it on
    /// `line_sprites`, keyed by `y`. Re-decodes only when the cached line
    /// differs (or the cache was cleared at the last boundary). The
    /// overflow flags live on the cached [`SpriteEval`]; this does NOT
    /// touch `obj_range_over` / `obj_time_over` (the caller ORs those once
    /// per line).
    fn ensure_line_sprites(&mut self, y: u16) {
        if self.line_sprites.as_ref().is_some_and(|(cy, _)| *cy == y) {
            return;
        }
        let sprites = decode_all_sprites(self);
        // Evaluated one line ahead of the row it lands on (see the
        // `obj_y` note in `renderer::render_scanline_partial_into_from`):
        // the cache key stays the PPU line `y` the caller asked for.
        let eval = evaluate_sprite_line(self, &sprites, y.wrapping_sub(1));
        self.line_sprites = Some((y, Box::new((sprites, eval))));
    }

    /// Render pixels `last_flushed_dot..end_x` of scanline `y` into the
    /// persistent framebuffer using the current PPU register state, and
    /// advance `last_flushed_dot` to `end_x`. Phase 2 of gap G6 — the
    /// bus layer calls this BEFORE applying a `$21xx` write so the
    /// in-progress scanline gets the pre-write pixels committed.
    ///
    /// PPU line 0 (the pre-render line), a line past the picture
    /// ([`Ppu::frame_height`]) or `end_x <= last_flushed_dot` renders
    /// nothing.
    pub fn flush_partial_scanline(&mut self, y: u16, end_x: u16, opts: RenderOptions) {
        self.flush_partial_scanline_inner(y, end_x, opts);
    }

    /// Core of [`flush_partial_scanline`]. Reuses the once-per-line OBJ
    /// decode + evaluation cached on [`Self::line_sprites`] (PERF-3) so the
    /// (interlace-doubled) render never re-decodes all 128 OAM entries per
    /// segment. The cache is `take`n into a local for the render so the
    /// interlace path can still mutate `self.field`, then restored.
    fn flush_partial_scanline_inner(&mut self, y: u16, end_x: u16, opts: RenderOptions) {
        self.current_line = y;
        // Hardware line origin (gap #7, proven by the HiColor charts vs
        // the hardware references + a Mesen2 capture): the displayed
        // picture is PPU lines 1..=224, and the content the PPU computes
        // for line V is scanned out as framebuffer row V-1 (ares renders
        // line V into output row V-1; Mesen2's first visible scanline is
        // 1). `y` is the PPU line V — all content math below stays keyed
        // by it; only the framebuffer row shifts. Line 0 is the
        // pre-render line: nothing is displayed.
        if y == 0 {
            return;
        }
        let yi = usize::from(y) - 1;
        if yi >= self.frame_height() {
            return;
        }
        // A save state from before overscan output carries 224 rows.
        if self.framebuffer.len() < FRAME_W * FRAME_H_MAX {
            self.framebuffer.resize(FRAME_W * FRAME_H_MAX, [0u8; 3]);
        }
        let start = self.last_flushed_dot.min(FRAME_W as u16);
        let end = end_x.min(FRAME_W as u16);
        if start >= end {
            return;
        }
        if self.skip_pixels {
            self.last_flushed_dot = end;
            return;
        }
        // Per-line OBJ eval, decoded once and reused (blank lines need
        // none). `take` the cache so the borrow doesn't pin `self` during
        // the interlace `self.field` mutations below; restored at the end.
        let cached = if self.inidisp & 0x80 == 0 {
            self.ensure_line_sprites(y);
            self.line_sprites.take()
        } else {
            None
        };
        let precomp = cached.as_ref().map(|(_, b)| (&b.0, &b.1));
        // Stack scratch row → partial render → copy into framebuffer.
        let mut row = [[0u8; 3]; FRAME_W];
        let si = usize::from(start);
        let ei = usize::from(end);
        // Native capture (issue #115): the un-collapsed pixels, written by
        // the compositor alongside the 256-wide row. One 512-wide row per
        // field; committed to `native_framebuffer` rows 2y / 2y+1 below.
        let capture = self.native_capture;
        let mut native_even = [[0u8; 3]; FRAME_W * 2];
        let mut native_odd = [[0u8; 3]; FRAME_W * 2];
        let layered = !self.layer_framebuffer.is_empty();
        let mut layer_row: [LayerRow; LAYERS] = [[None; FRAME_W]; LAYERS];
        if self.setini & 0x01 != 0 {
            // Interlace (Phase C): the 448-line image is collapsed to 224 by
            // averaging the two fields (logical lines y*2 and y*2+1) — the
            // vertical analog of the hi-res 512→256 "Option A" downsample.
            // Render the range once per field parity and blend → stable,
            // flicker-free output. (`field` still toggles for STAT78 reads;
            // the rendered frame uses both parities regardless.)
            let saved_field = self.field;
            let mut row_odd = [[0u8; 3]; FRAME_W];
            self.field = false;
            render_scanline_partial_into_from(
                self,
                y,
                start,
                end,
                opts,
                &mut row,
                precomp,
                capture.then_some(&mut native_even),
                layered.then_some(&mut layer_row),
            );
            self.field = true;
            render_scanline_partial_into_from(
                self,
                y,
                start,
                end,
                opts,
                &mut row_odd,
                precomp,
                capture.then_some(&mut native_odd),
                layered.then_some(&mut layer_row),
            );
            self.field = saved_field;
            for x in si..ei {
                for c in 0..3 {
                    row[x][c] = u8::midpoint(row[x][c], row_odd[x][c]);
                }
            }
        } else {
            render_scanline_partial_into_from(
                self,
                y,
                start,
                end,
                opts,
                &mut row,
                precomp,
                capture.then_some(&mut native_even),
                layered.then_some(&mut layer_row),
            );
            // Not interlaced: both native rows carry the same field.
            native_odd = native_even;
        }
        if self.completed.pending {
            self.save_completed_frame();
        }
        self.completed.showing = false;
        let off = yi * FRAME_W;
        self.framebuffer[off + si..off + ei].copy_from_slice(&row[si..ei]);
        if layered {
            for (l, layer) in layer_row.iter().enumerate() {
                let o = (l * FRAME_H_MAX + yi) * FRAME_W;
                self.layer_framebuffer[o + si..o + ei].copy_from_slice(&layer[si..ei]);
            }
        }
        if capture {
            let wide = matches!(self.bgmode & 0x07, 5 | 6) || self.setini & 0x09 != 0;
            if let Some(row) = self.native_wide_rows.get_mut(yi) {
                *row = wide || (si > 0 && *row);
            }
            let w = FRAME_W * 2;
            let (nsi, nei) = (si * 2, ei * 2);
            let even_off = (yi * 2) * w;
            let odd_off = (yi * 2 + 1) * w;
            self.native_framebuffer[even_off + nsi..even_off + nei]
                .copy_from_slice(&native_even[nsi..nei]);
            self.native_framebuffer[odd_off + nsi..odd_off + nei]
                .copy_from_slice(&native_odd[nsi..nei]);
        }
        self.last_flushed_dot = end;
        // Restore the per-line OBJ cache for the next segment of this line.
        self.line_sprites = cached;
    }

    /// Reset the partial-flush cursor to 0 and drop the per-line OBJ cache.
    /// Called by the scheduler at every scanline boundary so the next line
    /// starts from dot 0 and re-evaluates its sprites.
    pub fn scanline_reset(&mut self) {
        self.last_flushed_dot = 0;
        self.line_sprites = None;
    }

    /// Enable / disable the native 512×448 capture (issue #115). Enabling
    /// allocates (and zeroes) the buffer; content accumulates from the next
    /// rendered scanline on, so callers should let a full frame elapse before
    /// reading [`Self::native_framebuffer`].
    pub fn set_native_capture(&mut self, on: bool) {
        self.native_capture = on;
        if on {
            self.native_framebuffer = vec![[0u8; 3]; FRAME_W * 2 * FRAME_H_MAX * 2];
            self.native_wide_rows = vec![false; FRAME_H_MAX];
        } else {
            self.native_framebuffer = Vec::new();
            self.native_wide_rows = Vec::new();
        }
    }

    /// Enable / disable the per-layer capture: from the next rendered
    /// scanline on, the compositor also keeps each layer alone (see
    /// [`Self::layer_framebuffer`]), at the same instant as the picture.
    pub fn set_layer_capture(&mut self, on: bool) {
        self.layer_framebuffer = if on {
            vec![None; LAYERS * FRAME_H_MAX * FRAME_W]
        } else {
            Vec::new()
        };
    }

    /// Layer `layer` (0-3 = BG1-BG4, 4 = OBJ) of the current frame,
    /// row-major over [`Self::frame_height`] rows; empty when capture is
    /// off.
    #[must_use]
    pub fn layer_frame(&self, layer: usize) -> &[Option<LayerPixel>] {
        if self.layer_framebuffer.is_empty() || layer >= LAYERS {
            return &[];
        }
        let buf = if self.completed.showing && !self.completed.layers.is_empty() {
            &self.completed.layers
        } else {
            &self.layer_framebuffer
        };
        let o = layer * FRAME_H_MAX * FRAME_W;
        &buf[o..o + self.frame_height() * FRAME_W]
    }

    /// Rows the current frame's picture has: 224, or 239 when the frame
    /// started with SETINI overscan set (ares draws lines 1..vdisp-1;
    /// Mesen2 fills its 239-row buffer from line 1).
    #[must_use]
    pub const fn frame_height(&self) -> usize {
        if self.frame_overscan {
            FRAME_H_MAX
        } else {
            FRAME_H
        }
    }

    /// Rows of the native capture: twice [`Self::frame_height`].
    #[must_use]
    pub const fn native_frame_height(&self) -> usize {
        self.frame_height() * 2
    }

    /// Whether a row of the current picture was drawn wide (hi-res,
    /// pseudo-512 or interlace): the frame then needs the native capture's
    /// 512 columns to be shown whole. `false` when capture is off.
    #[must_use]
    pub fn native_frame_is_wide(&self) -> bool {
        let rows = if self.completed.showing && !self.completed.native_wide_rows.is_empty() {
            &self.completed.native_wide_rows
        } else {
            &self.native_wide_rows
        };
        rows.iter().take(self.frame_height()).any(|&w| w)
    }

    /// Did PPU line `y` (the row `y - 1` of the framebuffer, just rendered)
    /// put a pixel above black on screen? `false` for line 0, which
    /// displays nothing, and for a line past the picture.
    #[must_use]
    pub fn scanline_has_light(&self, y: u16) -> bool {
        let Some(row) = usize::from(y).checked_sub(1) else {
            return false;
        };
        self.framebuffer
            .get(row * FRAME_W..(row + 1) * FRAME_W)
            .is_some_and(|px| px.iter().any(|p| *p != [0, 0, 0]))
    }

    /// Borrow the current persistent framebuffer: 256 × [`Self::frame_height`]
    /// BGR888 pixels. Cheap accessor — no rendering happens here.
    #[must_use]
    pub fn framebuffer(&self) -> &[[u8; 3]] {
        let buf = if self.completed.showing {
            &self.completed.framebuffer
        } else {
            &self.framebuffer
        };
        let len = (FRAME_W * self.frame_height()).min(buf.len());
        &buf[..len]
    }

    /// Borrow the native capture: 512 × [`Self::native_frame_height`]
    /// pixels, empty when capture is off.
    #[must_use]
    pub fn native_framebuffer(&self) -> &[[u8; 3]] {
        let buf = if self.completed.showing && !self.completed.native.is_empty() {
            &self.completed.native
        } else {
            &self.native_framebuffer
        };
        let len = (FRAME_W * 2 * self.native_frame_height()).min(buf.len());
        &buf[..len]
    }

    /// Where a CPU CGRAM access lands right now (ares `io.cpp:47-61`,
    /// Mesen2 `CanAccessCgram`): while the picture is being drawn —
    /// display on, a picture line, dots 22..274 (H-clocks 88..1096) —
    /// the PPU owns CGRAM and the access hits the entry it last fetched
    /// for the pixel under the beam, not the CPU's CGADD. `None` outside
    /// that window. The bus sets [`Self::beam_dot`] and flushes the line
    /// to it before asking, so the latch is the current pixel's.
    #[must_use]
    pub fn cgram_access_redirect(&self) -> Option<u8> {
        (self.active_display && self.current_line > 0 && (22..274).contains(&self.beam_dot))
            .then(|| self.cgram.latched_address())
    }

    /// Read a PPU register. `offset` is the byte offset from `$2100`
    /// (`0x00..=0x3F`); `cpu_mdr` is the CPU's current data-bus latch
    /// (ares passes it as `data` into `PPU::readIO`).
    ///
    /// Open bus is faithful to ares `ppu/io.cpp readIO` (Mesen2
    /// `SnesPpu::Read` agrees): the two PPU chips each keep their own
    /// MDR latch. The PPU1 write-only family returns `ppu1.mdr`; every
    /// OTHER write-only register (INIDISP, BGMODE, scrolls, SETINI, …)
    /// and SLHV return the **CPU** MDR — they don't sit on either PPU
    /// chip's data bus. CGDATAREAD / OPHCT / OPVCT / STAT77 / STAT78
    /// update their chip's MDR only partially, leaving stale bits.
    pub fn read(&mut self, offset: u8, cpu_mdr: u8) -> u8 {
        match offset {
            // PPU1 write-only family (ares io.cpp:68-75): reads return
            // PPU1's data-bus latch unchanged.
            0x04..=0x06 | 0x08..=0x0A | 0x14..=0x16 | 0x18..=0x1A | 0x24..=0x26 | 0x28..=0x2A => {
                self.ppu1_mdr
            }
            register::OAMDATAREAD => {
                let latch = self.active_display.then(|| self.obj_eval_latch());
                let off = self.oam.read_offset(latch);
                self.ppu1_mdr = match latch {
                    Some(latch) => self.oam.read_during_render(latch),
                    None => self.oam.read(),
                };
                self.log_read(PpuMemory::Oam, off, self.ppu1_mdr, false);
                self.ppu1_mdr
            }
            register::VMDATALREAD | register::VMDATAHREAD => {
                let high = offset == register::VMDATAHREAD;
                // The read buffer refills from VRAM (outside the picture)
                // on the read VMAIN increments on.
                let fill = (self.vram.vmain.increment_on_high == high && !self.active_display)
                    .then(|| self.vram.byte_addr());
                self.ppu1_mdr = if high {
                    self.vram.read_hi_gated(!self.active_display)
                } else {
                    self.vram.read_lo_gated(!self.active_display)
                };
                if let Some(a) = fill {
                    self.log_vram_word(a, false);
                }
                self.ppu1_mdr
            }
            register::CGDATAREAD => {
                // Second (high) byte only drives bits 0-6 of PPU2's
                // MDR — bit 7 is stale (ares io.cpp:129-135). During the
                // picture the byte comes from the entry the PPU is
                // fetching (ares `readCGRAM`).
                let target = self.cgram_access_redirect();
                let high = self.cgram.read_high_pending();
                let off = self.cgram.read_offset(target);
                let v = self.cgram.read_at(target);
                self.log_read(PpuMemory::Cgram, off, v, false);
                self.ppu2_mdr = if high {
                    (self.ppu2_mdr & 0x80) | (v & 0x7F)
                } else {
                    v
                };
                self.ppu2_mdr
            }
            // Mode-7 hardware-multiplier result (also driven by
            // M7A / M7B writes outside Mode 7 — used as a fast
            // multiplier).
            register::MPYL => {
                self.ppu1_mdr = self.mpy_result as u8;
                self.ppu1_mdr
            }
            register::MPYM => {
                self.ppu1_mdr = (self.mpy_result >> 8) as u8;
                self.ppu1_mdr
            }
            register::MPYH => {
                self.ppu1_mdr = (self.mpy_result >> 16) as u8;
                self.ppu1_mdr
            }
            register::STAT77 => {
                // Bits 0-3 = PPU1 version, bit 4 = stale PPU1 MDR,
                // bit 5 = 0, bits 6/7 = range/time over (ares
                // io.cpp:158-164).
                self.ppu1_mdr = (self.stat77 & 0x0F)
                    | (self.ppu1_mdr & 0x10)
                    | (u8::from(self.obj_range_over) << 6)
                    | (u8::from(self.obj_time_over) << 7);
                self.ppu1_mdr
            }
            register::STAT78 => {
                // Reading $213F is documented to clear the shared
                // BG-scroll write-twice latch AND the "latch hit"
                // status bit as side effects. Bits 0-4 (PPU2 version +
                // PAL) come from `stat78`, bit 5 is stale PPU2 MDR,
                // bit 6 = latch hit, bit 7 = field (ares io.cpp:167-180).
                // Bit 6: while the WRIO latch line is held LOW the
                // counters latch continuously — the bit reads 1 and the
                // read does NOT clear the flag; with the line high it
                // reads (and clears) the latch-hit flag (ares io.cpp
                // $213f, Mesen2 SnesPpu::Read agree).
                let latch_bit = if self.pio_bit7 {
                    let hit = self.external_latch_hit;
                    self.external_latch_hit = false;
                    if hit { 0x40 } else { 0 }
                } else {
                    0x40
                };
                self.ppu2_mdr = (self.stat78 & 0x1F)
                    | (self.ppu2_mdr & 0x20)
                    | latch_bit
                    | (u8::from(self.field) << 7);
                self.bgofs_ppu1 = 0;
                self.bgofs_ppu2 = 0;
                // Reading $213F also resets the OPHCT/OPVCT byte-read
                // flip-flop (ares `io.cpp` $213f: `latch.hcounter = 0;
                // latch.vcounter = 0;`), so the next OPHCT/OPVCT read
                // returns the LOW byte. Without this the toggle drifts and
                // every other V-counter read returns the high byte (0 for
                // lines < 256) — which made Doom's raster IRQ handler read
                // V≈0, mis-dispatch to its no-ack branch, and re-fire the
                // H/V IRQ ~200×/frame, freezing the CPU at I=1 and
                // flickering the letterbox border.
                self.ophct_hi_pending = false;
                self.opvct_hi_pending = false;
                self.ppu2_mdr
            }
            register::OPHCT => {
                // Read low byte first, then high byte. The high read
                // drives only bit 0 of PPU2's MDR (H is 9-bit) — bits
                // 1-7 are stale (ares io.cpp:139-145).
                if self.ophct_hi_pending {
                    self.ophct_hi_pending = false;
                    self.ppu2_mdr = (self.ppu2_mdr & 0xFE) | ((self.ophct >> 8) & 0x01) as u8;
                } else {
                    self.ophct_hi_pending = true;
                    self.ppu2_mdr = self.ophct as u8;
                }
                self.ppu2_mdr
            }
            register::OPVCT => {
                if self.opvct_hi_pending {
                    self.opvct_hi_pending = false;
                    self.ppu2_mdr = (self.ppu2_mdr & 0xFE) | ((self.opvct >> 8) & 0x01) as u8;
                } else {
                    self.opvct_hi_pending = true;
                    self.ppu2_mdr = self.opvct as u8;
                }
                self.ppu2_mdr
            }
            // Every other register — INIDISP, BGMODE, the scroll /
            // VRAM-address / window / color-math / SETINI families, and
            // SLHV ($2137, whose latch side effect the caller performs) —
            // is write-only on BOTH PPU chips: the read drives neither
            // PPU MDR and returns the CPU's own data-bus latch
            // (ares io.cpp: `return data;`).
            _ => cpu_mdr,
        }
    }

    /// Record a port's read of `memory` at `addr` for a debugger.
    fn log_read(&mut self, memory: PpuMemory, addr: usize, value: u8, fill: bool) {
        if let Some(log) = self.debug_accesses.as_mut() {
            log.push(PpuAccess {
                memory,
                addr: addr as u16,
                value,
                write: false,
                fill,
            });
        }
    }

    /// Record the read buffer's fetch of the word at byte `a`.
    fn log_vram_word(&mut self, a: usize, fill: bool) {
        for b in [a, a.wrapping_add(1) & 0xFFFF] {
            self.log_read(PpuMemory::Vram, b, self.vram.peek(b as u16), fill);
        }
    }

    /// Record the fetch a VMADD write makes (none during the picture).
    fn log_vram_fill(&mut self) {
        if self.debug_accesses.is_some() && !self.active_display {
            self.log_vram_word(self.vram.byte_addr(), true);
        }
    }

    /// Decode `$2107-$210A BGxSC` (tilemap address + size bits).
    fn set_bg_tilemap(&mut self, bg_idx: usize, value: u8) {
        // bits 2-7: tilemap base in 1 KB units (i.e. 0x400 byte
        // increments = 0x200 word increments).
        let base_words = u16::from(value & 0xFC) << 8;
        self.bg[bg_idx].tilemap_addr_words = base_words;
        self.bg[bg_idx].tilemap_size = value & 0x03;
    }

    /// `$210D/$210F/$2111/$2113` H-scroll write-twice protocol.
    fn write_bg_h_scroll(&mut self, bg_idx: usize, value: u8) {
        // ares ppu/io.cpp:312-314 (BG1HOFS et al.). The H offset uses BOTH
        // shared scroll latches: bits 3-9 from the *previous* write
        // (`bgofs_ppu1 & ~7`), bits 0-2 from the write *two before*
        // (`bgofs_ppu2 & 7`), bits 8-9 from the new high byte. Both latches
        // then take the new byte. The two-latch cross is the real hardware
        // write-twice quirk (it only shows when scroll registers interleave;
        // a single latch mis-scrolled the sub-tile H offset in many games).
        self.bg[bg_idx].h_scroll = ((u16::from(value) << 8)
            | (u16::from(self.bgofs_ppu1) & !7)
            | (u16::from(self.bgofs_ppu2) & 7))
            & 0x03FF;
        self.bgofs_ppu1 = value;
        self.bgofs_ppu2 = value;
    }

    /// `$210E/$2110/$2112/$2114` V-scroll write-twice protocol.
    fn write_bg_v_scroll(&mut self, bg_idx: usize, value: u8) {
        // ares ppu/io.cpp:323-324 (BG1VOFS): V uses the FULL previous-write
        // latch (no PPU2 cross) and updates only `bgofs_ppu1`.
        self.bg[bg_idx].v_scroll = ((u16::from(value) << 8) | u16::from(self.bgofs_ppu1)) & 0x03FF;
        self.bgofs_ppu1 = value;
    }

    /// Set the two shared BG-scroll latches — used only by the power-on
    /// randomisation (ares `latch.bgofsPPU1 = random()`, `bgofsPPU2`, 3 bits).
    pub const fn set_bgofs_latches(&mut self, ppu1: u8, ppu2: u8) {
        self.bgofs_ppu1 = ppu1;
        self.bgofs_ppu2 = ppu2 & 7;
    }

    /// Mode-7 write-twice helper. Returns the new 16-bit value
    /// composed of `(latch_low, value_high)` and advances the
    /// shared latch. The Mode-7 latch is *separate* from the BG
    /// scroll latch — per fullsnes, every M7A-M7D / M7X / M7Y
    /// write feeds (and reads from) this single 8-bit register.
    fn write_m7_pair(&mut self, value: u8) -> u16 {
        let composed = (u16::from(value) << 8) | u16::from(self.m7_latch);
        self.m7_latch = value;
        composed
    }

    /// `$210D` also writes the 13-bit Mode-7 H scroll `M7HOFS`, which
    /// uses the *shared Mode-7 latch* — NOT the BG scroll latch
    /// (ares io.cpp:308-310). The value is `data << 8 | latch`, masked
    /// to 13 bits and sign-extended.
    fn write_m7_hofs(&mut self, value: u8) {
        let raw = self.write_m7_pair(value) & 0x1FFF;
        self.m7_hofs = ((raw as i16) << 3) >> 3;
    }

    /// `$210E` Mode-7 V scroll `M7VOFS` — see [`Self::write_m7_hofs`].
    fn write_m7_vofs(&mut self, value: u8) {
        let raw = self.write_m7_pair(value) & 0x1FFF;
        self.m7_vofs = ((raw as i16) << 3) >> 3;
    }

    /// Latch the current PPU H/V counters into OPHCT/OPVCT. Called
    /// by the `SnesBus` on:
    ///   * a WRIO (\$4201) write whose bit 7 FALLS (1 → 0) — the
    ///     hardware latch edge (ares cpu/io.cpp:143)
    ///   * a read of SLHV (\$2137) while WRIO bit 7 is high — also
    ///     returns open bus
    ///
    /// Both paths feed the SAME pair of latched values; the read
    /// protocol on OPHCT/OPVCT is separately tracked (low-then-high).
    pub const fn latch_counters(&mut self, h: u16, v: u16) {
        self.ophct = h & 0x1FF;
        self.opvct = v & 0x1FF;
        self.external_latch_hit = true;
    }

    /// Re-run the Mode-7 hardware multiplier. Triggered by writes
    /// to M7A or the high byte of M7B (i.e. the second of the two
    /// M7B writes). Computes `signed(M7A) × signed(M7B_high) →
    /// 24-bit signed result`; reads at MPYL/M/H expose it.
    fn update_mpy(&mut self) {
        // `M7B`'s upper byte is what the hardware uses; that's
        // bits 8..15 of our stored i16, i.e. (self.m7b >> 8) as i8.
        let a = i32::from(self.m7a);
        let b = i32::from((self.m7b >> 8) as i8);
        self.mpy_result = a * b;
    }

    /// Write a PPU register. `offset` is the byte offset from `$2100`.
    ///
    /// Writes do NOT touch `ppu1_mdr`/`ppu2_mdr` — those latch only on
    /// reads served by the respective PPU chip (ares `writeIO` never
    /// updates them; the CPU-side MDR is maintained by the bus).
    pub fn write(&mut self, offset: u8, value: u8) {
        match offset {
            register::INIDISP => {
                self.inidisp = value;
                self.inidisp_write_count = self.inidisp_write_count.saturating_add(1);
            }
            register::OBSEL => self.obsel = value,
            register::OAMADDL => self.oam.set_address_low(value),
            register::OAMADDH => self.oam.set_address_high(value),
            register::OAMDATA => {
                // Hardware redirects the write to the sprite evaluation is
                // looking at rather than dropping it (ares `io.cpp:39-45`).
                let written = if self.active_display {
                    let latch = self.obj_eval_latch();
                    self.oam.write_during_render(value, latch)
                } else {
                    self.oam.write(value)
                };
                if let (Some(log), Some((off, count))) = (self.debug_accesses.as_mut(), written) {
                    for a in off..off + count {
                        log.push(PpuAccess {
                            memory: PpuMemory::Oam,
                            addr: a as u16,
                            value: self.oam.peek(a as u16),
                            write: true,
                            fill: false,
                        });
                    }
                }
            }
            register::BGMODE => self.bgmode = value,
            register::MOSAIC => {
                let was_on = self.mosaic & 0x0F != 0;
                self.mosaic = value;
                if !was_on && value & 0x0F != 0 {
                    // The vertical counter is reloaded when mosaic becomes
                    // enabled (ares `io.cpp` `$2106`; Mesen2 `SnesPpu.cpp`,
                    // "FF6's mosaic effect is broken ... without this").
                    self.mosaic_vcounter = (value >> 4) + 2;
                }
            }
            register::BG1SC => self.set_bg_tilemap(0, value),
            register::BG2SC => self.set_bg_tilemap(1, value),
            register::BG3SC => self.set_bg_tilemap(2, value),
            register::BG4SC => self.set_bg_tilemap(3, value),
            register::BG12NBA => {
                self.bg[0].char_addr_words = u16::from(value & 0x0F) << 12;
                self.bg[1].char_addr_words = u16::from((value >> 4) & 0x0F) << 12;
            }
            register::BG34NBA => {
                self.bg[2].char_addr_words = u16::from(value & 0x0F) << 12;
                self.bg[3].char_addr_words = u16::from((value >> 4) & 0x0F) << 12;
            }
            register::BG1HOFS => {
                // $210D feeds both the BG1 (10-bit) and Mode-7 (13-bit)
                // scrolls, each with its own latch.
                self.write_bg_h_scroll(0, value);
                self.write_m7_hofs(value);
            }
            register::BG1VOFS => {
                self.write_bg_v_scroll(0, value);
                self.write_m7_vofs(value);
            }
            register::BG2HOFS => self.write_bg_h_scroll(1, value),
            register::BG2VOFS => self.write_bg_v_scroll(1, value),
            register::BG3HOFS => self.write_bg_h_scroll(2, value),
            register::BG3VOFS => self.write_bg_v_scroll(2, value),
            register::BG4HOFS => self.write_bg_h_scroll(3, value),
            register::BG4VOFS => self.write_bg_v_scroll(3, value),
            register::M7SEL => self.m7sel = value,
            register::M7A => {
                self.m7a = self.write_m7_pair(value) as i16;
                self.update_mpy();
            }
            register::M7B => {
                self.m7b = self.write_m7_pair(value) as i16;
                self.update_mpy();
            }
            register::M7C => self.m7c = self.write_m7_pair(value) as i16,
            register::M7D => self.m7d = self.write_m7_pair(value) as i16,
            register::M7X => {
                // 13-bit signed value, sign-extended for arithmetic.
                let raw = self.write_m7_pair(value) & 0x1FFF;
                self.m7x = ((raw as i16) << 3) >> 3;
            }
            register::M7Y => {
                let raw = self.write_m7_pair(value) & 0x1FFF;
                self.m7y = ((raw as i16) << 3) >> 3;
            }
            register::SETINI => self.setini = value,
            register::VMAIN => self.vram.vmain = VmainSettings::from_byte(value),
            register::VMADDL => {
                let hi = (self.vram.address >> 8) as u8;
                self.vram.set_address_gated(value, hi, !self.active_display);
                self.log_vram_fill();
            }
            register::VMADDH => {
                let lo = self.vram.address as u8;
                self.vram.set_address_gated(lo, value, !self.active_display);
                self.log_vram_fill();
            }
            register::VMDATAL | register::VMDATAH => {
                let written = if offset == register::VMDATAL {
                    self.vram.write_lo_gated(value, !self.active_display)
                } else {
                    self.vram.write_hi_gated(value, !self.active_display)
                };
                if let Some(addr) = written {
                    self.note_vram_write(addr);
                }
                if let (Some(log), Some(addr)) = (self.debug_accesses.as_mut(), written) {
                    log.push(PpuAccess {
                        memory: PpuMemory::Vram,
                        addr: addr as u16,
                        value,
                        write: true,
                        fill: false,
                    });
                }
            }
            register::CGADD => self.cgram.set_address(value),
            // CGRAM is never dropped on hardware — unlike VRAM/OAM, a CGDATA
            // write during active display always commits (ares io.cpp:55-60),
            // but while the picture is being drawn it lands on the entry the
            // PPU is fetching, not on CGADD (`cgram_access_redirect`). Gating
            // it broke ROMs that set the backdrop mid-frame (ControllerLatency)
            // and the HiColor CPU-IRQ palette streams.
            register::CGDATA => {
                let target = self.cgram_access_redirect();
                let written = self.cgram.write_at(value, target);
                if let (Some(log), Some(off)) = (self.debug_accesses.as_mut(), written) {
                    for a in [off, off + 1] {
                        log.push(PpuAccess {
                            memory: PpuMemory::Cgram,
                            addr: a as u16,
                            value: self.cgram.peek(a as u16),
                            write: true,
                            fill: false,
                        });
                    }
                }
            }
            register::W12SEL => self.w12sel = value,
            register::W34SEL => self.w34sel = value,
            register::WOBJSEL => self.wobjsel = value,
            register::WH0 => self.wh0 = value,
            register::WH1 => self.wh1 = value,
            register::WH2 => self.wh2 = value,
            register::WH3 => self.wh3 = value,
            register::WBGLOG => self.wbglog = value,
            register::WOBJLOG => self.wobjlog = value,
            register::TM => self.tm = value,
            register::TS => self.ts = value,
            register::TMW => self.tmw = value,
            register::TSW => self.tsw = value,
            register::CGWSEL => self.cgwsel = value,
            register::CGADSUB => self.cgadsub = value,
            register::COLDATA => {
                // Multiple channels can be selected per write (the
                // high 3 bits act as a per-channel write-enable mask),
                // and writes ACCUMULATE — drivers set R then G then B
                // with three sequential writes, and reads of any
                // unaddressed channel are preserved.
                let intensity = value & 0x1F;
                if value & 0x20 != 0 {
                    self.coldata_r = intensity;
                }
                if value & 0x40 != 0 {
                    self.coldata_g = intensity;
                }
                if value & 0x80 != 0 {
                    self.coldata_b = intensity;
                }
            }
            // Offsets with no arm above: the write is ignored (nothing
            // is stored).
            _ => {
                // Dropped.
            }
        }
    }
}

#[cfg(test)]
mod stat_tests {
    use super::*;

    #[test]
    fn stat77_returns_chip_id_1() {
        let mut p = Ppu::new();
        assert_eq!(p.read(register::STAT77, 0) & 0x0F, 0x01);
    }

    #[test]
    fn stat78_returns_chip_rev_3_and_ntsc_by_default() {
        let mut p = Ppu::new();
        let v = p.read(register::STAT78, 0);
        // Rev 3 = the ares default (ppu.cpp:52) and Mesen2's value
        // (issue #207 — was 2 through v1.15.0).
        assert_eq!(v & 0x0F, 0x03, "chip rev = 3");
        assert_eq!(v & 0x10, 0x00, "region bit clear = NTSC");
    }

    #[test]
    fn stat78_bit7_reflects_interlace_field() {
        let mut p = Ppu::new();
        assert_eq!(
            p.read(register::STAT78, 0) & 0x80,
            0x00,
            "field 0 → bit 7 clear"
        );
        p.field = true;
        assert_eq!(
            p.read(register::STAT78, 0) & 0x80,
            0x80,
            "field 1 → bit 7 set"
        );
    }

    #[test]
    fn stat78_read_clears_bg_scroll_latch() {
        let mut p = Ppu::new();
        // Push a value into the BG scroll latch by writing BG1HOFS once.
        p.write(register::BG1HOFS, 0x42);
        // Reading STAT78 should reset the latch — verified
        // indirectly by checking the next BG scroll write doesn't
        // see the stale 0x42 in the high byte.
        let _ = p.read(register::STAT78, 0);
        // Write a single BG2HOFS value; if the latch was cleared,
        // BG2 H scroll's high byte sees 0.
        p.write(register::BG2HOFS, 0x10);
        // h_scroll = (value << 8 | latch) & 0x3FF.
        // latch was cleared → expect 0x1000 & 0x3FF = 0.
        // (The 0x10 byte becomes the high byte of a 10-bit value
        // → bits 8-9 of that byte land in the scroll.)
        assert_eq!(p.bg[1].h_scroll & 0xFF, 0x00, "low byte = cleared latch");
    }

    #[test]
    fn bg_h_scroll_uses_two_shared_latches() {
        // ares ppu/io.cpp:312 — H offset = data<<8 | (ppu1 & ~7) | (ppu2 & 7).
        let mut p = Ppu::new();
        // Seed both shared latches via a BG1 H write (ppu1 = ppu2 = 0x05).
        p.write(register::BG1HOFS, 0x05);
        // A V write updates ONLY ppu1 (→ 0xF8); ppu2 stays 0x05.
        p.write(register::BG1VOFS, 0xF8);
        // The next H write takes bits 3-9 from ppu1 (0xF8) and bits 0-2 from
        // ppu2 (0x05) — the cross-latch quirk. A single latch would give
        // 0x02F8; the two-latch hardware gives 0x02FD.
        p.write(register::BG2HOFS, 0x02);
        assert_eq!(
            p.bg[1].h_scroll, 0x02FD,
            "two-latch cross: hi=0x02, bits3-7 from ppu1=0xF8, bits0-2 from ppu2=0x05"
        );
    }

    #[test]
    fn setini_stores_byte_verbatim() {
        let mut p = Ppu::new();
        p.write(register::SETINI, 0x55);
        assert_eq!(p.setini, 0x55);
    }

    #[test]
    fn ophct_opvct_use_write_twice_read_protocol() {
        let mut p = Ppu::new();
        p.latch_counters(0x123, 0x0AB);
        // First read = low byte; the second (high) read drives only
        // bit 0 of PPU2's MDR — bits 1-7 are STALE from the low read
        // (ares io.cpp: `ppu2.mdr.bit(0) = hcounter.bit(8)`).
        assert_eq!(p.read(register::OPHCT, 0), 0x23);
        assert_eq!(p.read(register::OPHCT, 0), (0x23 & 0xFE) | 0x01); // = 0x23
        // Third read cycles back to low again.
        assert_eq!(p.read(register::OPHCT, 0), 0x23);
        // OPVCT independent; V = 0x0AB → high bit 0, stale bits 1-7
        // from the 0xAB low read.
        assert_eq!(p.read(register::OPVCT, 0), 0xAB);
        assert_eq!(p.read(register::OPVCT, 0), 0xAB & 0xFE); // = 0xAA
    }

    #[test]
    fn latch_counters_sets_latch_hit_bit_visible_via_stat78() {
        let mut p = Ppu::new();
        // Before any latch the hit bit is clear.
        assert_eq!(p.read(register::STAT78, 0) & 0x40, 0);
        p.latch_counters(100, 50);
        let v = p.read(register::STAT78, 0);
        assert_eq!(v & 0x40, 0x40, "latch hit should be set");
        // Reading STAT78 clears the bit.
        assert_eq!(p.read(register::STAT78, 0) & 0x40, 0);
    }

    #[test]
    fn stat78_bit6_forced_high_and_uncleared_while_pio_low() {
        // ares io.cpp $213f: with WRIO bit 7 held LOW the counters latch
        // continuously — bit 6 reads 1 and the read does NOT clear the
        // latch-hit flag; releasing the line restores read-and-clear.
        let mut p = Ppu::new();
        p.pio_bit7 = false;
        assert_eq!(p.read(register::STAT78, 0) & 0x40, 0x40, "held low → 1");
        p.latch_counters(10, 20);
        assert_eq!(p.read(register::STAT78, 0) & 0x40, 0x40);
        assert!(
            p.external_latch_hit,
            "read while low must not clear the latch flag"
        );
        p.pio_bit7 = true;
        assert_eq!(p.read(register::STAT78, 0) & 0x40, 0x40, "flag survives");
        assert_eq!(p.read(register::STAT78, 0) & 0x40, 0, "then clears");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vram_upload_round_trip_via_registers() {
        let mut p = Ppu::new();
        // Set VRAM address to 0x1000 (word address), increment on
        // high-byte write.
        p.write(register::VMAIN, 0x80);
        p.write(register::VMADDL, 0x00);
        p.write(register::VMADDH, 0x10);
        // Write a 16-bit word: $BBAA → byte $AA at $2000, $BB at $2001.
        p.write(register::VMDATAL, 0xAA);
        p.write(register::VMDATAH, 0xBB);
        // Verify direct VRAM contents (byte address = word << 1).
        assert_eq!(p.vram.peek(0x2000), 0xAA);
        assert_eq!(p.vram.peek(0x2001), 0xBB);
        // Verify the word address advanced.
        assert_eq!(p.vram.address, 0x1001);
    }

    #[test]
    fn cgram_palette_upload_via_registers() {
        let mut p = Ppu::new();
        p.write(register::CGADD, 0x00);
        p.write(register::CGDATA, 0x1F); // low byte of color 0
        p.write(register::CGDATA, 0x00); // high byte → commit + advance
        assert_eq!(p.cgram.color(0), 0x001F);
        assert_eq!(p.cgram.address, 1);
    }

    #[test]
    fn partial_flush_isolates_pre_and_post_write_segments() {
        // Regression guard for the sub-range / boundary model: a PPU
        // register changed mid-scanline must affect ONLY the dots flushed
        // after the change — the earlier dots are already committed. This
        // invariant is exactly why luna's boundary-model HDMA is
        // hardware-correct: dot 276 is in HBlank, so a line's own HDMA (or
        // a late-HBlank register write) lands on the NEXT line, never
        // repainting the already-scanned-out visible dots. The reverted
        // dot-276 experiment (2026-06-17) broke this; this test keeps it from coming back.
        let mut p = Ppu::new();
        p.write(register::INIDISP, 0x0F); // full brightness, not forced-blank
        // All layers off (TM = 0 default) → every dot is the backdrop
        // (CGRAM[0]). Backdrop = colour A; flush dots 0..100 of line 0.
        p.write(register::CGADD, 0x00);
        p.write(register::CGDATA, 0x1F); // A = $001F (full red)
        p.write(register::CGDATA, 0x00);
        p.flush_partial_scanline(1, 100, RenderOptions::default());
        // Change the backdrop to colour B; flush the rest of the line.
        p.write(register::CGADD, 0x00);
        p.write(register::CGDATA, 0x00);
        p.write(register::CGDATA, 0x7C); // B = $7C00 (full blue)
        p.flush_partial_scanline(1, FRAME_W as u16, RenderOptions::default());

        let fb = p.framebuffer();
        let (a, b) = (fb[0], fb[200]);
        assert_ne!(a, b, "the two segments must render different backdrops");
        // Uniform within each segment, split exactly at dot 100.
        assert!(
            (0..100).all(|x| fb[x] == a),
            "pre-write dots 0..100 keep colour A"
        );
        assert!(
            (100..FRAME_W).all(|x| fb[x] == b),
            "post-write dots 100..256 take colour B"
        );
    }

    #[test]
    fn oam_low_table_via_registers() {
        let mut p = Ppu::new();
        p.write(register::OAMADDL, 0x00);
        p.write(register::OAMADDH, 0x00);
        p.write(register::OAMDATA, 0x10);
        p.write(register::OAMDATA, 0x20);
        assert_eq!(p.oam.peek(0), 0x10);
        assert_eq!(p.oam.peek(1), 0x20);
    }

    #[test]
    fn inidisp_write_count_tracks_writes() {
        let mut p = Ppu::new();
        assert_eq!(p.inidisp_write_count, 0);
        p.write(register::INIDISP, 0x80);
        p.write(register::INIDISP, 0x0F);
        p.write(register::INIDISP, 0x00);
        assert_eq!(p.inidisp_write_count, 3);
        // Writes to *other* registers don't bump the counter.
        p.write(register::BGMODE, 0xAB);
        assert_eq!(p.inidisp_write_count, 3);
    }

    #[test]
    fn read_write_only_register_returns_cpu_mdr_not_ppu_latch() {
        let mut p = Ppu::new();
        // $2100 (INIDISP) is write-only on BOTH PPU chips: a read
        // returns the CPU's data-bus latch (ares `return data;`), and
        // PPU writes must not disturb that — only the bus does.
        p.write(register::BGMODE, 0xAB);
        assert_eq!(p.read(register::INIDISP, 0x5A), 0x5A);
        // SLHV ($2137) likewise returns the CPU MDR.
        assert_eq!(p.read(register::SLHV, 0xC3), 0xC3);
    }

    #[test]
    fn ppu1_family_returns_ppu1_mdr_from_last_ppu1_read() {
        let mut p = Ppu::new();
        // Seed PPU1's MDR through a real PPU1 read (VRAM prefetch).
        p.vram.poke(0x0000, 0x42);
        p.write(register::VMAIN, 0x00);
        p.write(register::VMADDL, 0x00);
        p.write(register::VMADDH, 0x00);
        assert_eq!(p.read(register::VMDATALREAD, 0), 0x42);
        // $2104 (OAMDATA, write-only) sits on PPU1: it returns PPU1's
        // MDR — NOT the CPU MDR — and leaves it unchanged.
        assert_eq!(p.read(register::OAMDATA, 0x99), 0x42);
        assert_eq!(p.read(0x18, 0x99), 0x42); // $2118 VMDATAL, same family
    }

    #[test]
    fn stat77_bit4_and_stat78_bit5_are_stale_mdr_bits() {
        let mut p = Ppu::new();
        // Seed PPU1's MDR with a bit-4-set value via a VRAM read.
        p.vram.poke(0x0000, 0x10);
        p.write(register::VMAIN, 0x00);
        p.write(register::VMADDL, 0x00);
        p.write(register::VMADDH, 0x00);
        let _ = p.read(register::VMDATALREAD, 0);
        // STAT77 keeps PPU1 MDR bit 4, forces bit 5 to 0.
        let s77 = p.read(register::STAT77, 0);
        assert_eq!(s77 & 0x10, 0x10, "bit 4 stale from PPU1 MDR");
        assert_eq!(s77 & 0x20, 0, "bit 5 always 0");
        // Seed PPU2's MDR with bit 5 set via an OPVCT low read.
        p.latch_counters(0, 0x20);
        let _ = p.read(register::OPVCT, 0); // low byte = 0x20
        let s78 = p.read(register::STAT78, 0);
        assert_eq!(s78 & 0x20, 0x20, "bit 5 stale from PPU2 MDR");
    }

    #[test]
    fn cgram_high_byte_read_keeps_stale_ppu2_mdr_bit7() {
        let mut p = Ppu::new();
        // Word 0 = low 0x80 (bit 7 set), high 0x7F.
        p.cgram.poke(0, 0x80);
        p.cgram.poke(1, 0x7F);
        p.write(register::CGADD, 0x00);
        // Low read drives all 8 PPU2-MDR bits (0x80 → bit 7 set).
        assert_eq!(p.read(register::CGDATAREAD, 0), 0x80);
        // High read drives only bits 0-6; bit 7 stays stale (set).
        assert_eq!(p.read(register::CGDATAREAD, 0), 0x80 | 0x7F);
    }

    #[test]
    fn vram_read_register_round_trip() {
        let mut p = Ppu::new();
        // Seed VRAM directly.
        p.vram.poke(0x0000, 0x42);
        p.vram.poke(0x0001, 0x84);
        // Address & VMAIN.
        p.write(register::VMAIN, 0x00); // step 1, inc on low
        p.write(register::VMADDL, 0x00);
        p.write(register::VMADDH, 0x00); // triggers prefetch
        // First reads return the pre-fetched bytes.
        assert_eq!(p.read(register::VMDATALREAD, 0), 0x42);
        assert_eq!(p.read(register::VMDATAHREAD, 0), 0x84);
    }

    /// Stand up a PPU rendering a solid-red BG1 tile across the
    /// whole screen — used by several G6 per-scanline tests.
    fn ppu_with_solid_bg1_tile() -> Ppu {
        let mut p = Ppu::new();
        p.write(register::INIDISP, 0x0F); // unblanked, full brightness
        p.write(register::BGMODE, 0x01); // mode 1
        p.write(register::TM, 0x01); // BG1 on main
        p.write(0x07, 0x00); // BG1SC: tilemap at word $0000
        p.write(0x0B, 0x01); // BG12NBA: BG1 char base = word $1000
        // Tilemap entry 0 at byte $0000: tile 0, palette 0.
        p.vram.poke(0x0000, 0x00);
        p.vram.poke(0x0001, 0x00);
        // Tile 0 at VRAM byte $2000: each row = all colour 1 (2bpp).
        //   pix:  1 1 1 1 1 1 1 1
        //   bit0: 1 1 1 1 1 1 1 1 → 0xFF
        //   bit1: 0 0 0 0 0 0 0 0 → 0x00
        for row in 0..8 {
            p.vram.poke(0x2000 + row * 2, 0xFF);
            p.vram.poke(0x2001 + row * 2, 0x00);
        }
        // CGRAM[1] = red ($001F).
        p.cgram.poke(2, 0x1F);
        p.cgram.poke(3, 0x00);
        // CGRAM[0] = backdrop = black ($0000), default.
        p
    }

    #[test]
    fn compositor_latches_the_cgram_address_of_the_pixel_under_the_beam() {
        // ares `dac.cpp:158`: every palette fetch latches its address.
        // The solid BG1 line is colour 1 everywhere, so after any flush
        // the latch is 1; a blanked line fetches nothing.
        let mut p = ppu_with_solid_bg1_tile();
        p.flush_partial_scanline(10, 128, RenderOptions::default());
        assert_eq!(p.cgram.latched_address(), 1);
        p.write(register::TM, 0x00); // main screen off: backdrop = entry 0
        p.flush_partial_scanline(10, 200, RenderOptions::default());
        assert_eq!(p.cgram.latched_address(), 0);
    }

    #[test]
    fn cgram_access_during_the_picture_lands_on_the_ppu_fetch() {
        // ares `io.cpp:47-61`: display on, a picture line, H-clocks
        // 88..1096 (dots 22..274) — the access goes to the latched entry
        // while CGADD still advances. Outside that window it goes to
        // CGADD.
        let mut p = ppu_with_solid_bg1_tile();
        p.active_display = true;
        p.beam_dot = 100;
        p.flush_partial_scanline(10, 100, RenderOptions::default());
        assert_eq!(p.cgram.latched_address(), 1);
        assert_eq!(p.cgram_access_redirect(), Some(1));
        p.write(register::CGADD, 5);
        p.write(register::CGDATA, 0x34);
        p.write(register::CGDATA, 0x12);
        assert_eq!(p.cgram.color(1), 0x1234, "landed on the PPU's entry");
        assert_eq!(p.cgram.color(5), 0x0000, "CGADD's entry untouched");
        assert_eq!(p.cgram.address, 6, "CGADD advanced anyway");
        // Reads too: the low byte of entry 1, whatever CGADD says.
        p.write(register::CGADD, 5);
        assert_eq!(p.read(register::CGDATAREAD, 0), 0x34);
        assert_eq!(p.read(register::CGDATAREAD, 0), 0x12);
        // Past dot 274 (HBlank) the CPU's address applies — the bus hands
        // the PPU the real dot, not the 256-clamped flush position.
        p.scanline_reset();
        p.flush_partial_scanline(11, 256, RenderOptions::default());
        p.beam_dot = 280;
        assert_eq!(p.cgram_access_redirect(), None);
        p.write(register::CGADD, 5);
        p.write(register::CGDATA, 0x78);
        p.write(register::CGDATA, 0x56);
        assert_eq!(p.cgram.color(5), 0x5678);
        // Before dot 22, on line 0, or with the display off: no redirect.
        p.beam_dot = 10;
        assert_eq!(p.cgram_access_redirect(), None);
        p.beam_dot = 100;
        p.current_line = 0;
        assert_eq!(p.cgram_access_redirect(), None);
        p.current_line = 11;
        p.active_display = false;
        assert_eq!(p.cgram_access_redirect(), None);
    }

    #[test]
    fn overscan_frames_render_239_rows() {
        // SETINI bit 2 latched at line 0 (ares `main.cpp:4`): the frame's
        // picture is lines 1..=239, the framebuffer 239 rows; a frame that
        // starts without it is back to 224.
        let mut p = ppu_with_solid_bg1_tile();
        assert_eq!(p.frame_height(), FRAME_H);
        assert_eq!(p.framebuffer().len(), FRAME_W * FRAME_H);
        p.write(register::SETINI, 0x04);
        assert_eq!(p.frame_height(), FRAME_H, "not until the next frame starts");
        p.render_current_scanline(0, RenderOptions::default());
        assert_eq!(p.frame_height(), FRAME_H_MAX);
        assert_eq!(p.framebuffer().len(), FRAME_W * FRAME_H_MAX);
        p.render_current_scanline(239, RenderOptions::default());
        let last = &p.framebuffer()[238 * FRAME_W..];
        assert!(
            last.iter().all(|px| px[0] > 0),
            "row 238 = line 239 is drawn red"
        );
        p.write(register::SETINI, 0x00);
        p.render_current_scanline(0, RenderOptions::default());
        assert_eq!(p.frame_height(), FRAME_H);
        assert_eq!(p.framebuffer().len(), FRAME_W * FRAME_H);
        // Native capture follows.
        p.set_native_capture(true);
        assert_eq!(p.native_framebuffer().len(), FRAME_W * 2 * FRAME_H * 2);
    }

    #[test]
    fn partial_flush_splits_one_scanline_at_dot_x() {
        // Gap G6 Phase 2 — intra-line partial flush. Build a BG1 red
        // line. Render the first 128 dots with COLDATA=0, then turn
        // on CGADSUB+BG1 math + COLDATA blue and finish the line.
        // Result: left half pure red, right half red + COLDATA blue.
        let mut p = ppu_with_solid_bg1_tile();
        // First half — no math.
        p.flush_partial_scanline(10, 128, RenderOptions::default());
        assert_eq!(p.last_flushed_dot, 128);
        // Enable math + add blue.
        p.write(register::CGADSUB, 0x01); // BG1 add, no halve
        p.write(register::COLDATA, 0x9F); // B = max
        // Finish the line.
        p.render_current_scanline(10, RenderOptions::default());
        assert_eq!(p.last_flushed_dot, 0, "scanline_reset clears cursor");
        // Left half (dot 0): no blue. Right half (dot 200): blue.
        // (Line 10 is displayed as framebuffer row 9 — hardware line origin.)
        let row_start = 9 * crate::FRAME_W;
        assert_eq!(
            p.framebuffer()[row_start][2],
            0,
            "left half rendered before COLDATA write should have no blue"
        );
        assert!(
            p.framebuffer()[row_start + 200][2] > 0,
            "right half rendered after COLDATA write should have COLDATA blue"
        );
    }

    #[test]
    fn partial_flush_clamps_end_x_and_is_idempotent() {
        // end_x > FRAME_W is clamped; end_x <= last_flushed_dot is a no-op.
        let mut p = ppu_with_solid_bg1_tile();
        p.flush_partial_scanline(20, 50, RenderOptions::default());
        assert_eq!(p.last_flushed_dot, 50);
        // Same end_x → no-op.
        p.flush_partial_scanline(20, 50, RenderOptions::default());
        assert_eq!(p.last_flushed_dot, 50);
        // Smaller end_x → no-op.
        p.flush_partial_scanline(20, 20, RenderOptions::default());
        assert_eq!(p.last_flushed_dot, 50);
        // end_x > FRAME_W clamps to FRAME_W.
        p.flush_partial_scanline(20, 1000, RenderOptions::default());
        assert_eq!(p.last_flushed_dot, crate::FRAME_W as u16);
    }

    #[test]
    fn per_scanline_picks_up_mid_frame_tm_change() {
        // Render lines 0..100 with TM=BG1 on, then disable BG1, then
        // render 100..224. The persistent framebuffer should show BG1
        // red on the top, backdrop black on the bottom — proving that
        // a TM change between scanlines is honoured.
        let mut p = ppu_with_solid_bg1_tile();
        // Lines 1..=100 land on rows 0..=99 (hardware line origin).
        for y in 0..=100u16 {
            p.render_current_scanline(y, RenderOptions::default());
        }
        p.write(register::TM, 0x00); // BG1 off
        for y in 101..=crate::FRAME_H as u16 {
            p.render_current_scanline(y, RenderOptions::default());
        }
        // Top half: BG1 red (non-black).
        assert_ne!(p.framebuffer()[0], [0, 0, 0], "row 0 should show BG1");
        assert_ne!(
            p.framebuffer()[99 * crate::FRAME_W],
            [0, 0, 0],
            "row 99 (line 100) should still show BG1"
        );
        // Bottom half: backdrop black.
        assert_eq!(
            p.framebuffer()[100 * crate::FRAME_W],
            [0, 0, 0],
            "row 100 (line 101) should be backdrop after TM=0"
        );
        assert_eq!(
            p.framebuffer()[(crate::FRAME_H - 1) * crate::FRAME_W],
            [0, 0, 0],
            "last line should be backdrop"
        );
    }

    #[test]
    fn the_completed_frame_comes_back_when_the_next_one_drew_over_it() {
        // A step that ends past the frame wrap leaves the next frame's
        // first rows over the old frame's last ones; the completed picture
        // is saved before the first of them and can be put back.
        let mut p = ppu_with_solid_bg1_tile();
        let opts = RenderOptions::default();
        p.render_current_scanline(1, opts);
        p.render_current_scanline(2, opts);
        let red = p.framebuffer()[0];
        assert_ne!(red, [0, 0, 0]);
        assert_eq!(p.framebuffer()[crate::FRAME_W], red, "row 1 is red too");

        // The wrap with nothing drawn yet: the buffers hold the picture.
        p.latch_frame_content();
        assert!(!p.present_completed_frame(), "nothing was drawn over");

        // The next frame blanks its first row (forced blank) before anyone
        // looked.
        p.write(register::INIDISP, 0x8F);
        p.render_current_scanline(1, opts);
        assert_eq!(
            p.framebuffer()[0],
            [0, 0, 0],
            "row 0 now belongs to the new frame"
        );
        assert!(p.present_completed_frame(), "the old picture is shown");
        assert_eq!(p.framebuffer()[0], red);
        assert_eq!(p.framebuffer()[crate::FRAME_W], red);

        // Only shown: the new frame's row stays in the live buffer, so the
        // readers go back to it as soon as the beam draws again.
        p.render_current_scanline(2, opts);
        assert_eq!(p.framebuffer()[0], [0, 0, 0], "row 0 of the new frame");
        assert_eq!(p.framebuffer()[crate::FRAME_W], [0, 0, 0], "row 1 too");

        // A later wrap forgets the saved picture: nothing to show.
        p.latch_frame_content();
        assert!(!p.present_completed_frame());
    }

    #[test]
    fn native_capture_duplicates_lores_and_matches_the_displayed_row() {
        // Issue #115: with capture on, a lores scanline lands in the native
        // buffer with each dot duplicated horizontally and the (identical)
        // field pair on rows 2y and 2y+1 — so the native frame is uniformly
        // 512×448 whatever mode each line is in.
        let mut p = ppu_with_solid_bg1_tile();
        p.set_native_capture(true);
        p.render_current_scanline(1, RenderOptions::default());
        let w = crate::FRAME_W * 2;
        assert_eq!(p.native_framebuffer().len(), w * crate::FRAME_H * 2);
        for x in 0..crate::FRAME_W {
            let displayed = p.framebuffer()[x];
            assert_eq!(p.native_framebuffer[x * 2], displayed, "left subpixel");
            assert_eq!(p.native_framebuffer[x * 2 + 1], displayed, "right subpixel");
            assert_eq!(p.native_framebuffer[w + x * 2], displayed, "odd field row");
        }
        // Off again: the buffer is released.
        p.set_native_capture(false);
        assert!(p.native_framebuffer.is_empty());
    }

    #[test]
    fn native_capture_keeps_the_pseudo_hires_pair_unaveraged() {
        // Pseudo-512 (SETINI bit 3): the displayed pixel is the average of
        // the sub and main winners; the native row must keep the pair. With
        // BG1 (red) on main only and the backdrop (black) as the sub winner,
        // the displayed pixel is half-red while the native pair is
        // [black, red] — the exact operands the average collapsed.
        let mut p = ppu_with_solid_bg1_tile();
        p.write(register::SETINI, 0x08);
        p.set_native_capture(true);
        p.render_current_scanline(1, RenderOptions::default());
        let displayed = p.framebuffer()[0];
        let left = p.native_framebuffer[0];
        let right = p.native_framebuffer[1];
        assert_eq!(left, [0, 0, 0], "left subpixel = sub winner (backdrop)");
        assert!(
            right[0] > displayed[0],
            "right subpixel = unhalved main red"
        );
        assert_ne!(left, right, "the pair must survive unaveraged");
    }

    #[test]
    fn native_capture_notes_the_rows_drawn_wide() {
        let mut p = ppu_with_solid_bg1_tile();
        p.set_native_capture(true);
        p.render_current_scanline(1, RenderOptions::default());
        assert!(!p.native_frame_is_wide(), "a lores row is not wide");
        p.write(register::SETINI, 0x08);
        p.render_current_scanline(2, RenderOptions::default());
        assert!(p.native_wide_rows[1] && !p.native_wide_rows[0]);
        assert!(p.native_frame_is_wide());
        p.write(register::SETINI, 0x00);
        p.render_current_scanline(2, RenderOptions::default());
        assert!(
            !p.native_frame_is_wide(),
            "redrawn lores, the row is not wide"
        );
    }

    #[test]
    fn per_scanline_cgwsel_change_splits_color_math() {
        // With BG1 on both main and sub, CGADSUB add-no-halve and
        // COLDATA = max blue: cgwsel bit 1 = 0 adds blue COLDATA;
        // cgwsel bit 1 = 1 uses the sub winner (BG1 red) so blue
        // stays 0. Toggle at line 100 and verify the split.
        let mut p = ppu_with_solid_bg1_tile();
        p.write(register::TS, 0x01); // BG1 on sub too
        p.write(register::CGADSUB, 0x01); // BG1 math add, no halve
        p.write(register::COLDATA, 0x9F); // B = max
        p.write(register::CGWSEL, 0x00); // bit 1 = 0 → operand = COLDATA blue
        for y in 0..100u16 {
            p.render_current_scanline(y, RenderOptions::default());
        }
        p.write(register::CGWSEL, 0x02); // bit 1 = 1 → operand = sub pixel (red)
        for y in 100..crate::FRAME_H as u16 {
            p.render_current_scanline(y, RenderOptions::default());
        }
        // Line 0..99: blue channel non-zero (COLDATA blue added).
        // Line 100..: blue channel zero (operand was red, not blue).
        let top_blue = p.framebuffer()[0][2];
        let bottom_blue = p.framebuffer()[150 * crate::FRAME_W][2];
        assert!(
            top_blue > 0,
            "top half should have COLDATA blue, got {top_blue}"
        );
        assert_eq!(
            bottom_blue, 0,
            "bottom half should have zero blue (sub pixel was red)"
        );
    }

    #[test]
    fn framebuffer_persists_force_blank_lines_as_black() {
        // Render line 50 with display on, then force-blank, then
        // render line 51. Line 50 should be non-black, line 51 black.
        let mut p = ppu_with_solid_bg1_tile();
        p.render_current_scanline(50, RenderOptions::default());
        assert_ne!(
            p.framebuffer()[49 * crate::FRAME_W],
            [0, 0, 0],
            "line 50 (row 49) rendered with display on should be visible"
        );
        p.write(register::INIDISP, 0x80); // force-blank on
        p.render_current_scanline(51, RenderOptions::default());
        assert_eq!(
            p.framebuffer()[50 * crate::FRAME_W],
            [0, 0, 0],
            "line 51 (row 50) rendered during force-blank must be black"
        );
        // Line 50 must still be visible (the force-blank only affects
        // lines rendered after it landed).
        assert_ne!(
            p.framebuffer()[49 * crate::FRAME_W],
            [0, 0, 0],
            "line 50 must persist across the force-blank toggle"
        );
    }

    #[test]
    fn framebuffer_default_is_all_zero_and_render_scanline_writes_into_it() {
        // Powered-on PPU starts with forced blank ($2100 bit 7 = 1)
        // and an all-zero framebuffer.
        let mut p = Ppu::new();
        assert_eq!(p.framebuffer().len(), crate::FRAME_W * crate::FRAME_H);
        assert!(p.framebuffer().iter().all(|px| *px == [0, 0, 0]));

        // Forced-blank scanline render still produces all-zero output,
        // and the framebuffer remains all-zero.
        p.render_current_scanline(1, RenderOptions::default());
        assert!(
            p.framebuffer()[..crate::FRAME_W]
                .iter()
                .all(|px| *px == [0, 0, 0]),
            "force-blanked scanline must write black into the framebuffer"
        );

        // Disable forced blank, max brightness, put a non-zero backdrop
        // colour (CGRAM[0]) so the scanline renders a visible value.
        p.write(register::INIDISP, 0x0F);
        p.cgram.poke(0, 0xFF); // CGRAM[0] = $00FF → BGR555 R = 31
        p.cgram.poke(1, 0x7F);
        p.render_current_scanline(42, RenderOptions::default());
        // Line 42 lands on row 41 (hardware line origin); earlier rows are
        // still black (forced-blank render written above) / never touched.
        let off = 41 * crate::FRAME_W;
        let pixel = p.framebuffer()[off];
        assert_ne!(pixel, [0, 0, 0], "scanline 42 should now be non-zero");
        // Out-of-range line is a no-op (doesn't panic) — line FRAME_H+1
        // would target row FRAME_H, one past the last framebuffer row.
        p.render_current_scanline(crate::FRAME_H as u16 + 1, RenderOptions::default());
    }

    #[test]
    fn mosaic_blocks_start_on_line_1() {
        // ares `Mosaic::scanline` / Mesen2 `_mosaicScanlineCounter`: the
        // counter is reloaded on line 1, so with size 4 the blocks are
        // lines 1-4, 5-8, ... — not 0-3, 4-7.
        let mut p = Ppu::new();
        p.write(register::MOSAIC, 0x31); // BG1, size 4
        let offsets: Vec<i32> = (1..=9u16)
            .map(|v| {
                p.mosaic_scanline(v);
                p.mosaic_voffset(v)
            })
            .collect();
        assert_eq!(offsets, [0, 1, 2, 3, 0, 1, 2, 3, 0]);
        // A line the counter was not stepped for (whole-frame re-render)
        // gets the same grid.
        let fallback: Vec<i32> = (0..=9u16).map(|y| p.mosaic_voffset(y + 20)).collect();
        assert_eq!(fallback, [3, 0, 1, 2, 3, 0, 1, 2, 3, 0]);
        assert_eq!(p.mosaic_voffset(0), 0);
    }

    #[test]
    fn mosaic_counter_reloads_when_mosaic_is_switched_on() {
        // `$2106` going from all-off to on reloads the counter (ares
        // `io.cpp`, Mesen2 `SnesPpu.cpp` — the FF6 case): the block grid
        // restarts on the NEXT line, and the line of the write itself reads
        // one line down (`size - (size + 1)` = -1).
        let mut p = Ppu::new();
        for v in 1..=6u16 {
            p.mosaic_scanline(v);
        }
        assert_eq!(p.mosaic_vcounter, 0, "mosaic off: the counter stays 0");
        p.write(register::MOSAIC, 0x31); // switched on during line 6
        assert_eq!(p.mosaic_voffset(6), -1);
        let offsets: Vec<i32> = (7..=11u16)
            .map(|v| {
                p.mosaic_scanline(v);
                p.mosaic_voffset(v)
            })
            .collect();
        assert_eq!(offsets, [0, 1, 2, 3, 0], "blocks restart on line 7");
        // Changing the size while already on does not reload.
        let before = p.mosaic_vcounter;
        p.write(register::MOSAIC, 0x71);
        assert_eq!(p.mosaic_vcounter, before);
    }
}
