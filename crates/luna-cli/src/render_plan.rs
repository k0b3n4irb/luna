//! Which frames of a run have their picture composed: the plan shared by
//! `luna test` (its manifest) and `luna state` (its outputs).

/// Which frames of a run have their picture composed.
///
/// A manifest reads the picture at a few frames only (a checkpoint's
/// `fbhash`, the final `asserts.fbhash`, the report's `fbhash`, the
/// `screenshot`): composing it on the others is over half the work of a
/// run and nothing the program can see changes (`Emulator::set_rendering`).
/// Shared by `luna test` and `luna state`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RenderPlan {
    /// Leave the rendering switch where the manifest put it: composed on
    /// every frame, or on none with `render = false`.
    AsIs,
    /// Compose the frames that END at these frame counts (the frame played
    /// from `F - 1` to `F` is the picture read at `F`), nothing else, and
    /// everything from the last of them on.
    Frames(std::collections::BTreeSet<u64>),
}

impl RenderPlan {
    /// Whether the frame that begins at frame count `count` is composed.
    /// Only ever applied at a frame boundary, never mid-frame.
    pub(crate) fn render_next(&self, count: u64) -> bool {
        match self {
            Self::AsIs => true,
            Self::Frames(set) => {
                set.contains(&(count + 1)) || set.last().is_none_or(|&last| count >= last)
            }
        }
    }

    /// Put the emulator's switch where the frame about to begin needs it.
    /// Call at a frame boundary only; `AsIs` touches nothing.
    pub(crate) fn sync(&self, em: &mut luna_api::Emulator) {
        if matches!(self, Self::Frames(_)) {
            let _ = em.set_rendering(self.render_next(em.frame_count().unwrap_or(0)));
        }
    }

    /// Switch the picture back on once the run is over, so the state it
    /// reports (`ppu.rendering`) is the one an unplanned run reports.
    pub(crate) fn finish(&self, em: &mut luna_api::Emulator) {
        if matches!(self, Self::Frames(_)) {
            let _ = em.set_rendering(true);
        }
    }

    /// The legs a run to `target` from boundary `cur` is cut into: the
    /// next frame to stop at, and whether to compose the frames up to it.
    pub(crate) fn leg(&self, cur: u64, target: u64) -> Option<(u64, bool)> {
        match self {
            Self::AsIs => None,
            Self::Frames(_) if self.render_next(cur) => Some(((cur + 1).min(target), true)),
            Self::Frames(set) => {
                // Off until the frame before the next one that is read.
                let next = set.range(cur + 2..).next().map_or(target, |&n| n - 1);
                Some((next.min(target), false))
            }
        }
    }
}

/// The frames whose picture a `luna state` run reads, or `AsIs` when that
/// cannot be told in advance. `until_frame` is the frame the run ends on
/// (its last picture is read by `--screenshot`, `--layer-shots` and
/// `--print-fbhash`); `ranges` are the `--screenshot-frames` ranges
/// `(first, last, step)`. `AsIs` (compose everywhere) when the run is not
/// bounded in frames (`-n` steps), ends before any frame, watches a
/// routine whose arrival frame is found by the run (`--until-pc`,
/// `--input-at`, `--then-frames`), or the caller asked for every picture
/// (`--render-all`) or none (`--no-render`). When in doubt, compose.
pub(crate) fn state_plan(
    until_frame: Option<u64>,
    unknown_frame: bool,
    keep_as_is: bool,
    ranges: &[(u64, u64, u64)],
) -> RenderPlan {
    let Some(last) = until_frame.filter(|&f| f > 0 && !unknown_frame && !keep_as_is) else {
        return RenderPlan::AsIs;
    };
    let mut set = std::collections::BTreeSet::new();
    set.insert(last);
    for &(first, end, step) in ranges {
        set.extend(
            (first..=end)
                .step_by(step.max(1) as usize)
                .filter(|&f| f <= last),
        );
    }
    RenderPlan::Frames(set)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(of: &[u64]) -> RenderPlan {
        RenderPlan::Frames(of.iter().copied().collect())
    }

    #[test]
    fn a_state_run_reads_its_last_frame_and_the_listed_ones() {
        assert_eq!(state_plan(Some(120), false, false, &[]), frames(&[120]));
        assert_eq!(state_plan(Some(1), false, false, &[]), frames(&[1]));
        assert_eq!(
            state_plan(Some(70), false, false, &[(60, 64, 1)]),
            frames(&[60, 61, 62, 63, 64, 70])
        );
        assert_eq!(
            state_plan(Some(70), false, false, &[(10, 16, 3), (70, 70, 1)]),
            frames(&[10, 13, 16, 70])
        );
        // A range past the end is not read (the command refuses it earlier).
        assert_eq!(
            state_plan(Some(5), false, false, &[(4, 9, 1)]),
            frames(&[4, 5])
        );
    }

    #[test]
    fn a_state_run_composes_everywhere_when_in_doubt() {
        // Bounded in instructions, or no frame at all.
        assert_eq!(state_plan(None, false, false, &[]), RenderPlan::AsIs);
        assert_eq!(state_plan(Some(0), false, false, &[]), RenderPlan::AsIs);
        // The frame of an arrival is found by the run.
        assert_eq!(state_plan(Some(50), true, false, &[]), RenderPlan::AsIs);
        // `--render-all` / `--no-render`.
        assert_eq!(state_plan(Some(50), false, true, &[]), RenderPlan::AsIs);
    }

    #[test]
    fn the_switch_follows_the_frame_that_begins() {
        let plan = state_plan(Some(10), false, false, &[(4, 5, 1)]);
        // Off up to the frame before 4, on for 4 and 5, off again, on for
        // the 10th and for anything after it.
        let on: Vec<u64> = (0..12).filter(|&c| plan.render_next(c)).collect();
        assert_eq!(on, vec![3, 4, 9, 10, 11]);
    }
}
