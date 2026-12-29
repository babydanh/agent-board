//! Whether this computer has room for one more program. A full one is slower for the user and for
//! those at work, and their tests run out of time.

/// Percent of the processors in use from which it is full, and to which it must fall again.
const FULL: u32 = 90;
const EASY: u32 = 75;
/// How long it must last, so that a short peak or gap changes nothing.
const FULL_MS: i64 = 10_000;
const EASY_MS: i64 = 5_000;
/// Nobody waits longer than this only because it is full: one more may start then.
const LONGEST_MS: i64 = 180_000;

/// Between two starts without a limit by number: long enough to see what the one before does.
pub const START_GAP_MS: i64 = FULL_MS + 2_000;

/// What was measured so far.
#[derive(Debug, Default)]
pub struct Load {
    /// Idle and whole time of the processors when last looked at.
    last: Option<(u64, u64)>,
    /// Since when it is on the other side of the line.
    turning: Option<i64>,
    /// Since when nothing starts.
    held: Option<i64>,
}

impl Load {
    /// Looks at the counters: `idle` of `whole` so far. `true` while no more programs may start.
    pub fn look(&mut self, (idle, whole): (u64, u64), now: i64) -> bool {
        let Some((idle_before, whole_before)) = self.last.replace((idle, whole)) else {
            return false;
        };
        let whole = whole.saturating_sub(whole_before);
        let idle = idle.saturating_sub(idle_before).min(whole);
        if let Some(used) = ((whole - idle) * 100).checked_div(whole) {
            self.weigh(u32::try_from(used).unwrap_or(100), now);
        }
        self.held.is_some()
    }

    fn weigh(&mut self, used: u32, now: i64) {
        let (turns, lasts) = match self.held {
            None => (used >= FULL, FULL_MS),
            Some(since) if now - since >= LONGEST_MS => (true, 0),
            Some(_) => (used <= EASY, EASY_MS),
        };
        if !turns {
            self.turning = None;
            return;
        }
        if now - *self.turning.get_or_insert(now) >= lasts {
            self.turning = None;
            self.held = self.held.is_none().then_some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seconds of this much use, one look each: at which of them nothing may start.
    fn held(load: &mut Load, at: &mut (i64, u64, u64), used: u64, seconds: i64) -> Vec<bool> {
        let looks = (0..seconds).map(|_| {
            *at = (at.0 + 1_000, at.1 + 100 - used, at.2 + 100);
            load.look((at.1, at.2), at.0)
        });
        looks.collect()
    }

    /// TC-LOAD-01
    #[test]
    fn a_full_machine_holds_back_until_it_is_easy_again() {
        let (mut load, mut at) = (Load::default(), (0, 0, 0));
        assert!(
            !held(&mut load, &mut at, 100, 8).contains(&true),
            "a short peak"
        );
        assert!(!held(&mut load, &mut at, 50, 2).contains(&true));
        assert_eq!(held(&mut load, &mut at, 95, 12).last(), Some(&true));
        assert!(
            !held(&mut load, &mut at, 80, 20).contains(&false),
            "between the lines"
        );
        assert_eq!(held(&mut load, &mut at, 40, 7).last(), Some(&false));
    }

    /// TC-LOAD-02
    #[test]
    fn nobody_is_held_back_for_ever() {
        let (mut load, mut at) = (Load::default(), (0, 0, 0));
        let looks = held(&mut load, &mut at, 100, 200);
        let first = looks.iter().position(|held| *held).unwrap();
        let open = looks[first..].iter().position(|held| !held).unwrap();
        assert!((175..=185).contains(&open), "{open}");
    }
}
