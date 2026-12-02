//! Countdown timer and stopwatch. Both store wall-clock timestamps, so they keep
//! counting while the app is closed and survive the app being killed.

use serde::{Deserialize, Serialize};

pub const MAX_TIMER_MS: i64 = 100 * 3_600_000 - 1_000; // 99:59:59

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timer {
    /// Length the user set.
    pub duration_ms: i64,
    /// Time left while paused (or before starting).
    pub remaining_ms: i64,
    /// When running: the moment it reaches zero (ms since epoch).
    pub ends_at: Option<i64>,
    /// It reached zero and is ringing / waiting to be reset.
    pub finished: bool,
}

impl Timer {
    pub fn is_running(&self) -> bool {
        self.ends_at.is_some()
    }

    pub fn is_set(&self) -> bool {
        self.duration_ms > 0
    }

    pub fn start(&mut self, duration_ms: i64, now: i64) {
        let d = duration_ms.clamp(1_000, MAX_TIMER_MS);
        self.duration_ms = d;
        self.remaining_ms = d;
        self.finished = false;
        self.ends_at = Some(now + d);
    }

    pub fn pause(&mut self, now: i64) {
        if let Some(end) = self.ends_at.take() {
            self.remaining_ms = (end - now).max(0);
        }
    }

    pub fn resume(&mut self, now: i64) {
        if self.ends_at.is_none() && self.remaining_ms > 0 && !self.finished {
            self.ends_at = Some(now + self.remaining_ms);
        }
    }

    pub fn reset(&mut self) {
        *self = Timer::default();
    }

    /// "+1:00" button.
    pub fn add_minute(&mut self, now: i64) {
        if self.finished {
            self.start(60_000, now);
            return;
        }
        match self.ends_at {
            Some(end) => {
                let left = (end - now).max(0);
                let extra = (MAX_TIMER_MS - left).clamp(0, 60_000);
                self.ends_at = Some(end + extra);
                self.duration_ms = (self.duration_ms + extra).min(MAX_TIMER_MS);
            }
            None => {
                self.remaining_ms = (self.remaining_ms + 60_000).min(MAX_TIMER_MS);
                self.duration_ms = (self.duration_ms + 60_000).min(MAX_TIMER_MS);
            }
        }
    }

    pub fn remaining(&self, now: i64) -> i64 {
        if self.finished {
            return 0;
        }
        match self.ends_at {
            Some(end) => (end - now).max(0),
            None => self.remaining_ms,
        }
    }

    /// 0.0 … 1.0 of the time that has passed.
    pub fn progress(&self, now: i64) -> f32 {
        if self.duration_ms <= 0 {
            return 0.0;
        }
        1.0 - (self.remaining(now) as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
    }

    /// Mark as rung. Returns true if it was running.
    pub fn fire(&mut self) -> bool {
        let was = self.ends_at.take().is_some();
        self.finished = true;
        self.remaining_ms = 0;
        was
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stopwatch {
    /// Time counted before the current run.
    pub accumulated_ms: i64,
    /// When running: when the current run started.
    pub started_at: Option<i64>,
    /// Total time at each lap press.
    pub laps: Vec<i64>,
}

pub const MAX_LAPS: usize = 99;

impl Stopwatch {
    pub fn is_running(&self) -> bool {
        self.started_at.is_some()
    }

    pub fn elapsed(&self, now: i64) -> i64 {
        self.accumulated_ms + self.started_at.map(|s| (now - s).max(0)).unwrap_or(0)
    }

    pub fn start(&mut self, now: i64) {
        if self.started_at.is_none() {
            self.started_at = Some(now);
        }
    }

    pub fn pause(&mut self, now: i64) {
        if let Some(s) = self.started_at.take() {
            self.accumulated_ms += (now - s).max(0);
        }
    }

    pub fn reset(&mut self) {
        *self = Stopwatch::default();
    }

    pub fn lap(&mut self, now: i64) {
        if self.is_running() && self.laps.len() < MAX_LAPS {
            self.laps.push(self.elapsed(now));
        }
    }

    /// (lap number, lap time, total) newest first.
    pub fn lap_rows(&self) -> Vec<(usize, i64, i64)> {
        let mut prev = 0;
        let mut rows: Vec<_> = self
            .laps
            .iter()
            .enumerate()
            .map(|(i, &total)| {
                let row = (i + 1, total - prev, total);
                prev = total;
                row
            })
            .collect();
        rows.reverse();
        rows
    }
}

/// "05:00", "1:05:00" for the timer.
pub fn format_countdown(ms: i64) -> String {
    let secs = (ms.max(0) + 999) / 1000;
    let (h, m, s) = (secs / 3600, (secs / 60) % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// ("01:24", "37") for the stopwatch: minutes:seconds (or h:mm:ss) and hundredths.
pub fn format_stopwatch(ms: i64) -> (String, String) {
    let ms = ms.max(0);
    let secs = ms / 1000;
    let (h, m, s) = (secs / 3600, (secs / 60) % 60, secs % 60);
    let main = if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    };
    (main, format!("{:02}", (ms % 1000) / 10))
}

/// Lap rows: "01:24.37".
pub fn format_lap(ms: i64) -> String {
    let (a, b) = format_stopwatch(ms);
    format!("{a}.{b}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_runs_pauses_and_resumes() {
        let mut t = Timer::default();
        t.start(300_000, 0);
        assert_eq!(t.remaining(60_000), 240_000);
        t.pause(60_000);
        assert_eq!(t.remaining(500_000), 240_000);
        t.resume(500_000);
        assert_eq!(t.ends_at, Some(740_000));
        assert!((t.progress(500_000) - 0.2).abs() < 0.001);
        assert!(t.fire());
        assert_eq!(t.remaining(0), 0);
        assert!(t.finished);
        t.reset();
        assert!(!t.is_set());
    }

    #[test]
    fn timer_add_minute() {
        let mut t = Timer::default();
        t.start(60_000, 0);
        t.add_minute(10_000);
        assert_eq!(t.remaining(10_000), 110_000);
        t.fire();
        t.add_minute(200_000);
        assert_eq!(t.remaining(200_000), 60_000);
        assert!(t.is_running());
    }

    #[test]
    fn stopwatch_laps() {
        let mut s = Stopwatch::default();
        s.start(1_000);
        s.lap(41_200);
        s.lap(84_370);
        s.pause(90_000);
        assert_eq!(s.elapsed(999_999), 89_000);
        let rows = s.lap_rows();
        assert_eq!(rows[0], (2, 43_170, 83_370));
        assert_eq!(rows[1], (1, 40_200, 40_200));
        s.lap(100_000); // not running: ignored
        assert_eq!(s.laps.len(), 2);
    }

    #[test]
    fn formats() {
        assert_eq!(format_countdown(300_000), "05:00");
        assert_eq!(format_countdown(299_001), "05:00");
        assert_eq!(format_countdown(3_900_000), "1:05:00");
        assert_eq!(format_stopwatch(84_370), ("01:24".into(), "37".into()));
        assert_eq!(format_lap(41_200), "00:41.20");
    }
}
