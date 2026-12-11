//! The arrivals sidecar of a state saved by `luna ticks --save-state-at`.
//!
//! A machine state does not say how many times each routine was entered
//! since power-on, and a record depends on that count: a poke "on the 40th
//! arrival", an `until` on its 3rd, an input numbered by the arrivals on a
//! routine, a `start`. The save writes the counts beside the state
//! (`FILE.arrivals`, JSON) at the same instant, and a resume reads them, so
//! the resumed record is the tail of the record of the whole run.
//!
//! Counts are raw (every arrival on the routine since the run began, `if`
//! or not) and include the arrival the state was saved on: the state stands
//! on that arrival's first instruction, and a resume replays it without
//! counting it twice.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The `format` this build writes and reads.
pub const ARRIVALS_FORMAT: u32 = 1;

/// The sidecar of a state saved at a tick: what the run had counted when
/// the state was written.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TickArrivals {
    /// Must be [`ARRIVALS_FORMAT`].
    pub format: u32,
    /// The tick the state was saved at (the `N` of `--save-state-at`).
    pub tick: u64,
    /// The address (hex) the state stands on: the arrival that was saved.
    pub at: String,
    /// Raw arrivals since the run began, by address (hex), of every routine
    /// the saving spec names: the tick routine, an `on` poke's, the input's
    /// clock, `start` and `until`. The saved arrival is counted.
    pub arrivals: BTreeMap<String, u64>,
    /// The `start` the saving spec had: its matches and whether it opened.
    #[serde(default)]
    pub start: Option<ArrivalsStart>,
    /// The `until` the saving spec had: its matches.
    #[serde(default)]
    pub until: Option<ArrivalsUntil>,
    /// The last mask written to each driven port (1 to 5) before the saved
    /// line, or `null` when none was.
    #[serde(default)]
    pub pads: BTreeMap<String, Option<u16>>,
    /// The `on` pokes already written when the state was saved, each as
    /// `pc:hit:address:bytes` (see [`poke_key`]): a resume whose spec has a
    /// poke whose arrival is behind the state must find it here, or the
    /// poke was never written in this history.
    #[serde(default)]
    pub pokes: Vec<String>,
    /// The fragments of the spec that give the counts their meaning, as
    /// text: `tick`, `start`, `until` (routine and `if`), `input.at`. A
    /// resume must say the same about each fragment it uses.
    pub fingerprint: BTreeMap<String, String>,
}

/// How far `start` had got.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArrivalsStart {
    /// The routine (hex).
    pub pc: String,
    /// Arrivals where its `if` held.
    pub matches: u64,
    /// Whether the record had started.
    pub started: bool,
}

/// How far `until` had got.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArrivalsUntil {
    /// The routine (hex).
    pub pc: String,
    /// Arrivals where its `if` held.
    pub matches: u64,
}

/// The sidecar of the state at `state`: its name with `.arrivals` added.
#[must_use]
pub fn arrivals_path(state: &Path) -> PathBuf {
    let mut name = state.as_os_str().to_owned();
    name.push(".arrivals");
    PathBuf::from(name)
}

/// How the sidecar names an `on` poke.
pub(crate) fn poke_key(pc: u32, hit: u64, addr: u32, bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut s = format!("{}:{hit}:{addr:06X}:", pc_key(pc));
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// An address as the sidecar spells it.
pub(crate) fn pc_key(pc: u32) -> String {
    format!("{pc:06X}")
}

impl TickArrivals {
    /// Read and check a sidecar.
    pub fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("arrivals file {}: {e}", path.display()))?;
        let side: Self = serde_json::from_str(&text)
            .map_err(|e| format!("arrivals file {}: {e}", path.display()))?;
        if side.format != ARRIVALS_FORMAT {
            return Err(format!(
                "arrivals file {}: format {} (this luna reads format {ARRIVALS_FORMAT})",
                path.display(),
                side.format
            ));
        }
        Ok(side)
    }

    /// Write the sidecar (pretty JSON, keys sorted).
    pub fn write(&self, path: &Path) -> Result<(), String> {
        let mut text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        text.push('\n');
        std::fs::write(path, text).map_err(|e| format!("arrivals file {}: {e}", path.display()))
    }

    /// The raw count on `pc`, if the saving spec counted it.
    pub(crate) fn count(&self, pc: u32) -> Option<u64> {
        self.arrivals.get(&pc_key(pc)).copied()
    }

    /// Refuse a resume the sidecar cannot serve, by naming what is missing
    /// or different. `watch` is every routine the resume counts, with its
    /// role; `fragments` the spec fragments it uses; `ports` the driven
    /// ports.
    pub(crate) fn check_resume(
        &self,
        first_tick: u64,
        tick_pc: u32,
        watch: &[(u32, String)],
        fragments: &BTreeMap<String, String>,
        ports: &[u8],
    ) -> Result<(), String> {
        if self.tick != first_tick {
            return Err(format!(
                "the arrivals file is of tick {}, the state is resumed as tick {first_tick} \
                 (`--first-tick`)",
                self.tick
            ));
        }
        if self.at != pc_key(tick_pc) {
            return Err(format!(
                "the state was saved on the arrival at ${} (the end of the record by `until`), \
                 not on the tick routine: it cannot be resumed as a tick",
                self.at
            ));
        }
        for (key, mine) in fragments {
            match self.fingerprint.get(key) {
                Some(saved) if saved == mine => {}
                Some(saved) => {
                    return Err(format!(
                        "{key}: the resume spec says `{mine}`, the state was saved with `{saved}`; \
                         its arrival counts would not mean the same"
                    ));
                }
                None => {
                    return Err(format!(
                        "{key} (`{mine}`): the spec that saved the state had none, so it counted \
                         nothing for it; save the state again with it in the spec"
                    ));
                }
            }
        }
        for (pc, role) in watch {
            if self.count(*pc).is_none() {
                return Err(format!(
                    "{role}: the arrivals file has no count for it (the spec that saved the \
                     state did not name that routine); save the state again with it in the spec"
                ));
            }
        }
        for port in ports {
            if !self.pads.contains_key(&port.to_string()) {
                return Err(format!(
                    "input on port {port}: the arrivals file has no mask for it (the spec that \
                     saved the state did not drive that port); save the state again with it in \
                     the spec"
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> TickArrivals {
        TickArrivals {
            format: ARRIVALS_FORMAT,
            tick: 5,
            at: pc_key(0x8020),
            arrivals: BTreeMap::from([(pc_key(0x8020), 12), (pc_key(0x8023), 40)]),
            start: Some(ArrivalsStart {
                pc: pc_key(0x8023),
                matches: 3,
                started: true,
            }),
            until: None,
            pads: BTreeMap::from([("1".to_string(), Some(0x1000)), ("2".to_string(), None)]),
            pokes: vec![poke_key(0x8023, 7, 0x007E_0020, &[0xAA])],
            fingerprint: BTreeMap::from([("tick".to_string(), "pc=008020;if=".to_string())]),
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("luna-arrivals-{name}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_poke_is_named_by_its_routine_hit_address_and_bytes() {
        assert_eq!(
            poke_key(0x8023, 7, 0x007E_0020, &[0xAA, 0x01]),
            "008023:7:7E0020:aa01"
        );
    }

    #[test]
    fn the_sidecar_name_is_the_state_name_and_arrivals() {
        assert_eq!(
            arrivals_path(Path::new("/x/t5.luna")),
            Path::new("/x/t5.luna.arrivals")
        );
    }

    #[test]
    fn a_sidecar_round_trips_and_refuses_what_it_does_not_know() {
        let d = dir("roundtrip");
        let path = d.join("s.arrivals");
        let side = sample();
        side.write(&path).unwrap();
        assert_eq!(TickArrivals::read(&path).unwrap(), side);

        // A key this luna does not know is refused, not ignored.
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            &path,
            text.replacen("\"tick\": 5,", "\"tick\": 5, \"extra\": 1,", 1),
        )
        .unwrap();
        assert!(TickArrivals::read(&path).unwrap_err().contains("extra"));
        // Another format, a missing file, junk.
        let mut other = sample();
        other.format = 2;
        other.write(&path).unwrap();
        assert!(TickArrivals::read(&path).unwrap_err().contains("format 2"));
        assert!(TickArrivals::read(&d.join("none")).is_err());
        std::fs::write(&path, "{").unwrap();
        assert!(TickArrivals::read(&path).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_resume_is_refused_by_naming_what_differs() {
        let side = sample();
        let frag = |t: &str| BTreeMap::from([("tick".to_string(), t.to_string())]);
        let ok_watch = [(0x8020, "tick `tick`".to_string())];
        side.check_resume(5, 0x8020, &ok_watch, &frag("pc=008020;if="), &[1, 2])
            .unwrap();

        let e = side
            .check_resume(4, 0x8020, &ok_watch, &frag("pc=008020;if="), &[])
            .unwrap_err();
        assert!(e.contains("tick 5"), "{e}");
        let e = side
            .check_resume(5, 0x8020, &ok_watch, &frag("pc=008020;if=[a] == 1"), &[])
            .unwrap_err();
        assert!(e.contains("tick:") && e.contains("pc=008020;if="), "{e}");
        let mut fr = frag("pc=008020;if=");
        fr.insert("until".to_string(), "pc=008026;if=".to_string());
        let e = side
            .check_resume(5, 0x8020, &ok_watch, &fr, &[])
            .unwrap_err();
        assert!(e.starts_with("until"), "{e}");
        let watch = [(0x8026, "poke on `routine_b`".to_string())];
        let e = side
            .check_resume(5, 0x8020, &watch, &frag("pc=008020;if="), &[])
            .unwrap_err();
        assert!(e.contains("poke on `routine_b`"), "{e}");
        let e = side
            .check_resume(5, 0x8020, &ok_watch, &frag("pc=008020;if="), &[3])
            .unwrap_err();
        assert!(e.contains("port 3"), "{e}");
        let e = side
            .check_resume(5, 0x8023, &ok_watch, &frag("pc=008020;if="), &[])
            .unwrap_err();
        assert!(e.contains("until"), "{e}");
    }
}
