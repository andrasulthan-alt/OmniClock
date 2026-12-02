//! Alarms and when they ring next.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};

/// Days of the week as bits: Monday = bit 0 … Sunday = bit 6.
/// This is the same layout OmniClock 1.x used, so imported alarms keep their days.
pub type DayMask = u8;
pub const ALL_DAYS: DayMask = 0x7f;

/// Bit for a chrono weekday.
pub fn day_bit(day: chrono::Weekday) -> DayMask {
    1 << day.num_days_from_monday()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alarm {
    pub id: u32,
    pub hour: u8,
    pub minute: u8,
    /// Repeat days; 0 means "ring once".
    pub days: DayMask,
    pub enabled: bool,
    pub label: String,
    pub vibrate: bool,
    /// Android sound URI; `None` means the phone's default alarm sound.
    pub ringtone: Option<String>,
    /// Name of that sound, as Android's sound picker showed it.
    pub sound_name: String,
    /// Occurrences at or before this time (ms since epoch) are skipped ("skip next").
    pub skip_until: Option<i64>,
    /// When snoozed: ring again at this time (ms since epoch).
    pub snoozed_until: Option<i64>,
    /// The ring that already went off (ms since epoch). It is never rung or scheduled
    /// again, so a doubled or late wake-up cannot ring the same alarm twice.
    pub rang_at: Option<i64>,
}

impl Default for Alarm {
    fn default() -> Self {
        Alarm {
            id: 0,
            hour: 7,
            minute: 0,
            days: 0,
            enabled: true,
            label: String::new(),
            vibrate: true,
            ringtone: None,
            sound_name: String::new(),
            skip_until: None,
            snoozed_until: None,
            rang_at: None,
        }
    }
}

/// Resolve a wall-clock time on a date. During a daylight-saving gap (the time does
/// not exist) the alarm rings at the first valid minute after it, like most clocks do.
fn resolve<Tz: TimeZone>(tz: &Tz, date: NaiveDate, time: NaiveTime) -> Option<DateTime<Tz>> {
    let naive = NaiveDateTime::new(date, time);
    if let Some(dt) = tz.from_local_datetime(&naive).earliest() {
        return Some(dt);
    }
    // Inside a gap: move forward minute by minute (gaps are at most a few hours).
    for m in 1..=240 {
        if let Some(dt) = tz
            .from_local_datetime(&(naive + Duration::minutes(m)))
            .earliest()
        {
            return Some(dt);
        }
    }
    None
}

impl Alarm {
    pub fn repeats(&self) -> bool {
        self.days & ALL_DAYS != 0
    }

    /// The next time this alarm's schedule fires strictly after `now`, ignoring
    /// whether it is enabled and ignoring snooze. Honors "skip next".
    pub fn next_occurrence<Tz: TimeZone>(&self, now: &DateTime<Tz>) -> Option<DateTime<Tz>> {
        let tz = now.timezone();
        let time =
            NaiveTime::from_hms_opt(self.hour.min(23) as u32, self.minute.min(59) as u32, 0)?;
        let today = now.naive_local().date();
        let skip = self
            .skip_until
            .unwrap_or(i64::MIN)
            .max(self.rang_at.unwrap_or(i64::MIN));
        // 8 weeks is far more than enough even with a skip on a weekly alarm.
        for d in 0..=56 {
            let date = today + Duration::days(d);
            if self.repeats() && self.days & day_bit(date.weekday()) == 0 {
                continue;
            }
            let Some(at) = resolve(&tz, date, time) else {
                continue;
            };
            if at <= *now || at.timestamp_millis() <= skip {
                continue;
            }
            return Some(at);
        }
        None
    }

    /// When this alarm rings next (ms since epoch), counting snooze; `None` if it won't.
    pub fn next_trigger<Tz: TimeZone>(&self, now: &DateTime<Tz>) -> Option<i64> {
        if !self.enabled {
            return None;
        }
        if let Some(s) = self.snoozed_until {
            if s > now.timestamp_millis() {
                return Some(s);
            }
        }
        self.next_occurrence(now).map(|t| t.timestamp_millis())
    }

    /// Called when the alarm has rung and was dismissed (or silenced itself).
    pub fn finish(&mut self) {
        self.snoozed_until = None;
        self.skip_until = None;
        if !self.repeats() {
            self.enabled = false;
        }
    }

    pub fn snooze(&mut self, now_ms: i64, minutes: u32) {
        self.snoozed_until = Some(now_ms + minutes.clamp(1, 60) as i64 * 60_000);
    }

    /// Skip the next ring of a repeating alarm. For a one-time alarm this turns it off.
    pub fn skip_next<Tz: TimeZone>(&mut self, now: &DateTime<Tz>) {
        self.snoozed_until = None;
        if !self.repeats() {
            self.enabled = false;
            self.skip_until = None;
            return;
        }
        if let Some(next) = self.next_occurrence(now) {
            self.skip_until = Some(next.timestamp_millis());
        }
    }

    pub fn is_skipping<Tz: TimeZone>(&self, now: &DateTime<Tz>) -> bool {
        matches!(self.skip_until, Some(s) if s > now.timestamp_millis())
    }

    /// "Mon, Tue, Fri", "Every day", "Weekdays", "Weekends" or "Once".
    pub fn days_text(&self) -> String {
        days_text(self.days)
    }
}

pub fn days_text(days: DayMask) -> String {
    const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    match days & ALL_DAYS {
        0 => "Once".into(),
        ALL_DAYS => "Every day".into(),
        0x1f => "Weekdays".into(),
        0x60 => "Weekends".into(),
        d => (0..7)
            .filter(|i| d & (1 << i) != 0)
            .map(|i| NAMES[i])
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// "Rings in 7 h 30 min" style text.
pub fn time_until_text(now_ms: i64, at_ms: i64) -> String {
    let mins = ((at_ms - now_ms).max(0) + 59_999) / 60_000;
    let days = mins / (24 * 60);
    let hours = (mins / 60) % 24;
    let m = mins % 60;
    let mut parts = Vec::new();
    if days > 0 {
        parts.push(format!("{days} d"));
    }
    if hours > 0 {
        parts.push(format!("{hours} h"));
    }
    if m > 0 || parts.is_empty() {
        parts.push(format!("{m} min"));
    }
    format!("Rings in {}", parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Europe::Berlin;

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<chrono_tz::Tz> {
        Berlin
            .with_ymd_and_hms(y, mo, d, h, mi, 0)
            .single()
            .unwrap()
    }

    #[test]
    fn once_today_or_tomorrow() {
        let a = Alarm {
            hour: 7,
            minute: 30,
            ..Default::default()
        };
        // 2026-12-02 is a Wednesday
        assert_eq!(
            a.next_occurrence(&at(2026, 12, 2, 6, 0)).unwrap(),
            at(2026, 12, 2, 7, 30)
        );
        assert_eq!(
            a.next_occurrence(&at(2026, 12, 2, 7, 30)).unwrap(),
            at(2026, 12, 3, 7, 30)
        );
        assert_eq!(
            a.next_occurrence(&at(2026, 12, 2, 8, 0)).unwrap(),
            at(2026, 12, 3, 7, 30)
        );
    }

    #[test]
    fn weekdays_skip_weekend() {
        let a = Alarm {
            hour: 6,
            minute: 0,
            days: 0x1f,
            ..Default::default()
        };
        // Friday 2026-12-04 at 07:00 → next is Monday 2026-12-07
        assert_eq!(
            a.next_occurrence(&at(2026, 12, 4, 7, 0)).unwrap(),
            at(2026, 12, 7, 6, 0)
        );
    }

    #[test]
    fn skip_next_moves_one_ring() {
        let mut a = Alarm {
            hour: 6,
            minute: 0,
            days: ALL_DAYS,
            ..Default::default()
        };
        let now = at(2026, 12, 2, 5, 0);
        a.skip_next(&now);
        assert!(a.is_skipping(&now));
        assert_eq!(
            a.next_trigger(&now).unwrap(),
            at(2026, 12, 3, 6, 0).timestamp_millis()
        );
        a.finish();
        assert_eq!(a.skip_until, None);
        assert!(a.enabled);
    }

    #[test]
    fn once_turns_off_after_ringing() {
        let mut a = Alarm {
            hour: 6,
            minute: 0,
            ..Default::default()
        };
        a.finish();
        assert!(!a.enabled);
        assert_eq!(a.next_trigger(&at(2026, 12, 2, 5, 0)), None);
    }

    #[test]
    fn snooze_wins() {
        let mut a = Alarm {
            hour: 6,
            minute: 0,
            days: ALL_DAYS,
            ..Default::default()
        };
        let now = at(2026, 12, 2, 6, 0);
        a.snooze(now.timestamp_millis(), 10);
        assert_eq!(
            a.next_trigger(&now).unwrap(),
            at(2026, 12, 2, 6, 10).timestamp_millis()
        );
    }

    #[test]
    fn daylight_saving_gap_rings_after_gap() {
        // Berlin springs forward on 2027-03-28: 02:00 → 03:00
        let a = Alarm {
            hour: 2,
            minute: 30,
            ..Default::default()
        };
        let got = a.next_occurrence(&at(2027, 3, 28, 1, 0)).unwrap();
        assert_eq!(got, at(2027, 3, 28, 3, 0));
    }

    #[test]
    fn daylight_saving_overlap_rings_once_at_first() {
        // Berlin falls back on 2026-10-25: 03:00 → 02:00, so 02:30 happens twice.
        let a = Alarm {
            hour: 2,
            minute: 30,
            ..Default::default()
        };
        let now = Berlin
            .with_ymd_and_hms(2026, 10, 25, 1, 0, 0)
            .single()
            .unwrap();
        let got = a.next_occurrence(&now).unwrap();
        assert_eq!(
            got.timestamp_millis(),
            Berlin
                .with_ymd_and_hms(2026, 10, 25, 2, 30, 0)
                .earliest()
                .unwrap()
                .timestamp_millis()
        );
    }

    #[test]
    fn texts() {
        assert_eq!(days_text(0), "Once");
        assert_eq!(days_text(ALL_DAYS), "Every day");
        assert_eq!(days_text(0x1f), "Weekdays");
        assert_eq!(days_text(0x60), "Weekends");
        assert_eq!(days_text(0b0010101), "Mon, Wed, Fri");
        assert_eq!(time_until_text(0, 90 * 60_000), "Rings in 1 h 30 min");
        assert_eq!(time_until_text(0, 30_000), "Rings in 1 min");
        assert_eq!(time_until_text(0, 26 * 3_600_000), "Rings in 1 d 2 h");
    }
}
