use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const MAX_TICK_SAMPLES: usize = 2048;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TelemetrySnapshot {
    pub active_connections: usize,
    pub total_connections: u64,
    pub messages_in: u64,
    pub messages_out: u64,
    pub active_rooms: usize,
    pub active_battles: usize,
    pub expired_rooms_reaped: u64,
    pub total_ticks: u64,
    pub tick_overruns: u64,
    pub tick_min_us: u64,
    pub tick_avg_us: f64,
    pub tick_p50_us: u64,
    pub tick_p95_us: u64,
    pub tick_p99_us: u64,
    pub tick_max_us: u64,
}

#[derive(Debug)]
struct TickStats {
    samples_us: VecDeque<u64>,
    total_ticks: u64,
    tick_overruns: u64,
    sum_us: u128,
    min_us: u64,
    max_us: u64,
}

impl Default for TickStats {
    fn default() -> Self {
        Self {
            samples_us: VecDeque::with_capacity(MAX_TICK_SAMPLES),
            total_ticks: 0,
            tick_overruns: 0,
            sum_us: 0,
            min_us: u64::MAX,
            max_us: 0,
        }
    }
}

#[derive(Debug, Default)]
pub struct Telemetry {
    active_connections: AtomicUsize,
    total_connections: AtomicU64,
    messages_in: AtomicU64,
    messages_out: AtomicU64,
    active_rooms: AtomicUsize,
    active_battles: AtomicUsize,
    expired_rooms_reaped: AtomicU64,
    tick_stats: Mutex<TickStats>,
}

impl Telemetry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn on_connection_open(&self) {
        self.active_connections.fetch_add(1, Ordering::Relaxed);
        self.total_connections.fetch_add(1, Ordering::Relaxed);
    }

    pub fn on_connection_close(&self) {
        self.active_connections.fetch_sub(1, Ordering::Relaxed);
    }

    pub fn inc_messages_in(&self) {
        self.messages_in.fetch_add(1, Ordering::Relaxed);
    }

    pub fn inc_messages_out(&self) {
        self.messages_out.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_active_rooms(&self, count: usize) {
        self.active_rooms.store(count, Ordering::Relaxed);
    }

    pub fn inc_active_battles(&self) {
        self.active_battles.fetch_add(1, Ordering::Relaxed);
    }

    pub fn dec_active_battles(&self) {
        self.active_battles.fetch_sub(1, Ordering::Relaxed);
    }

    pub fn add_expired_rooms_reaped(&self, count: u64) {
        if count > 0 {
            self.expired_rooms_reaped
                .fetch_add(count, Ordering::Relaxed);
        }
    }

    pub fn record_tick(&self, elapsed: Duration, budget: Duration) {
        let elapsed_us = elapsed.as_micros().min(u64::MAX as u128) as u64;
        let overrun = elapsed > budget;

        let mut stats = self.tick_stats.lock().expect("telemetry mutex poisoned");
        stats.total_ticks += 1;
        if overrun {
            stats.tick_overruns += 1;
        }
        stats.sum_us += elapsed_us as u128;
        if elapsed_us < stats.min_us {
            stats.min_us = elapsed_us;
        }
        if elapsed_us > stats.max_us {
            stats.max_us = elapsed_us;
        }
        if stats.samples_us.len() == MAX_TICK_SAMPLES {
            stats.samples_us.pop_front();
        }
        stats.samples_us.push_back(elapsed_us);
    }

    pub fn snapshot(&self) -> TelemetrySnapshot {
        let stats = self.tick_stats.lock().expect("telemetry mutex poisoned");
        let (min_us, avg_us, p50_us, p95_us, p99_us, max_us) = if stats.total_ticks == 0 {
            (0, 0.0, 0, 0, 0, 0)
        } else {
            let mut sorted: Vec<u64> = stats.samples_us.iter().copied().collect();
            sorted.sort_unstable();
            let p50 = percentile(&sorted, 0.50);
            let p95 = percentile(&sorted, 0.95);
            let p99 = percentile(&sorted, 0.99);
            let avg = (stats.sum_us as f64) / (stats.total_ticks as f64);
            (stats.min_us, avg, p50, p95, p99, stats.max_us)
        };

        TelemetrySnapshot {
            active_connections: self.active_connections.load(Ordering::Relaxed),
            total_connections: self.total_connections.load(Ordering::Relaxed),
            messages_in: self.messages_in.load(Ordering::Relaxed),
            messages_out: self.messages_out.load(Ordering::Relaxed),
            active_rooms: self.active_rooms.load(Ordering::Relaxed),
            active_battles: self.active_battles.load(Ordering::Relaxed),
            expired_rooms_reaped: self.expired_rooms_reaped.load(Ordering::Relaxed),
            total_ticks: stats.total_ticks,
            tick_overruns: stats.tick_overruns,
            tick_min_us: min_us,
            tick_avg_us: avg_us,
            tick_p50_us: p50_us,
            tick_p95_us: p95_us,
            tick_p99_us: p99_us,
            tick_max_us: max_us,
        }
    }
}

fn percentile(sorted: &[u64], pct: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * pct).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_tracks_ticks_and_overruns() {
        let t = Telemetry::new();
        let budget = Duration::from_millis(20);

        t.on_connection_open();
        t.on_connection_open();
        t.on_connection_close();
        t.add_expired_rooms_reaped(3);

        for us in [100_u64, 200, 300, 400, 25_000] {
            t.record_tick(Duration::from_micros(us), budget);
        }

        let snap = t.snapshot();
        assert_eq!(snap.active_connections, 1);
        assert_eq!(snap.total_connections, 2);
        assert_eq!(snap.expired_rooms_reaped, 3);
        assert_eq!(snap.total_ticks, 5);
        assert_eq!(snap.tick_overruns, 1);
        assert_eq!(snap.tick_min_us, 100);
        assert_eq!(snap.tick_max_us, 25_000);
        assert_eq!(snap.tick_p50_us, 300);
    }
}
