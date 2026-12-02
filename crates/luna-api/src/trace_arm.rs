//! Traces switched on at an instruction count — the one definition of a
//! "start the trace at instruction N", whatever drives the machine there.
//!
//! The CLI used to step to N itself and then enable the trace, after the
//! scripted-input replay: with `--input`, everything before the last press
//! was missing from the trace, and a start inside the replay was pushed to
//! its end. An armed trace is switched on by the run loop, so every way of
//! running (a script replay, a watching run, a plain step) honours it.

use luna_core::Snes;

use crate::{ApiError, Emulator, MemTraceFilter};

/// A trace [`Emulator::arm_trace_at`] switches on.
#[derive(Debug, Clone)]
pub enum TraceArm {
    /// [`Emulator::enable_cpu_trace`].
    Cpu {
        /// Event cap.
        max_events: usize,
    },
    /// [`Emulator::enable_mem_trace_filtered`].
    Mem {
        /// Event cap.
        max_events: usize,
        /// Which accesses are kept.
        filter: MemTraceFilter,
    },
    /// [`Emulator::enable_dma_trace`].
    Dma {
        /// Event cap.
        max_events: usize,
    },
    /// [`Emulator::enable_superfx_trace`].
    SuperFx {
        /// Event cap.
        max_events: usize,
    },
}

impl TraceArm {
    fn enable(self, snes: &mut Snes) {
        match self {
            Self::Cpu { max_events } => snes.enable_cpu_trace(max_events),
            Self::Mem { max_events, filter } => snes.enable_mem_trace_filtered(max_events, filter),
            Self::Dma { max_events } => snes.dma.enable_dma_trace(max_events),
            Self::SuperFx { max_events } => snes.enable_superfx_trace(max_events),
        }
    }
}

/// The traces still waiting for their instruction, earliest first.
#[derive(Debug)]
pub(crate) struct ArmedTraces(Vec<(u64, TraceArm)>);

impl ArmedTraces {
    pub(crate) const fn new() -> Self {
        Self(Vec::new())
    }

    /// The instruction count the next trace waits for (`u64::MAX`: none).
    pub(crate) fn next_at(&self) -> u64 {
        self.0.first().map_or(u64::MAX, |&(at, _)| at)
    }

    /// Switch on every trace due at or before instruction `now`.
    pub(crate) fn fire(&mut self, now: u64, snes: &mut Snes) {
        let due = self.0.iter().take_while(|&&(at, _)| at <= now).count();
        for (_, arm) in self.0.drain(..due) {
            arm.enable(snes);
        }
    }

    fn push(&mut self, at: u64, arm: TraceArm) {
        let i = self.0.partition_point(|&(other, _)| other <= at);
        self.0.insert(i, (at, arm));
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

impl Emulator {
    /// Switch a trace on when [`Self::instructions_executed`] reaches
    /// `instruction`, before that instruction runs: at once if it already
    /// has. A run that never gets there records nothing. A ROM load or a
    /// reset, which restart the count, drop the traces still waiting.
    pub fn arm_trace_at(&mut self, instruction: u64, arm: TraceArm) -> Result<(), ApiError> {
        let snes = self.snes.as_mut().ok_or(ApiError::NoRom)?;
        if instruction <= self.instructions_executed {
            arm.enable(snes);
        } else {
            self.armed_traces.push(instruction, arm);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 32 KB `LoROM` that spins on `BRA -2`.
    fn spinning() -> Emulator {
        let mut rom = vec![0u8; 0x8000];
        rom[..2].copy_from_slice(&[0x80, 0xFE]);
        rom[0x7FFC..0x7FFE].copy_from_slice(&[0x00, 0x80]);
        rom[0x7FC0..0x7FD5].copy_from_slice(b"LUNA TRACE ARM       ");
        rom[0x7FD5] = 0x20;
        rom[0x7FD7] = 0x05;
        let sum: u32 = rom
            .iter()
            .enumerate()
            .filter(|(i, _)| !(0x7FDC..=0x7FDF).contains(i))
            .map(|(_, b)| u32::from(*b))
            .sum();
        let checksum = (sum & 0xFFFF) as u16;
        rom[0x7FDC..0x7FDE].copy_from_slice(&(!checksum).to_le_bytes());
        rom[0x7FDE..0x7FE0].copy_from_slice(&checksum.to_le_bytes());
        let mut em = Emulator::new();
        em.load_rom_bytes(rom).unwrap();
        em
    }

    fn cpu_rows(em: &mut Emulator) -> usize {
        em.take_cpu_trace_log().unwrap().len()
    }

    #[test]
    fn an_armed_trace_starts_on_its_instruction_across_runs() {
        let mut em = spinning();
        em.arm_trace_at(100, TraceArm::Cpu { max_events: 1000 })
            .unwrap();
        em.step(60).unwrap();
        em.step(40).unwrap();
        assert_eq!(cpu_rows(&mut em), 0, "instruction 100 has not run");
        em.step(25).unwrap();
        assert_eq!(cpu_rows(&mut em), 25);
    }

    #[test]
    fn an_instruction_already_passed_arms_at_once() {
        let mut em = spinning();
        em.step(50).unwrap();
        em.arm_trace_at(10, TraceArm::Cpu { max_events: 1000 })
            .unwrap();
        em.step(5).unwrap();
        assert_eq!(cpu_rows(&mut em), 5);
    }

    #[test]
    fn a_reset_drops_the_traces_still_waiting() {
        let mut em = spinning();
        em.arm_trace_at(10, TraceArm::Cpu { max_events: 1000 })
            .unwrap();
        em.reset().unwrap();
        em.step(50).unwrap();
        assert_eq!(cpu_rows(&mut em), 0);
    }
}
