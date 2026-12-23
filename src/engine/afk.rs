//! Who is AFK in a match. Time without a real action adds up, waiting to respawn included, so being
//! killed over and over does not hide an idle player; reaching the limit marks the match for
//! `conduct`, whatever the player does afterwards. A dead tank cannot act, so the warning and the
//! mark only come while it is alive, with at least `CHANCE_MS` of life in between.

use std::collections::HashMap;

const WARN_MS: i64 = 60_000;
const LIMIT_MS: i64 = 90_000;
const CHANCE_MS: i64 = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tank {
    Alive,
    Respawning,
    /// Out for the rest of the round: the player can only watch.
    Out,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AfkEvent {
    Warn { remaining_ms: i64 },
    Marked,
    /// The player acted again after a warning.
    Back,
}

#[derive(Default)]
struct Idle {
    ms: i64,
    told: bool,
    /// Time alive since the warning.
    chance: i64,
    afk: bool,
    /// Last shot / aim of each kind: a stuck key or auto fire repeats it exactly.
    last: HashMap<u16, Vec<u8>>,
}

pub struct AfkWatch {
    warn_ms: i64,
    limit_ms: i64,
    players: HashMap<u64, Idle>,
}

impl Default for AfkWatch {
    fn default() -> Self {
        // Local testing only: BANGBANG_AFK_MS=9000 warns after 6 s and marks after 9 s.
        let limit = std::env::var("BANGBANG_AFK_MS").ok().and_then(|v| v.parse::<i64>().ok());
        let (warn_ms, limit_ms) = limit.map_or((WARN_MS, LIMIT_MS), |ms| (ms * 2 / 3, ms));
        Self { warn_ms, limit_ms, players: HashMap::new() }
    }
}

impl Tank {
    pub fn of(a: &super::arena::Actor) -> Self {
        if a.alive() {
            Tank::Alive
        } else if a.respawn_at != 0 {
            Tank::Respawning
        } else {
            Tank::Out
        }
    }
}

impl AfkWatch {
    /// Start counting for a player who should be in the battle; coming (back) in starts afresh.
    pub fn watch(&mut self, profile: u64) {
        let idle = self.players.entry(profile).or_default();
        idle.ms = 0;
        idle.told = false;
    }

    pub fn input(&mut self, profile: u64, mid: u16, payload: &[u8]) -> Option<AfkEvent> {
        let idle = self.players.get_mut(&profile)?;
        if mid != 501 && idle.last.insert(mid, payload.to_vec()).as_deref() == Some(payload) {
            return None;
        }
        idle.ms = 0;
        std::mem::take(&mut idle.told).then_some(AfkEvent::Back)
    }

    pub fn tick(&mut self, elapsed_ms: i64, tank: impl Fn(u64) -> Tank) -> Vec<(u64, AfkEvent)> {
        let mut events = Vec::new();
        for (&profile, idle) in &mut self.players {
            let state = tank(profile);
            if idle.afk || state == Tank::Out {
                continue;
            }
            idle.ms += elapsed_ms;
            if state == Tank::Respawning {
                continue;
            }
            let chance_ms = CHANCE_MS.min(self.limit_ms - self.warn_ms);
            if !idle.told {
                if idle.ms >= self.warn_ms {
                    idle.told = true;
                    idle.chance = 0;
                    let remaining_ms = (self.limit_ms - idle.ms).max(chance_ms);
                    events.push((profile, AfkEvent::Warn { remaining_ms }));
                }
                continue;
            }
            idle.chance += elapsed_ms;
            if idle.ms >= self.limit_ms && idle.chance >= chance_ms {
                idle.afk = true;
                events.push((profile, AfkEvent::Marked));
            }
        }
        events
    }

    /// Stop counting; `Some(afk)` once per watched player.
    pub fn close(&mut self, profile: u64) -> Option<bool> {
        self.players.remove(&profile).map(|idle| idle.afk)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_then_marks_and_ignores_repeated_shots_and_lost_rounds() {
        let only_1 = |p| if p == 1 { Tank::Alive } else { Tank::Out };
        let mut w = AfkWatch { warn_ms: 60_000, limit_ms: 90_000, players: HashMap::new() };
        w.watch(1);
        w.watch(2);
        assert!(w.tick(59_000, |_| Tank::Alive).is_empty());
        assert_eq!(w.input(2, 501, &[1]), None);
        assert_eq!(w.tick(1_000, |_| Tank::Alive), [(1, AfkEvent::Warn { remaining_ms: 30_000 })]);
        assert_eq!(w.input(1, 503, &[7]), Some(AfkEvent::Back));
        assert_eq!(w.input(1, 501, &[1]), None);

        // The same shot over and over is a stuck key, not a player.
        for _ in 0..59 {
            assert_eq!(w.input(1, 503, &[7]), None);
            assert!(w.tick(1_000, only_1).is_empty());
        }
        assert_eq!(w.tick(1_000, only_1).len(), 1);
        assert!(w.tick(500_000, |_| Tank::Out).is_empty(), "a lost round does not count");
        assert_eq!(w.tick(30_000, only_1), [(1, AfkEvent::Marked)]);
        w.watch(1);
        assert!(w.tick(200_000, only_1).is_empty(), "marked once");
        assert_eq!((w.close(1), w.close(1), w.close(2)), (Some(true), None, Some(false)));
    }

    #[test]
    fn an_idle_player_killed_again_and_again_is_marked() {
        let mut w = AfkWatch { warn_ms: 60_000, limit_ms: 90_000, players: HashMap::new() };
        // Lives of 2 s, 8 s waiting to respawn. `acts`: moves once in every life.
        let mut run = |acts: bool| {
            w.watch(1);
            let mut events = Vec::new();
            for second in 0..150 {
                let alive = second % 10 < 2;
                if acts && second % 10 == 1 {
                    assert_eq!(w.input(1, 501, &[1]), None);
                }
                let tank = |_| if alive { Tank::Alive } else { Tank::Respawning };
                for (_, event) in w.tick(1_000, tank) {
                    assert!(alive, "a dead player cannot answer a warning");
                    events.push((second, event));
                }
            }
            events
        };
        assert!(run(true).is_empty(), "someone who plays is never warned");
        assert_eq!(
            run(false),
            [(60, AfkEvent::Warn { remaining_ms: 29_000 }), (90, AfkEvent::Marked)]
        );
    }

    #[test]
    fn a_long_respawn_never_marks_without_a_chance_to_act() {
        let mut w = AfkWatch { warn_ms: 60_000, limit_ms: 90_000, players: HashMap::new() };
        w.watch(1);
        assert!(w.tick(59_000, |_| Tank::Alive).is_empty());
        assert!(w.tick(40_000, |_| Tank::Respawning).is_empty());
        let warn = [(1, AfkEvent::Warn { remaining_ms: 5_000 })];
        assert_eq!(w.tick(1_000, |_| Tank::Alive), warn);
        assert!(w.tick(4_000, |_| Tank::Alive).is_empty());
        assert_eq!(w.input(1, 501, &[1]), Some(AfkEvent::Back));
        assert!(w.tick(59_000, |_| Tank::Alive).is_empty(), "acting starts afresh");
    }
}
