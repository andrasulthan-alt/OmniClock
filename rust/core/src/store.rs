//! Everything OmniClock remembers, saved as one small JSON file.
//! Writes go to a temporary file first and are then renamed, so a crash or a
//! dead battery never leaves a half-written file behind.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeZone};
use serde::{Deserialize, Serialize};

use crate::alarm::{Alarm, ALL_DAYS};
use crate::timer::{Stopwatch, Timer};

pub const FILE_NAME: &str = "omniclock.json";
pub const MAX_ALARMS: usize = 100;
pub const MAX_CITIES: usize = 50;
pub const MAX_LABEL: usize = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    pub snooze_minutes: u32,
    /// Stop ringing by itself after this many minutes.
    pub silence_minutes: u32,
    /// New alarms vibrate.
    pub vibrate_default: bool,
    /// Raise the alarm volume slowly over this many seconds (0 = off).
    pub crescendo_seconds: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: Theme::System,
            snooze_minutes: 10,
            silence_minutes: 10,
            vibrate_default: true,
            crescendo_seconds: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub version: u32,
    pub next_id: u32,
    pub alarms: Vec<Alarm>,
    /// World clock city ids, in the order the user added them.
    pub cities: Vec<String>,
    pub timer: Timer,
    pub stopwatch: Stopwatch,
    pub settings: Settings,
    /// Alarms from OmniClock 1.x were already copied over.
    pub imported_v1: bool,
}

impl Default for State {
    fn default() -> Self {
        State {
            version: 1,
            next_id: 1,
            alarms: Vec::new(),
            cities: Vec::new(),
            timer: Timer::default(),
            stopwatch: Stopwatch::default(),
            settings: Settings::default(),
            imported_v1: false,
        }
    }
}

/// What rings next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Event {
    Alarm { id: u32, at: i64 },
    Timer { at: i64 },
}

impl Event {
    pub fn at(&self) -> i64 {
        match self {
            Event::Alarm { at, .. } | Event::Timer { at } => *at,
        }
    }
}

fn clean_label(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .take(MAX_LABEL)
        .collect::<String>()
        .trim()
        .to_string()
}

fn clean_ringtone(s: Option<String>) -> Option<String> {
    // Only Android sound URIs are accepted; anything else falls back to the default sound.
    s.filter(|r| {
        r.len() <= 512 && (r.starts_with("content://") || r.starts_with("android.resource://"))
    })
}

impl State {
    /// Bring loaded or imported data back inside safe limits.
    pub fn sanitize(&mut self) {
        self.alarms.truncate(MAX_ALARMS);
        let mut seen = std::collections::HashSet::new();
        for a in &mut self.alarms {
            a.hour = a.hour.min(23);
            a.minute = a.minute.min(59);
            a.days &= ALL_DAYS;
            a.label = clean_label(&a.label);
            a.ringtone = clean_ringtone(a.ringtone.take());
            if a.ringtone.is_none() {
                a.sound_name.clear();
            }
            a.sound_name = clean_label(&a.sound_name);
            if a.id == 0 || !seen.insert(a.id) {
                a.id = 0; // fixed below
            }
        }
        let mut max = self.alarms.iter().map(|a| a.id).max().unwrap_or(0);
        for a in &mut self.alarms {
            if a.id == 0 {
                max += 1;
                a.id = max;
            }
        }
        self.next_id = self.next_id.max(max + 1);
        self.cities.retain(|c| crate::world::parse(c).is_some());
        self.cities.dedup();
        self.cities.truncate(MAX_CITIES);
        let s = &mut self.settings;
        s.snooze_minutes = s.snooze_minutes.clamp(1, 60);
        s.silence_minutes = s.silence_minutes.clamp(1, 60);
        s.crescendo_seconds = s.crescendo_seconds.min(300);
    }

    pub fn alarm(&self, id: u32) -> Option<&Alarm> {
        self.alarms.iter().find(|a| a.id == id)
    }

    pub fn alarm_mut(&mut self, id: u32) -> Option<&mut Alarm> {
        self.alarms.iter_mut().find(|a| a.id == id)
    }

    /// Add a new alarm or replace the one with the same id. Returns its id.
    pub fn save_alarm(&mut self, mut a: Alarm) -> u32 {
        a.hour = a.hour.min(23);
        a.minute = a.minute.min(59);
        a.days &= ALL_DAYS;
        a.label = clean_label(&a.label);
        a.ringtone = clean_ringtone(a.ringtone);
        if a.ringtone.is_none() {
            a.sound_name.clear();
        }
        a.sound_name = clean_label(&a.sound_name);
        // Editing an alarm starts its schedule fresh.
        a.snoozed_until = None;
        a.skip_until = None;
        if let Some(old) = self.alarm_mut(a.id) {
            *old = a;
            return old.id;
        }
        if self.alarms.len() >= MAX_ALARMS {
            return 0;
        }
        a.id = self.next_id;
        self.next_id += 1;
        let id = a.id;
        self.alarms.push(a);
        id
    }

    pub fn delete_alarm(&mut self, id: u32) {
        self.alarms.retain(|a| a.id != id);
    }

    /// Alarms in the order they are shown: by time of day.
    pub fn sorted_alarms(&self) -> Vec<Alarm> {
        let mut v = self.alarms.clone();
        v.sort_by_key(|a| (a.hour, a.minute, a.id));
        v
    }

    /// The soonest thing that has to ring, for the Android alarm scheduler.
    pub fn next_event<Tz: TimeZone>(&self, now: &DateTime<Tz>) -> Option<Event> {
        let alarm = self
            .alarms
            .iter()
            .filter_map(|a| a.next_trigger(now).map(|at| Event::Alarm { id: a.id, at }))
            .min_by_key(|e| e.at());
        let timer = self.timer.ends_at.map(|at| Event::Timer { at });
        match (alarm, timer) {
            (Some(a), Some(t)) => Some(if t.at() <= a.at() { t } else { a }),
            (a, t) => a.or(t),
        }
    }

    /// The next alarm only (for "Rings in …" and the system's next-alarm display).
    pub fn next_alarm<Tz: TimeZone>(&self, now: &DateTime<Tz>) -> Option<(u32, i64)> {
        self.alarms
            .iter()
            .filter_map(|a| a.next_trigger(now).map(|at| (a.id, at)))
            .min_by_key(|x| x.1)
    }

    pub fn add_city(&mut self, id: &str) -> bool {
        if crate::world::parse(id).is_none()
            || self.cities.iter().any(|c| c == id)
            || self.cities.len() >= MAX_CITIES
        {
            return false;
        }
        self.cities.push(id.to_string());
        true
    }

    pub fn remove_city(&mut self, id: &str) {
        self.cities.retain(|c| c != id);
    }
}

/// The saved state on disk.
pub struct Store {
    path: PathBuf,
    pub state: State,
}

impl Store {
    pub fn open(dir: &Path) -> Store {
        let path = dir.join(FILE_NAME);
        let state = fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<State>(&b).ok())
            .map(|mut s| {
                s.sanitize();
                s
            })
            .unwrap_or_default();
        Store { path, state }
    }

    /// In-memory store for tests and previews.
    pub fn memory(state: State) -> Store {
        Store {
            path: PathBuf::new(),
            state,
        }
    }

    pub fn reload(&mut self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        if let Some(mut s) = fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice::<State>(&b).ok())
        {
            s.sanitize();
            self.state = s;
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        let data = serde_json::to_vec_pretty(&self.state).map_err(std::io::Error::other)?;
        let tmp = self.path.with_extension("json.tmp");
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(&data)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Asia::Jakarta;

    #[test]
    fn save_load_roundtrip_and_sanitize() {
        let dir = std::env::temp_dir().join(format!("oc-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut s = Store::open(&dir);
        assert_eq!(s.state, State::default());
        let id = s.state.save_alarm(Alarm {
            hour: 99,
            label: "Wake\nup".into(),
            ringtone: Some("file:///sdcard/evil".into()),
            ..Default::default()
        });
        assert_eq!(id, 1);
        assert!(s.state.add_city("Asia/Tokyo"));
        assert!(!s.state.add_city("Asia/Tokyo"));
        assert!(!s.state.add_city("Mars/Base"));
        s.save().unwrap();
        let s2 = Store::open(&dir);
        let a = s2.state.alarm(1).unwrap();
        assert_eq!(a.hour, 23);
        assert_eq!(a.label, "Wakeup");
        assert_eq!(a.ringtone, None);
        assert_eq!(s2.state.cities, vec!["Asia/Tokyo"]);
        fs::write(dir.join(FILE_NAME), b"{ not json").unwrap();
        assert_eq!(Store::open(&dir).state, State::default());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn duplicate_ids_are_fixed() {
        let mut st = State {
            alarms: vec![
                Alarm {
                    id: 5,
                    ..Default::default()
                },
                Alarm {
                    id: 5,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        st.sanitize();
        assert_eq!(st.alarms[0].id, 5);
        assert_eq!(st.alarms[1].id, 6);
        assert_eq!(st.next_id, 7);
    }

    #[test]
    fn next_event_picks_soonest() {
        let now = Jakarta
            .with_ymd_and_hms(2026, 12, 2, 6, 0, 0)
            .single()
            .unwrap();
        let mut st = State::default();
        let a = st.save_alarm(Alarm {
            hour: 7,
            minute: 0,
            ..Default::default()
        });
        st.save_alarm(Alarm {
            hour: 6,
            minute: 30,
            enabled: false,
            ..Default::default()
        });
        assert_eq!(
            st.next_event(&now),
            Some(Event::Alarm {
                id: a,
                at: now.timestamp_millis() + 3_600_000
            })
        );
        st.timer.start(60_000, now.timestamp_millis());
        assert_eq!(
            st.next_event(&now),
            Some(Event::Timer {
                at: now.timestamp_millis() + 60_000
            })
        );
        assert_eq!(st.next_alarm(&now).unwrap().0, a);
    }
}
